//! UDP media endpoints built on the sans-IO core.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use iruist_proto::media::{self, Feedback, MediaCodec, MediaHeader, PacketKind};
use tokio::net::UdpSocket;

use crate::meter::RateMeter;
use crate::reassembler::{Frame, Reassembler, ReassemblerConfig};
use crate::{Packetizer, RetransmitBuffer};

/// Phone side: packetizes and sends media, serves NACKs.
pub struct MediaSender {
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    video: Packetizer,
    audio: Packetizer,
    rtx: RetransmitBuffer,
    out: Vec<Bytes>,
    pub sent_bytes: u64,
    pub retransmitted: u64,
}

/// What the sender must do after reading feedback.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SenderAction {
    pub keyframe_requested: bool,
    pub report: Option<(u8, u32, u32)>,
}

impl MediaSender {
    pub fn new(socket: Arc<UdpSocket>, peer: SocketAddr, codec: MediaCodec) -> Self {
        Self {
            socket,
            peer,
            video: Packetizer::new(PacketKind::Video, codec),
            audio: Packetizer::new(PacketKind::Audio, MediaCodec::Opus),
            rtx: RetransmitBuffer::new(4096),
            out: Vec::with_capacity(64),
            sent_bytes: 0,
            retransmitted: 0,
        }
    }

    pub fn set_peer(&mut self, peer: SocketAddr) {
        self.peer = peer;
    }

    pub fn set_codec(&mut self, codec: MediaCodec) {
        self.video.set_codec(codec);
    }

    pub async fn send_video(&mut self, data: &[u8], pts_us: u64, flags: u8) -> io::Result<()> {
        self.out.clear();
        let (out, rtx) = (&mut self.out, &mut self.rtx);
        self.video.packetize(data, pts_us, flags, |seq, b| {
            rtx.insert(seq, b.clone());
            out.push(b);
        });
        for b in &self.out {
            self.sent_bytes += b.len() as u64;
            send_ignoring_transient(&self.socket, b, self.peer).await?;
        }
        Ok(())
    }

    pub async fn send_audio(&mut self, data: &[u8], pts_us: u64) -> io::Result<()> {
        self.out.clear();
        let out = &mut self.out;
        self.audio.packetize(data, pts_us, 0, |_, b| out.push(b));
        for b in &self.out {
            self.sent_bytes += b.len() as u64;
            send_ignoring_transient(&self.socket, b, self.peer).await?;
        }
        Ok(())
    }

    /// Handle a feedback datagram from the receiver.
    pub async fn on_feedback(&mut self, buf: &[u8]) -> io::Result<SenderAction> {
        let mut act = SenderAction::default();
        match Feedback::decode(buf) {
            Ok(Feedback::Nack(seqs)) => {
                for s in seqs {
                    if let Some(b) = self.rtx.get(s) {
                        self.retransmitted += 1;
                        send_ignoring_transient(&self.socket, &b, self.peer).await?;
                    }
                }
            }
            Ok(Feedback::KeyframeRequest) => act.keyframe_requested = true,
            Ok(Feedback::Report { loss_q8, jitter_us, recv_kbps }) => {
                act.report = Some((loss_q8, jitter_us, recv_kbps))
            }
            Err(e) => tracing::trace!(?e, "bad feedback"),
        }
        Ok(act)
    }
}

/// Wi-Fi drivers return transient errors (ENOBUFS, WSAEWOULDBLOCK, ICMP
/// port unreachable as ConnectionReset on Windows). A dropped datagram is
/// fine for real-time media; only fatal errors propagate.
async fn send_ignoring_transient(s: &UdpSocket, b: &[u8], peer: SocketAddr) -> io::Result<()> {
    match s.send_to(b, peer).await {
        Ok(_) => Ok(()),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused
            ) || e.raw_os_error() == Some(105) /* ENOBUFS */ =>
        {
            Ok(())
        }
        Err(e) => Err(e),
    }
}

