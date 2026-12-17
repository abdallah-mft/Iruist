//! Iruist media transport.
//!
//! Sans-IO core (`packetizer`, `retransmit`, `reassembler`, `clock`, `meter`)
//! plus thin tokio adapters (`framing`, `net`). The sans-IO parts are shared
//! verbatim by the phone (via FFI) and the desktop, and are deterministic to test.

pub mod clock;
pub mod framing;
pub mod meter;
pub mod net;
pub mod packetizer;
pub mod reassembler;
pub mod retransmit;
pub mod seq;

pub use packetizer::Packetizer;
pub use reassembler::{Frame, Reassembler, ReassemblerConfig};
pub use retransmit::RetransmitBuffer;
