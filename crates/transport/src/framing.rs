//! Length-prefixed framing for stream transports (control TCP, USB tunnel).
//!
//! Each frame: `len: u32 BE` + `len` bytes.

use std::io;

use iruist_proto::control::Message;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Hard cap per frame: a 4K keyframe packet stream never puts more than one
/// media packet in a frame, and control messages are capped far lower.
pub const MAX_FRAME: usize = 4 * 1024 * 1024;

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, data: &[u8]) -> io::Result<()> {
    if data.len() > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame too large"));
    }
    let mut buf = Vec::with_capacity(4 + data.len());
    buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
    buf.extend_from_slice(data);
    w.write_all(&buf).await
}

/// Read one frame into `buf` (reused across calls). Returns `Ok(false)` on clean EOF.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R, buf: &mut Vec<u8>) -> io::Result<bool> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len).await {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
        Err(e) => return Err(e),
    }
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    buf.resize(len, 0);
    r.read_exact(buf).await?;
    Ok(true)
}

pub async fn write_message<W: AsyncWrite + Unpin>(w: &mut W, m: &Message) -> io::Result<()> {
    write_frame(w, &m.encode()).await
}

/// Read one control message. `Ok(None)` on clean EOF.
pub async fn read_message<R: AsyncRead + Unpin>(r: &mut R, buf: &mut Vec<u8>) -> io::Result<Option<Message>> {
    if !read_frame(r, buf).await? {
        return Ok(None);
    }
    Message::decode(buf)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_over_duplex() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let w = tokio::spawn(async move {
            write_message(&mut a, &Message::Ping { id: 3, t_us: 9 }).await.unwrap();
            write_frame(&mut a, &[1, 2, 3]).await.unwrap();
        });
        let mut buf = Vec::new();
        assert_eq!(read_message(&mut b, &mut buf).await.unwrap(), Some(Message::Ping { id: 3, t_us: 9 }));
        assert!(read_frame(&mut b, &mut buf).await.unwrap());
        assert_eq!(buf, [1, 2, 3]);
        w.await.unwrap();
        assert!(!read_frame(&mut b, &mut buf).await.unwrap());
    }

    #[tokio::test]
    async fn rejects_huge_length() {
        let data = (u32::MAX).to_be_bytes();
        let mut r = &data[..];
        assert!(read_frame(&mut r, &mut Vec::new()).await.is_err());
    }
}