#[derive(Debug)]
pub enum MediaEvent {
    Video(Frame),
    Audio { pts_us: u64, data: Bytes, recv_at: Instant },
    /// First packet from a new peer address (sender roamed / reconnected).
    PeerChanged(SocketAddr),
}

/// Desktop side: receives media, reassembles, sends feedback.
pub struct MediaReceiver {
    socket: Arc<UdpSocket>,
    peer: Option<SocketAddr>,
    reasm: Reassembler,
    buf: Vec<u8>,
    tick: tokio::time::Interval,
    pending: std::collections::VecDeque<MediaEvent>,
    pub bitrate: RateMeter,
    pub last_packet: Option<Instant>,
}

impl MediaReceiver {
    pub fn new(socket: Arc<UdpSocket>, cfg: ReassemblerConfig) -> Self {
        let mut tick = tokio::time::interval(Duration::from_millis(2));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        Self {
            socket,
            peer: None,
            reasm: Reassembler::new(cfg),
            buf: vec![0u8; 65_536],
            tick,
            pending: Default::default(),
            bitrate: RateMeter::new(Duration::from_secs(1)),
            last_packet: None,
        }
    }

    pub fn reassembler(&self) -> &Reassembler {
        &self.reasm
    }

    pub fn reassembler_mut(&mut self) -> &mut Reassembler {
        &mut self.reasm
    }

    pub fn peer(&self) -> Option<SocketAddr> {
        self.peer
    }

    pub async fn request_keyframe(&self) -> io::Result<()> {
        self.send_feedback(&Feedback::KeyframeRequest).await
    }

    async fn send_feedback(&self, fb: &Feedback) -> io::Result<()> {
        if let Some(p) = self.peer {
            send_ignoring_transient(&self.socket, &fb.encode(), p).await?;
        }
        Ok(())
    }

    /// Wait for the next media event. Runs NACK/keyframe timers internally.
    pub async fn next(&mut self) -> io::Result<MediaEvent> {
        loop {
            if let Some(e) = self.pending.pop_front() {
                return Ok(e);
            }
            if let Some(f) = self.reasm.pop() {
                return Ok(MediaEvent::Video(f));
            }
            tokio::select! {
                r = self.socket.recv_from(&mut self.buf) => {
                    let (n, from) = match r {
                        Ok(v) => v,
                        // Windows reports ICMP unreachable from earlier sends here.
                        Err(e) if e.kind() == io::ErrorKind::ConnectionReset => continue,
                        Err(e) => return Err(e),
                    };
                    self.on_datagram(n, from);
                }
                _ = self.tick.tick() => {
                    let fb = self.reasm.poll(Instant::now());
                    if !fb.nacks.is_empty() {
                        self.send_feedback(&Feedback::Nack(fb.nacks)).await?;
                    }
                    if fb.request_keyframe {
                        self.send_feedback(&Feedback::KeyframeRequest).await?;
                    }
                }
            }
        }
    }

    fn on_datagram(&mut self, n: usize, from: SocketAddr) {
        let now = Instant::now();
        let pkt = &self.buf[..n];
        let Ok(kind) = media::peek_kind(pkt) else { return };
        if self.peer != Some(from) {
            if self.peer.is_some() {
                self.reasm.reset();
            }
            self.peer = Some(from);
            self.pending.push_back(MediaEvent::PeerChanged(from));
        }
        self.last_packet = Some(now);
        self.bitrate.record(now, n as u64 * 8);
        match kind {
            PacketKind::Video => {
                if let Err(e) = self.reasm.push(pkt, now) {
                    tracing::trace!(?e, "bad video packet");
                }
            }
            PacketKind::Audio => {
                if let Ok((h, payload)) = MediaHeader::parse(pkt) {
                    self.pending.push_back(MediaEvent::Audio {
                        pts_us: h.pts_us,
                        data: Bytes::copy_from_slice(payload),
                        recv_at: now,
                    });
                }
            }
            PacketKind::Probe | PacketKind::Feedback => {}
        }
    }
}
