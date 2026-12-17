//! Sender-side ring of recently sent packets for NACK-driven retransmission.

use bytes::{Bytes, BytesMut};
use iruist_proto::media::flags;

#[derive(Debug)]
pub struct RetransmitBuffer {
    slots: Vec<Option<(u32, Bytes)>>,
    mask: usize,
}

impl RetransmitBuffer {
    /// `capacity` is rounded up to a power of two. ~2048 covers 4K keyframes.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.next_power_of_two().max(16);
        Self { slots: vec![None; cap], mask: cap - 1 }
    }

    pub fn insert(&mut self, seq: u32, pkt: Bytes) {
        self.slots[seq as usize & self.mask] = Some((seq, pkt));
    }

    /// Packet for `seq`, re-flagged as a retransmission.
    pub fn get(&self, seq: u32) -> Option<Bytes> {
        match &self.slots[seq as usize & self.mask] {
            Some((s, b)) if *s == seq => {
                let mut m = BytesMut::from(&b[..]);
                m[24] |= flags::RETRANSMIT;
                Some(m.freeze())
            }
            _ => None,
        }
    }

    pub fn clear(&mut self) {
        self.slots.iter_mut().for_each(|s| *s = None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iruist_proto::media::{MediaCodec, MediaHeader, PacketKind};

    #[test]
    fn stores_and_evicts() {
        let mut r = RetransmitBuffer::new(16);
        let mut p = crate::Packetizer::with_payload(PacketKind::Video, MediaCodec::H264, 10);
        p.packetize(&[1u8; 200], 0, 0, |s, b| r.insert(s, b));
        // 20 packets in 16 slots: 0..4 evicted.
        assert!(r.get(0).is_none());
        let b = r.get(19).unwrap();
        let (h, _) = MediaHeader::parse(&b).unwrap();
        assert_eq!(h.seq, 19);
        assert!(h.flags & flags::RETRANSMIT != 0);
    }
}
