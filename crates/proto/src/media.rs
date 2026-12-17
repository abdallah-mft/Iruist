//! Media-plane packet format.
//!
//! ```text
//! 0      2   3   4       8       12    14    16          24  25  26  28
//! | "IR" |ver|kind| seq  |frame_id|frag |count|  pts_us   |flg|cdc|rsv|
//! ```
//! All integers big-endian. Followed by payload.

use crate::ProtoError;

pub const MAGIC: [u8; 2] = *b"IR";
pub const MEDIA_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 28;
/// Conservative UDP payload size that survives VPNs / Wi-Fi without IP fragmentation.
pub const DEFAULT_MTU: usize = 1200;
pub const MAX_PAYLOAD: usize = DEFAULT_MTU - HEADER_LEN;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketKind {
    Video = 0,
    Audio = 1,
    /// Receiver -> sender feedback (NACK / keyframe request).
    Feedback = 2,
    /// Keep-alive / NAT hole punch, no payload.
    Probe = 3,
}

impl TryFrom<u8> for PacketKind {
    type Error = ProtoError;
    fn try_from(v: u8) -> Result<Self, ProtoError> {
        Ok(match v {
            0 => Self::Video,
            1 => Self::Audio,
            2 => Self::Feedback,
            3 => Self::Probe,
            k => return Err(ProtoError::Kind(k)),
        })
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaCodec {
    #[default]
    H264 = 0,
    Hevc = 1,
    Opus = 2,
}

impl TryFrom<u8> for MediaCodec {
    type Error = ProtoError;
    fn try_from(v: u8) -> Result<Self, ProtoError> {
        Ok(match v {
            0 => Self::H264,
            1 => Self::Hevc,
            2 => Self::Opus,
            _ => return Err(ProtoError::Malformed("codec")),
        })
    }
}

pub mod flags {
    /// Frame is an IDR / random access point.
    pub const KEYFRAME: u8 = 1 << 0;
    /// Payload carries codec config (SPS/PPS/VPS) prepended.
    pub const CONFIG: u8 = 1 << 1;
    /// Packet is a retransmission.
    pub const RETRANSMIT: u8 = 1 << 2;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaHeader {
    pub kind: PacketKind,
    /// Per-stream packet sequence number (wraps).
    pub seq: u32,
    /// Frame counter (wraps). Audio: packet counter.
    pub frame_id: u32,
    pub frag_idx: u16,
    pub frag_count: u16,
    /// Capture timestamp in microseconds on the sender's monotonic clock.
    pub pts_us: u64,
    pub flags: u8,
    pub codec: MediaCodec,
}

impl MediaHeader {
    pub fn write(&self, out: &mut [u8]) {
        debug_assert!(out.len() >= HEADER_LEN);
        out[0..2].copy_from_slice(&MAGIC);
        out[2] = MEDIA_VERSION;
        out[3] = self.kind as u8;
        out[4..8].copy_from_slice(&self.seq.to_be_bytes());
        out[8..12].copy_from_slice(&self.frame_id.to_be_bytes());
        out[12..14].copy_from_slice(&self.frag_idx.to_be_bytes());
        out[14..16].copy_from_slice(&self.frag_count.to_be_bytes());
        out[16..24].copy_from_slice(&self.pts_us.to_be_bytes());
        out[24] = self.flags;
        out[25] = self.codec as u8;
        out[26] = 0;
        out[27] = 0;
    }

    pub fn to_bytes(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        self.write(&mut b);
        b
    }

    /// Parse a header, returning it and the payload slice.
    pub fn parse(buf: &[u8]) -> Result<(Self, &[u8]), ProtoError> {
        if buf.len() < HEADER_LEN {
            return Err(ProtoError::TooShort(buf.len()));
        }
        if buf[0..2] != MAGIC {
            return Err(ProtoError::BadMagic);
        }
        if buf[2] != MEDIA_VERSION {
            return Err(ProtoError::Version(buf[2]));
        }
        let u32_at = |i: usize| u32::from_be_bytes(buf[i..i + 4].try_into().unwrap());
        let u16_at = |i: usize| u16::from_be_bytes(buf[i..i + 2].try_into().unwrap());
        let h = Self {
            kind: PacketKind::try_from(buf[3])?,
            seq: u32_at(4),
            frame_id: u32_at(8),
            frag_idx: u16_at(12),
            frag_count: u16_at(14),
            pts_us: u64::from_be_bytes(buf[16..24].try_into().unwrap()),
            flags: buf[24],
            codec: MediaCodec::try_from(buf[25])?,
        };
        if h.frag_count == 0 || h.frag_idx >= h.frag_count {
            return Err(ProtoError::Malformed("fragment index"));
        }
        Ok((h, &buf[HEADER_LEN..]))
    }

    pub fn is_keyframe(&self) -> bool {
        self.flags & flags::KEYFRAME != 0
    }
}

/// Receiver -> sender feedback carried in a `PacketKind::Feedback` packet.
///
/// Layout after the 4-byte prefix (`"IR"`, version, kind):
/// `type:u8` then for NACK `count:u16` + `count * seq:u32`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feedback {
    Nack(Vec<u32>),
    KeyframeRequest,
    /// Receiver estimate for adaptive bitrate: loss in 1/256 units, jitter us.
    Report { loss_q8: u8, jitter_us: u32, recv_kbps: u32 },
}

const FB_NACK: u8 = 0;
const FB_KEYFRAME: u8 = 1;
const FB_REPORT: u8 = 2;
/// Max NACK entries per feedback packet (fits in DEFAULT_MTU).
pub const MAX_NACKS: usize = 256;

impl Feedback {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(16);
        v.extend_from_slice(&MAGIC);
        v.push(MEDIA_VERSION);
        v.push(PacketKind::Feedback as u8);
        match self {
            Feedback::Nack(seqs) => {
                let n = seqs.len().min(MAX_NACKS);
                v.push(FB_NACK);
                v.extend_from_slice(&(n as u16).to_be_bytes());
                for s in &seqs[..n] {
                    v.extend_from_slice(&s.to_be_bytes());
                }
            }
            Feedback::KeyframeRequest => v.push(FB_KEYFRAME),
            Feedback::Report { loss_q8, jitter_us, recv_kbps } => {
                v.push(FB_REPORT);
                v.push(*loss_q8);
                v.extend_from_slice(&jitter_us.to_be_bytes());
                v.extend_from_slice(&recv_kbps.to_be_bytes());
            }
        }
        v
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtoError> {
        if buf.len() < 5 {
            return Err(ProtoError::TooShort(buf.len()));
        }
        if buf[0..2] != MAGIC {
            return Err(ProtoError::BadMagic);
        }
        if buf[2] != MEDIA_VERSION {
            return Err(ProtoError::Version(buf[2]));
        }
        if buf[3] != PacketKind::Feedback as u8 {
            return Err(ProtoError::Kind(buf[3]));
        }
        let body = &buf[5..];
        match buf[4] {
            FB_NACK => {
                if body.len() < 2 {
                    return Err(ProtoError::Malformed("nack count"));
                }
                let n = u16::from_be_bytes([body[0], body[1]]) as usize;
                let rest = &body[2..];
                if rest.len() < n * 4 || n > MAX_NACKS {
                    return Err(ProtoError::Malformed("nack list"));
                }
                Ok(Feedback::Nack(
                    rest.chunks_exact(4)
                        .take(n)
                        .map(|c| u32::from_be_bytes(c.try_into().unwrap()))
                        .collect(),
                ))
            }
            FB_KEYFRAME => Ok(Feedback::KeyframeRequest),
            FB_REPORT => {
                if body.len() < 9 {
                    return Err(ProtoError::Malformed("report"));
                }
                Ok(Feedback::Report {
                    loss_q8: body[0],
                    jitter_us: u32::from_be_bytes(body[1..5].try_into().unwrap()),
                    recv_kbps: u32::from_be_bytes(body[5..9].try_into().unwrap()),
                })
            }
            _ => Err(ProtoError::Malformed("feedback type")),
        }
    }
}

/// Peek the packet kind without full parsing.
pub fn peek_kind(buf: &[u8]) -> Result<PacketKind, ProtoError> {
    if buf.len() < 4 {
        return Err(ProtoError::TooShort(buf.len()));
    }
    if buf[0..2] != MAGIC {
        return Err(ProtoError::BadMagic);
    }
    PacketKind::try_from(buf[3])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let h = MediaHeader {
            kind: PacketKind::Video,
            seq: 0xDEAD_BEEF,
            frame_id: 42,
            frag_idx: 3,
            frag_count: 7,
            pts_us: 123_456_789_012,
            flags: flags::KEYFRAME | flags::CONFIG,
            codec: MediaCodec::Hevc,
        };
        let mut buf = h.to_bytes().to_vec();
        buf.extend_from_slice(b"payload");
        let (p, payload) = MediaHeader::parse(&buf).unwrap();
        assert_eq!(p, h);
        assert_eq!(payload, b"payload");
        assert!(p.is_keyframe());
    }

    #[test]
    fn header_rejects_garbage() {
        assert_eq!(MediaHeader::parse(&[0; 4]), Err(ProtoError::TooShort(4)));
        assert_eq!(MediaHeader::parse(&[0; HEADER_LEN]), Err(ProtoError::BadMagic));
        let mut h = MediaHeader {
            kind: PacketKind::Video,
            seq: 0,
            frame_id: 0,
            frag_idx: 2,
            frag_count: 2,
            pts_us: 0,
            flags: 0,
            codec: MediaCodec::H264,
        }
        .to_bytes();
        assert!(MediaHeader::parse(&h).is_err());
        h[3] = 99;
        assert_eq!(MediaHeader::parse(&h), Err(ProtoError::Kind(99)));
    }

    #[test]
    fn feedback_roundtrip() {
        for fb in [
            Feedback::Nack(vec![1, 2, u32::MAX]),
            Feedback::KeyframeRequest,
            Feedback::Report { loss_q8: 12, jitter_us: 3400, recv_kbps: 20_000 },
        ] {
            let b = fb.encode();
            assert_eq!(peek_kind(&b).unwrap(), PacketKind::Feedback);
            assert_eq!(Feedback::decode(&b).unwrap(), fb);
        }
    }

    #[test]
    fn nack_truncated_to_mtu() {
        let fb = Feedback::Nack((0..1000).collect());
        let b = fb.encode();
        assert!(b.len() <= DEFAULT_MTU + 64);
        match Feedback::decode(&b).unwrap() {
            Feedback::Nack(v) => assert_eq!(v.len(), MAX_NACKS),
            _ => panic!(),
        }
    }
}
