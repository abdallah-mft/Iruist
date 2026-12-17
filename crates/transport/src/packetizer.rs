//! Splits encoded frames into MTU-sized media packets.

use bytes::{BufMut, Bytes, BytesMut};
use iruist_proto::media::{HEADER_LEN, MAX_PAYLOAD, MediaCodec, MediaHeader, PacketKind};

#[derive(Debug)]
pub struct Packetizer {
    kind: PacketKind,
    codec: MediaCodec,
    seq: u32,
    frame_id: u32,
    max_payload: usize,
}

impl Packetizer {
    pub fn new(kind: PacketKind, codec: MediaCodec) -> Self {
        Self::with_payload(kind, codec, MAX_PAYLOAD)
    }

    pub fn with_payload(kind: PacketKind, codec: MediaCodec, max_payload: usize) -> Self {
        assert!(max_payload > 0);
        Self { kind, codec, seq: 0, frame_id: 0, max_payload }
    }

    pub fn set_codec(&mut self, codec: MediaCodec) {
        self.codec = codec;
    }

    /// Next frame id that will be assigned.
    pub fn next_frame_id(&self) -> u32 {
        self.frame_id
    }

    /// Packetize one encoded frame. Calls `emit(seq, packet)` per packet.
    pub fn packetize(&mut self, data: &[u8], pts_us: u64, flags: u8, mut emit: impl FnMut(u32, Bytes)) {
        let count = data.len().div_ceil(self.max_payload).max(1);
        assert!(count <= u16::MAX as usize, "frame too large");
        // Spread payload evenly so the last packet is not tiny.
        let per = data.len().div_ceil(count).max(1);
        let mut chunks = data.chunks(per);
        for idx in 0..count {
            let chunk = chunks.next().unwrap_or(&[]);
            let h = MediaHeader {
                kind: self.kind,
                seq: self.seq,
                frame_id: self.frame_id,
                frag_idx: idx as u16,
                frag_count: count as u16,
                pts_us,
                flags,
                codec: self.codec,
            };
            let mut b = BytesMut::with_capacity(HEADER_LEN + chunk.len());
            b.put_slice(&h.to_bytes());
            b.put_slice(chunk);
            emit(self.seq, b.freeze());
            self.seq = self.seq.wrapping_add(1);
        }
        self.frame_id = self.frame_id.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_evenly() {
        let mut p = Packetizer::with_payload(PacketKind::Video, MediaCodec::H264, 100);
        let data: Vec<u8> = (0..250u32).map(|i| i as u8).collect();
        let mut out = Vec::new();
        p.packetize(&data, 7, 0, |s, b| out.push((s, b)));
        assert_eq!(out.len(), 3);
        let mut joined = Vec::new();
        for (i, (s, b)) in out.iter().enumerate() {
            let (h, pl) = MediaHeader::parse(b).unwrap();
            assert_eq!(*s, i as u32);
            assert_eq!(h.frag_idx as usize, i);
            assert_eq!(h.frag_count, 3);
            assert!(pl.len() >= 82, "even split");
            joined.extend_from_slice(pl);
        }
        assert_eq!(joined, data);
        p.packetize(&[], 8, 0, |_, b| assert_eq!(MediaHeader::parse(&b).unwrap().0.frame_id, 1));
    }
}
