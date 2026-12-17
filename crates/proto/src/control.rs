//! Control-plane messages (reliable channel, length-prefixed postcard).

use serde::{Deserialize, Serialize};

use crate::ProtoError;
use crate::camera::{Capabilities, CameraState, Control};

/// Max encoded control message size. Guards against hostile length prefixes.
pub const MAX_CONTROL_MSG: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Role {
    /// Phone: produces media, owns camera state.
    Sender,
    /// Desktop: consumes media.
    Receiver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkKind {
    Wifi,
    Usb,
    Ethernet,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u16,
    pub role: Role,
    pub name: String,
    /// Stable per-install id, used for pairing / auto-reconnect.
    pub device_id: [u8; 16],
    /// Non-zero when resuming a dropped session.
    pub resume_session: u64,
    pub app_version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub protocol: u16,
    pub name: String,
    pub device_id: [u8; 16],
    pub session: u64,
    /// UDP port for media; 0 = media over the control TCP connection (USB).
    pub media_port: u16,
    pub resumed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LinkStats {
    pub width: u16,
    pub height: u16,
    pub fps: f32,
    pub bitrate_kbps: u32,
    /// Glass-to-receive latency estimate, ms.
    pub latency_ms: f32,
    pub rtt_ms: f32,
    pub loss_pct: f32,
    pub dropped_frames: u32,
    pub battery_pct: u8,
    pub temperature_c: f32,
    pub charging: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Message {
    Hello(Hello),
    Welcome(Welcome),
    Capabilities(Capabilities),
    /// Full camera state with monotonic revision. Sent by the phone.
    State { rev: u64, state: CameraState },
    /// User intent from either side.
    Set(Control),
    RequestKeyframe,
    Ping { id: u32, t_us: u64 },
    Pong { id: u32, t_origin_us: u64, t_remote_us: u64 },
    Stats(LinkStats),
    /// Receiver asks the sender to throttle (e.g. desktop app in background).
    Pause(bool),
    Bye { reason: String },
}

impl Message {
    pub fn encode(&self) -> Vec<u8> {
        postcard::to_allocvec(self).expect("postcard encode is infallible for Message")
    }

    pub fn decode(buf: &[u8]) -> Result<Self, ProtoError> {
        if buf.len() > MAX_CONTROL_MSG {
            return Err(ProtoError::Malformed("control message too large"));
        }
        postcard::from_bytes(buf).map_err(|e| ProtoError::Decode(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{Viewport, VideoMode};

    #[test]
    fn message_roundtrip() {
        let msgs = vec![
            Message::Hello(Hello {
                protocol: crate::PROTOCOL_VERSION,
                role: Role::Sender,
                name: "Pixel".into(),
                device_id: [7; 16],
                resume_session: 0,
                app_version: "0.1.0".into(),
            }),
            Message::State { rev: 9, state: CameraState::default() },
            Message::Set(Control::Viewport(Viewport { zoom: 2.0, cx: 0.3, cy: 0.6 })),
            Message::Set(Control::Mode(VideoMode::FHD_60)),
            Message::Ping { id: 1, t_us: 5 },
            Message::Stats(LinkStats { fps: 59.9, ..Default::default() }),
            Message::Bye { reason: "quit".into() },
        ];
        for m in msgs {
            let b = m.encode();
            assert_eq!(Message::decode(&b).unwrap(), m);
        }
    }

    #[test]
    fn decode_garbage_is_error() {
        assert!(Message::decode(&[0xFF, 0xFF, 0xFF]).is_err());
    }
}
