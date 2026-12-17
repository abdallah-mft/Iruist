//! End-to-end UDP loopback with simulated packet loss.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iruist_proto::media::{MediaCodec, flags};
use iruist_transport::ReassemblerConfig;
use iruist_transport::net::{MediaEvent, MediaReceiver, MediaSender};
use tokio::net::UdpSocket;


#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frames_survive_loss_with_low_latency() {
    let recv_sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let recv_addr = recv_sock.local_addr().unwrap();
    let send_sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let send_addr = send_sock.local_addr().unwrap();

    // Relay: sender -> relay -> receiver (lossy); receiver feedback goes straight to sender.
    let relay = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let relay_addr: SocketAddr = relay.local_addr().unwrap();
    {
        let relay = relay.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 65536];
            let mut n_pkts = 0u64;
            loop {
                let (n, from) = relay.recv_from(&mut buf).await.unwrap();
                if from == send_addr {
                    n_pkts += 1;
                    if n_pkts.is_multiple_of(37) {
                        continue;
                    }
                    relay.send_to(&buf[..n], recv_addr).await.unwrap();
                } else {
                    relay.send_to(&buf[..n], send_addr).await.unwrap();
                }
            }
        });
    }

    let mut rx = MediaReceiver::new(recv_sock.clone(), ReassemblerConfig::default());
    let mut tx = MediaSender::new(send_sock.clone(), relay_addr, MediaCodec::H264);

    const FRAMES: u32 = 180;
    let sender = tokio::spawn(async move {
        let mut fb_buf = vec![0u8; 2048];
        let mut ticker = tokio::time::interval(Duration::from_micros(16_667));
        let t0 = Instant::now();
        let mut force_kf = false;
        let mut i = 0u32;
        while i < FRAMES {
            tokio::select! {
                _ = ticker.tick() => {
                    let kf = i.is_multiple_of(60) || force_kf;
                    force_kf = false;
                    // 1080p-ish frame sizes: 60 KB keyframes, 12 KB P-frames.
                    let size = if kf { 60_000 } else { 12_000 };
                    let mut data = vec![(i % 251) as u8; size];
                    data[..4].copy_from_slice(&i.to_be_bytes());
                    let pts = t0.elapsed().as_micros() as u64;
                    tx.send_video(&data, pts, if kf { flags::KEYFRAME } else { 0 }).await.unwrap();
                    i += 1;
                }
                r = send_sock.recv_from(&mut fb_buf) => {
                    if let Ok((n, _)) = r {
                        let act = tx.on_feedback(&fb_buf[..n]).await.unwrap();
                        force_kf |= act.keyframe_requested;
                    }
                }
            }
        }
        // Keep serving NACKs briefly.
        let end = Instant::now() + Duration::from_millis(200);
        while let Ok(Ok((n, _))) = tokio::time::timeout_at(end.into(), send_sock.recv_from(&mut fb_buf)).await {
            tx.on_feedback(&fb_buf[..n]).await.unwrap();
        }
        (tx.retransmitted, t0)
    });

    let mut delivered = 0u32;
    let mut last_id: Option<u64> = None;
    let mut max_assembly = Duration::ZERO;
    let deadline = Instant::now() + Duration::from_secs(10);
    while delivered < FRAMES {
        let ev = match tokio::time::timeout_at(deadline.into(), rx.next()).await {
            Ok(r) => r.unwrap(),
            Err(_) => break,
        };
        if let MediaEvent::Video(f) = ev {
            if let Some(l) = last_id {
                assert!(f.frame_id > l, "frames must be in order");
            }
            last_id = Some(f.frame_id);
            let id = u32::from_be_bytes(f.data[..4].try_into().unwrap());
            assert_eq!(id as u64, f.frame_id, "payload matches frame id");
            max_assembly = max_assembly.max(f.completed_at - f.first_packet_at);
            delivered += 1;
            if f.frame_id == FRAMES as u64 - 1 {
                break;
            }
        }
    }
    let (retransmitted, _) = sender.await.unwrap();
    let stats = rx.reassembler().stats();
    println!("delivered={delivered} retransmitted={retransmitted} max_assembly={max_assembly:?} {stats:?}");
    assert!(retransmitted > 0, "loss should trigger NACK retransmissions");
    assert!(delivered as f32 >= FRAMES as f32 * 0.95, "delivered {delivered}/{FRAMES}");
    assert!(max_assembly < Duration::from_millis(50), "assembly {max_assembly:?}");
}
