//! Iruist wire protocol.
//!
//! Two planes:
//! * **Media plane** (`media`): fixed binary headers over UDP datagrams (or
//!   length-prefixed over TCP in USB mode). Video frames are fragmented into
//!   MTU-sized packets; audio is one packet per Opus frame.
//! * **Control plane** (`control`): reliable, length-prefixed `postcard`
//!   messages carrying handshake, capabilities, camera state and stats.

pub mod camera;
pub mod control;
pub mod media;

/// Protocol version. Bump on any incompatible wire change.
pub const PROTOCOL_VERSION: u16 = 1;

/// Default ports. Control is TCP, media is UDP on the same number.
pub const DEFAULT_PORT: u16 = 47_820;

/// mDNS service type advertised by the desktop receiver.
pub const MDNS_SERVICE: &str = "_iruist._udp.local.";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtoError {
    #[error("packet too short: {0} bytes")]
    TooShort(usize),
    #[error("bad magic")]
    BadMagic,
    #[error("unsupported version {0}")]
    Version(u8),
    #[error("unknown packet kind {0}")]
    Kind(u8),
    #[error("malformed packet: {0}")]
    Malformed(&'static str),
    #[error("decode error: {0}")]
    Decode(String),
}
