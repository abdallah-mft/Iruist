//! H.264 decoding: Media Foundation on Windows, the system's libavcodec on Linux.
//!
//! `Decoder::new`, `decode` (one Annex B access unit, calls back for each picture) and
//! `note_error` (a decode error happened) are the same on both.

#[cfg(windows)]
mod mf;
#[cfg(windows)]
pub use mf::MfDecoder as Decoder;

#[cfg(target_os = "linux")]
mod avcodec;
#[cfg(target_os = "linux")]
pub use avcodec::AvDecoder as Decoder;
