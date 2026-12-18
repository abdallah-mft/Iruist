<p align="center"><img src="crates/desktop/web/logo.png" alt="Iruist logo" width="128"></p>

# Iruist

Use your Android phone as a webcam and microphone for your Windows PC. Free and open source.

Iruist shows up as a normal camera called **Iruist Camera** in Zoom, Teams, Discord, OBS, Chrome and Edge. Connect over Wi-Fi or a USB cable, and control the phone's camera from the PC: lens, zoom, exposure, focus, white balance and more.

Website: https://iruist.w-meftah.workers.dev

![The Iruist window with the live camera preview and the control panel](website/img/app-dark.webp)

## Download

Get the latest files from [Releases](https://github.com/abdallah-mft/Iruist/releases):

- `Iruist-Setup-<version>.exe` installs the PC app.
- `Iruist-<version>-portable.zip` runs from a folder without installing.
- `Iruist.apk` is the phone app.

## Setup

1. Run the setup on the PC and start Iruist.
2. Install `Iruist.apk` on the phone and open it.
3. On Wi-Fi, pick your PC and enter the 6-digit code shown in Iruist under This PC. You do this once per phone.
4. Or plug the phone in with USB debugging on. The app opens and connects by itself.
5. In your call or recording app, choose **Iruist Camera**.

For the microphone, install the free [VB-Audio Cable](https://vb-audio.com/Cable/) and pick "CABLE Output" as the microphone in your app.

## Features

- 720p to 1440p or 4K, up to 60 fps where the phone supports it
- Hardware video decoding on any GPU, with automatic CPU fallback
- Wi-Fi or USB, reconnects by itself after sleep or a network change
- Full camera control from the PC, tap to focus, auto-framing, profiles
- Floating camera bubble for screen recordings (Ctrl+Alt+B)
- Pairing code and encrypted, key-pinned connection on Wi-Fi

## Compared with paid apps

| | Iruist | Camo Studio | DroidCam | iVCam |
|---|---|---|---|---|
| Price | **Free and open source (MIT)** | Free at 720p, Pro about $75 a year | Free at 480p, Pro about $15 | Free with watermark, about $26 |
| Resolution | **Up to 4K and 60 fps, where the phone allows it** | 720p free, 4K and 60 fps in Pro | 480p free, 1080p and 4K in Pro | Watermark free, 4K in Pro |
| Manual controls from the PC | **ISO, shutter, focus, white balance, zoom, profiles** | Mostly in Pro | Mostly in Pro | Mostly in Pro |
| Wi-Fi and USB | **Switches automatically and reconnects** | Supported | Chosen by hand | Supported |
| Pairing and encrypted Wi-Fi | **6-digit code, encrypted, key-pinned** | Not listed | Not listed | Not listed |
| Floating camera bubble | **Built in, with click-through** | Not listed | Not listed | Not listed |
| Account needed | **No** | Yes | No | No |

Other apps change their plans and prices often, so check their sites for current details.

## Requirements

- Windows 10 (1809 or newer) or Windows 11, 64-bit
- Android 10 or newer
- Phone and PC on the same network, or a USB cable

The camera works in apps that use DirectShow cameras. It does not appear in the Windows Camera app. Public Wi-Fi often blocks devices from seeing each other; use USB there.

## Build from source

Needs Rust, Visual Studio Build Tools with C++, a JDK 17+ and the Android SDK.

```
scripts\register-camera.bat   (once: builds and registers the camera, asks for admin)
build.bat                     (PC app)
scripts\build-apk.bat         (phone app)
scripts\package.ps1           (setup, portable zip and APK in dist\)
```

Put Android platform-tools in `tools\platform-tools\` for USB mode.

## License

MIT. The virtual camera is based on [softcam](https://github.com/tshino/softcam) (MIT).
