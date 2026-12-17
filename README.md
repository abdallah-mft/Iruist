# Iruist

Open-source phone-as-webcam. Your phone streams hardware-encoded H.264 from
Chrome (no app install); the Windows app exposes it as a system webcam and
microphone with remote camera controls, 8x digital pan/zoom and live stats.

## Quick start (Windows 11)
1. One time: `scripts\build-vcam.bat`, then `scripts\install-vcam.bat` (admin).
   This registers the **DirectShow Softcam** virtual camera.
2. Optional mic: install [VB-Audio Cable](https://vb-audio.com/Cable/) (free).
   Pick **CABLE Output** as the microphone in Zoom/Discord.
3. `run.bat`, then allow it through Windows Firewall (Private networks).
4. On the phone (same Wi-Fi), scan the QR code in the desktop panel and open it in **Chrome**.
   Accept the self-signed certificate once, then tap **Start camera**.
5. In Zoom/OBS/Discord/Chrome, select the camera **DirectShow Softcam**.

USB: put Android platform-tools in `tools/platform-tools/` (or `C:\platform-tools`), enable USB debugging,
plug the phone in. Iruist runs `adb reverse` and opens Chrome on the phone automatically.

Options: `run.bat --out 1280x720` changes the virtual camera size (default 1920x1080).

## Features
- Phone: lens switching, flashlight, optical zoom, exposure compensation, AE lock,
  ISO, shutter, manual focus, white balance (presets + Kelvin), 720p to 4K30 / 1080p60,
  bitrate slider. Which controls appear depends on what the phone's Chrome exposes.
- Pan/zoom up to 8x: drag/pinch on the phone, or drag/scroll on the desktop preview.
  Recenter, saved presets. Mirror, flip, rotate, thirds grid.
- Every setting syncs live between the phone and the desktop panel.
- Black-screen battery saver, auto-reconnect, live stats (resolution, fps, bitrate, latency, link).

## Layout
| Path | What |
|---|---|
| `crates/desktop` | `iruist.exe`: HTTPS/WebSocket hub, H.264 decode, ePTZ render, virtual cam + mic. `web/` = phone and desktop UIs |
| `crates/eptz` | Pan/zoom math, shared with the web UI (`web/controls.js` port) |
| `crates/proto`, `crates/transport` | Native UDP protocol with NACK recovery (for future native apps) |
| `third_party/softcam` | MIT DirectShow virtual camera |

License: MIT.
