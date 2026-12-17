//! Receiver-side frame reassembly with NACK generation and keyframe recovery.
//!
//! Latency policy: deliver frames strictly in order, wait at most
//! `frame_deadline` for a missing fragment, then drop the frame and wait
//! for the next keyframe (a P-frame without its reference would decode to
//! garbage). Missing packets are NACKed immediately and retried at RTT pace.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use iruist_proto::ProtoError;
use iruist_proto::media::{MAX_NACKS, MediaCodec, MediaHeader, PacketKind, flags};

use crate::seq::Unwrapper;

#[derive(Debug, Clone)]
pub struct ReassemblerConfig {
    /// Give up on an incomplete frame after this long.
    pub frame_deadline: Duration,
    /// Wait before the first NACK (absorbs mild reordering).
    pub nack_delay: Duration,
    /// Interval between NACK retries for the same packet. Set to ~RTT.
    pub nack_retry: Duration,
    pub max_nack_tries: u8,
    /// Interval between keyframe requests while waiting for one.
    pub keyframe_retry: Duration,
    /// Hard cap on frames buffered behind a missing one.
    pub max_pending_frames: usize,
    /// Ignore absurd sequence jumps (sender restart) beyond this many packets.
    pub max_gap: u64,
}

impl Default for ReassemblerConfig {
    fn default() -> Self {
        Self {
            frame_deadline: Duration::from_millis(50),
            nack_delay: Duration::from_millis(1),
            nack_retry: Duration::from_millis(12),
            max_nack_tries: 3,
            keyframe_retry: Duration::from_millis(150),
            max_pending_frames: 6,
            max_gap: 1024,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub frame_id: u64,
    pub pts_us: u64,
    pub keyframe: bool,
    pub config: bool,
    pub codec: MediaCodec,
    pub data: Bytes,
    /// When the first packet of the frame arrived.
    pub first_packet_at: Instant,
    /// When the frame became complete.
    pub completed_at: Instant,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReassemblyStats {
    pub packets: u64,
    pub bytes: u64,
    pub duplicates: u64,
    pub late: u64,
    pub recovered: u64,
    pub lost: u64,
    pub nacks_sent: u64,
    pub frames_delivered: u64,
    pub frames_dropped: u64,
    pub keyframe_requests: u64,
}

#[derive(Debug)]
struct Partial {
    frags: Vec<Option<Bytes>>,
    got: u16,
    pts_us: u64,
    flags: u8,
    codec: MediaCodec,
    first_seen: Instant,
}

impl Partial {
    fn complete(&self) -> bool {
        self.got as usize == self.frags.len()
    }
    fn keyframe(&self) -> bool {
        self.flags & flags::KEYFRAME != 0
    }
}

#[derive(Debug)]
struct Miss {
    first: Instant,
    last_nack: Option<Instant>,
    tries: u8,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Feedback {
    pub nacks: Vec<u32>,
    pub request_keyframe: bool,
}

#[derive(Debug)]
pub struct Reassembler {
    cfg: ReassemblerConfig,
    seq_u: Unwrapper,
    frame_u: Unwrapper,
    partials: BTreeMap<u64, Partial>,
    ready: VecDeque<Frame>,
    next_frame: u64,
    need_keyframe: bool,
    highest_seq: Option<u64>,
    missing: BTreeMap<u64, Miss>,
    last_kf_request: Option<Instant>,
    stats: ReassemblyStats,
}

impl Reassembler {
    pub fn new(cfg: ReassemblerConfig) -> Self {
        Self {
            cfg,
            seq_u: Unwrapper::default(),
            frame_u: Unwrapper::default(),
            partials: BTreeMap::new(),
            ready: VecDeque::new(),
            next_frame: 0,
            need_keyframe: true,
            highest_seq: None,
            missing: BTreeMap::new(),
            last_kf_request: None,
            stats: ReassemblyStats::default(),
        }
    }

    pub fn config_mut(&mut self) -> &mut ReassemblerConfig {
        &mut self.cfg
    }

    pub fn stats(&self) -> ReassemblyStats {
        self.stats
    }

    pub fn waiting_for_keyframe(&self) -> bool {
        self.need_keyframe
    }

    /// Forget everything (sender restarted / reconnected).
    pub fn reset(&mut self) {
        let cfg = self.cfg.clone();
        let stats = self.stats;
        *self = Self::new(cfg);
        self.stats = stats;
    }

    /// Feed one video packet.
    pub fn push(&mut self, pkt: &[u8], now: Instant) -> Result<(), ProtoError> {
        let (h, payload) = MediaHeader::parse(pkt)?;
        if h.kind != PacketKind::Video {
            return Err(ProtoError::Kind(h.kind as u8));
        }
        self.stats.packets += 1;
        self.stats.bytes += pkt.len() as u64;

        // Sequence tracking for NACKs.
        let seq = self.seq_u.unwrap(h.seq);
        match self.highest_seq {
            None => self.highest_seq = Some(seq),
            Some(hi) if seq > hi => {
                if seq - hi > self.cfg.max_gap {
                    // Sender restart or huge outage: start over.
                    tracing::debug!(gap = seq - hi, "sequence jump, resetting");
                    self.missing.clear();
                } else {
                    for s in hi + 1..seq {
                        self.missing.insert(s, Miss { first: now, last_nack: None, tries: 0 });
                    }
                }
                self.highest_seq = Some(seq);
            }
            Some(_) => {
                if self.missing.remove(&seq).is_some() {
                    self.stats.recovered += 1;
                }
            }
        }

        let fid = self.frame_u.unwrap(h.frame_id);
        if !self.need_keyframe && fid < self.next_frame {
            self.stats.late += 1;
            return Ok(());
        }
        let p = self.partials.entry(fid).or_insert_with(|| Partial {
            frags: vec![None; h.frag_count as usize],
            got: 0,
            pts_us: h.pts_us,
            flags: h.flags & !flags::RETRANSMIT,
            codec: h.codec,
            first_seen: now,
        });
        if p.frags.len() != h.frag_count as usize {
            return Err(ProtoError::Malformed("fragment count changed"));
        }
        let slot = &mut p.frags[h.frag_idx as usize];
        if slot.is_some() {
            self.stats.duplicates += 1;
            return Ok(());
        }
        *slot = Some(Bytes::copy_from_slice(payload));
        p.got += 1;

        self.deliver(now);
        Ok(())
    }

    /// Pop the next complete, decodable frame.
    pub fn pop(&mut self) -> Option<Frame> {
        self.ready.pop_front()
    }

    /// Run timers. Call every few ms and after each push batch.
    pub fn poll(&mut self, now: Instant) -> Feedback {
        self.deliver(now);
        let mut fb = Feedback::default();

        // NACK scheduling.
        let deadline = self.cfg.frame_deadline;
        let before = self.missing.len();
        self.missing.retain(|_, m| now.duration_since(m.first) < deadline);
        self.stats.lost += (before - self.missing.len()) as u64;
        for (seq, m) in self.missing.iter_mut() {
            if fb.nacks.len() >= MAX_NACKS {
                break;
            }
            let due = match m.last_nack {
                None => now.duration_since(m.first) >= self.cfg.nack_delay,
                Some(t) => now.duration_since(t) >= self.cfg.nack_retry,
            };
            if due && m.tries < self.cfg.max_nack_tries {
                m.tries += 1;
                m.last_nack = Some(now);
                fb.nacks.push(*seq as u32);
            }
        }
        self.stats.nacks_sent += fb.nacks.len() as u64;

        if self.need_keyframe {
            // Drop stale non-keyframes; they can never be decoded.
            let before = self.partials.len();
            self.partials
                .retain(|_, p| p.keyframe() || now.duration_since(p.first_seen) < deadline);
            self.partials.retain(|_, p| now.duration_since(p.first_seen) < deadline * 4);
            self.stats.frames_dropped += (before - self.partials.len()) as u64;
            if self.last_kf_request.is_none_or(|t| now.duration_since(t) >= self.cfg.keyframe_retry) {
                self.last_kf_request = Some(now);
                self.stats.keyframe_requests += 1;
                fb.request_keyframe = true;
            }
        }
        fb
    }

    fn deliver(&mut self, now: Instant) {
        loop {
            if self.need_keyframe {
                let kf = self
                    .partials
                    .iter()
                    .find(|(_, p)| p.keyframe() && p.complete())
                    .map(|(id, _)| *id);
                let Some(kf) = kf else { return };
                let before = self.partials.len();
                self.partials = self.partials.split_off(&kf);
                self.stats.frames_dropped += (before - self.partials.len()) as u64;
                self.next_frame = kf;
                self.need_keyframe = false;
                self.last_kf_request = None;
            }

            let next = self.next_frame;
            if self.partials.get(&next).is_some_and(Partial::complete) {
                let p = self.partials.remove(&next).unwrap();
                self.emit(next, p, now);
                self.next_frame += 1;
                continue;
            }

            // `next` is missing or incomplete. Skip it once we are sure it is lost.
            let Some((&newest_id, _)) = self.partials.last_key_value() else { return };
            if newest_id <= next {
                return; // Nothing behind it yet: keep waiting.
            }
            let started = match self.partials.get(&next) {
                Some(p) => p.first_seen,
                // Never saw it: measure from the first later frame.
                None => self.partials.range(next..).next().map(|(_, p)| p.first_seen).unwrap(),
            };
            let expired = now.duration_since(started) >= self.cfg.frame_deadline;
            let overflow = self.partials.len() > self.cfg.max_pending_frames;
            if !(expired || overflow) {
                return;
            }
            self.partials.remove(&next);
            self.stats.frames_dropped += 1;
            self.next_frame += 1;
            // If the following frame is a keyframe we can recover immediately.
            let next_is_kf = self.partials.get(&self.next_frame).is_some_and(Partial::keyframe);
            if !next_is_kf {
                self.need_keyframe = true;
            }
        }
    }

    fn emit(&mut self, id: u64, p: Partial, now: Instant) {
        let len: usize = p.frags.iter().map(|f| f.as_ref().map_or(0, |b| b.len())).sum();
        let data = if p.frags.len() == 1 {
            p.frags.into_iter().next().unwrap().unwrap()
        } else {
            let mut b = BytesMut::with_capacity(len);
            for f in p.frags.into_iter().flatten() {
                b.extend_from_slice(&f);
            }
            b.freeze()
        };
        self.stats.frames_delivered += 1;
        self.ready.push_back(Frame {
            frame_id: id,
            pts_us: p.pts_us,
            keyframe: p.flags & flags::KEYFRAME != 0,
            config: p.flags & flags::CONFIG != 0,
            codec: p.codec,
            data,
            first_packet_at: p.first_seen,
            completed_at: now,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Packetizer;

    fn frames(n: usize, kf_every: usize, size: usize) -> Vec<Vec<(u32, Bytes)>> {
        let mut p = Packetizer::with_payload(PacketKind::Video, MediaCodec::H264, 100);
        (0..n)
            .map(|i| {
                let mut v = Vec::new();
                let f = if i % kf_every == 0 { flags::KEYFRAME } else { 0 };
                let data = vec![i as u8; size];
                p.packetize(&data, i as u64 * 16_666, f, |s, b| v.push((s, b)));
                v
            })
            .collect()
    }

    fn ms(t0: Instant, m: u64) -> Instant {
        t0 + Duration::from_millis(m)
    }

    #[test]
    fn in_order_no_loss() {
        let t0 = Instant::now();
        let mut r = Reassembler::new(ReassemblerConfig::default());
        for (i, f) in frames(10, 5, 350).iter().enumerate() {
            for (_, b) in f {
                r.push(b, ms(t0, i as u64 * 16)).unwrap();
            }
        }
        let got: Vec<_> = std::iter::from_fn(|| r.pop()).collect();
        assert_eq!(got.len(), 10);
        for (i, f) in got.iter().enumerate() {
            assert_eq!(f.frame_id, i as u64);
            assert_eq!(f.data.len(), 350);
            assert!(f.data.iter().all(|&b| b == i as u8));
        }
        assert!(got[0].keyframe && got[5].keyframe && !got[1].keyframe);
    }

    #[test]
    fn waits_for_first_keyframe() {
        let t0 = Instant::now();
        let mut r = Reassembler::new(ReassemblerConfig::default());
        let fs = frames(6, 3, 50);
        // Join mid-stream at frame 1 (P-frame).
        for f in &fs[1..] {
            for (_, b) in f {
                r.push(b, t0).unwrap();
            }
        }
        let ids: Vec<_> = std::iter::from_fn(|| r.pop()).map(|f| f.frame_id).collect();
        assert_eq!(ids, vec![3, 4, 5]);
    }

    #[test]
    fn nack_and_recover() {
        let t0 = Instant::now();
        let mut r = Reassembler::new(ReassemblerConfig::default());
        let fs = frames(3, 100, 350); // 4 packets per frame
        let all: Vec<_> = fs.iter().flatten().cloned().collect();
        let lost_seq = 5; // frame 1, fragment 1
        for (s, b) in &all {
            if *s != lost_seq {
                r.push(b, t0).unwrap();
            }
        }
        // Frame 0 delivered, frame 1 blocked, frame 2 waiting.
        assert_eq!(r.pop().unwrap().frame_id, 0);
        assert!(r.pop().is_none());
        let fb = r.poll(ms(t0, 2));
        assert_eq!(fb.nacks, vec![lost_seq]);
        assert!(!fb.request_keyframe);
        // Retry not yet due.
        assert!(r.poll(ms(t0, 5)).nacks.is_empty());
        assert_eq!(r.poll(ms(t0, 15)).nacks, vec![lost_seq]);
        // Retransmission arrives.
        r.push(&all[lost_seq as usize].1, ms(t0, 20)).unwrap();
        assert_eq!(r.pop().unwrap().frame_id, 1);
        assert_eq!(r.pop().unwrap().frame_id, 2);
        assert_eq!(r.stats().recovered, 1);
    }

    #[test]
    fn drops_after_deadline_and_requests_keyframe() {
        let t0 = Instant::now();
        let mut r = Reassembler::new(ReassemblerConfig::default());
        let fs = frames(8, 5, 350);
        for (i, f) in fs.iter().enumerate() {
            for (j, (_, b)) in f.iter().enumerate() {
                if i == 1 && j == 0 {
                    continue; // lose first fragment of frame 1 forever
                }
                r.push(b, ms(t0, i as u64 * 16)).unwrap();
            }
        }
        // Frame 1 expires while frame 5 arrives (64ms > 50ms deadline):
        // 1 dropped, 2..4 undecodable, keyframe 5 resumes the stream.
        let fb = r.poll(ms(t0, 200));
        let ids: Vec<_> = std::iter::from_fn(|| r.pop()).map(|f| f.frame_id).collect();
        assert_eq!(ids, vec![0, 5, 6, 7]);
        assert!(!fb.request_keyframe, "keyframe already recovered the stream");
        assert!(r.stats().frames_dropped >= 4);
    }

    #[test]
    fn keyframe_requested_when_stuck() {
        let t0 = Instant::now();
        let mut r = Reassembler::new(ReassemblerConfig::default());
        let fs = frames(4, 100, 50);
        for f in &fs[1..] {
            r.push(&f[0].1, t0).unwrap();
        }
        assert!(r.poll(t0).request_keyframe);
        assert!(!r.poll(ms(t0, 10)).request_keyframe);
        assert!(r.poll(ms(t0, 160)).request_keyframe);
    }

    #[test]
    fn duplicates_and_late_ignored() {
        let t0 = Instant::now();
        let mut r = Reassembler::new(ReassemblerConfig::default());
        let fs = frames(2, 1, 50);
        r.push(&fs[0][0].1, t0).unwrap();
        r.push(&fs[0][0].1, t0).unwrap();
        r.push(&fs[1][0].1, t0).unwrap();
        assert_eq!(r.stats().late, 1, "duplicate of delivered frame counts as late");
        assert_eq!(std::iter::from_fn(|| r.pop()).count(), 2);
    }

    #[test]
    fn reordering_within_frame() {
        let t0 = Instant::now();
        let mut r = Reassembler::new(ReassemblerConfig::default());
        let fs = frames(1, 1, 350);
        for (_, b) in fs[0].iter().rev() {
            r.push(b, t0).unwrap();
        }
        // Reordered packets were briefly "missing" but recovered before any NACK.
        assert!(r.poll(t0).nacks.is_empty());
        assert_eq!(r.pop().unwrap().data.len(), 350);
    }
}
