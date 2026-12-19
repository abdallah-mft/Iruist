//! Virtual webcam output: the camera call apps pick as "Iruist Camera".
//!
//! Both backends offer the same API: `VirtualCamera::open`, `send` (top-down BGR),
//! `is_connected` (an app is reading), plus `camera_registered` and `setup_camera`.

#[cfg(windows)]
mod softcam;
#[cfg(windows)]
pub use softcam::*;

#[cfg(target_os = "linux")]
mod v4l2;
#[cfg(target_os = "linux")]
pub use v4l2::*;
