# Iruist

Open-source phone-as-webcam: turn an Android phone into a low-latency
system webcam + microphone for Windows (Linux and iOS planned).

Status: **Phase 1, core protocol and transport.** See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Layout
| Path | What |
|---|---|
| `crates/proto` | Wire format: media packets, control messages, camera state model |
| `crates/transport` | Packetizer, NACK reassembler, retransmit buffer, clock sync, UDP/TCP adapters |
| `crates/eptz` | Digital pan/tilt/zoom math, gesture mapping, smoothing |

## Build & test
```
cargo test
cargo test -p iruist-transport --test loopback -- --nocapture   # lossy UDP loopback
```

License: MIT.
