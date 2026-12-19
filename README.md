<p align="center"><img src="crates/desktop/web/logo.png" alt="Iruist logo" width="128"></p>

# Iruist

Use your Android phone as a webcam and microphone for your Windows or Linux PC. Free and open source.

Iruist shows up as a normal camera called **Iruist Camera** in Zoom, Teams, Discord, OBS, Chrome, Edge and Firefox. Connect over Wi-Fi or a USB cable, and control the phone's camera from the PC: lens, zoom, exposure, focus, white balance and more.

Iruist started because I wanted the pro features of paid phone webcam apps (manual camera controls, high resolution, a floating camera for recordings) without a subscription or a watermark. So I built it from scratch and made it free for everyone.

Website: https://iruist.w-meftah.workers.dev

![The Iruist window with the live camera preview and the control panel](website/img/app-dark.webp)

## Download

Get the latest files from [Releases](https://github.com/abdallah-mft/Iruist/releases):

- `Iruist-Setup-<version>.exe` installs the PC app on Windows.
- `Iruist-<version>-portable.zip` runs on Windows from a folder without installing.
- `iruist_<version>_amd64.deb` installs the PC app on Ubuntu, Debian, Linux Mint, Pop!_OS, Zorin, elementary, Kali and other Debian-based systems.
- `Iruist.apk` is the phone app.

## Setup

1. Install the PC app and start Iruist. On Linux: `sudo apt install ./iruist_<version>_amd64.deb`
2. Install `Iruist.apk` on the phone and open it. Or plug the phone in with USB debugging on: Iruist installs the app, opens it and connects by itself.
3. On Wi-Fi, tap Scan in the app and scan the QR code shown in Iruist, or type the 6-digit code. You do this once per phone.
4. In your call or recording app, choose **Iruist Camera**.

For the microphone on Windows, install the free [VB-Audio Cable](https://vb-audio.com/Cable/) and pick "CABLE Output" as the microphone in your app. On Linux there is nothing to install: pick **Iruist Microphone**.

On Linux the camera is a v4l2loopback device. The first time, click **Set up camera** in Iruist and enter your password: it installs and loads the camera module, which can take a few minutes.

## Features

- 720p to 1440p or 4K, up to 60 fps where the phone supports it
- Hardware video decoding on any GPU on Windows, with automatic CPU fallback
- Wi-Fi or USB, reconnects by itself after sleep or a network change
- Full camera control from the PC, tap to focus, auto-framing, profiles
- Background blur, or a picture of your choice, and color looks (warm, cool, black and white, film, vivid)
- Floating camera bubble for screen recordings (Ctrl+Alt+B on Windows)
- QR code or 6-digit pairing, and an encrypted, key-pinned connection on Wi-Fi
- 20 languages, including Arabic, Persian and Urdu from right to left
- Live phone stats on the PC: temperature, battery, encoder, dropped frames, Wi-Fi signal
- The phone rests at a low frame rate while no app uses the camera, so it stays cool
- Updates from inside the app, on the PC and the phone

## Native and light

The PC side is written in Rust: networking, encryption, video decoding, the virtual camera feed and the microphone. On Windows, video is decoded on the graphics card through Media Foundation, with a fallback to the processor. On Linux it is decoded by the system's FFmpeg. The phone app is native Kotlin and uses the phone's hardware video encoder.

- Iruist core while waiting: about 40 MB of memory and under 1% CPU (Ryzen 5 5600H)
- No Electron, no .NET or Java, no background service
- The control window uses the system's web view (WebView2 on Windows, WebKitGTK on Linux), which needs more memory while it is open

## Compared with paid apps

| | Iruist | Camo Studio | DroidCam | iVCam | Iriun |
|---|---|---|---|---|---|
| Price | **Free and open source (MIT)** | Free at 720p, Pro about $75 a year | Free at 480p, Pro about $15 | Free with watermark, about $26 | Not listed |
| Resolution | **Up to 4K and 60 fps, where the phone allows it** | 720p free, 4K and 60 fps in Pro | 480p free, 1080p and 4K in Pro | Watermark free, 4K in Pro | Not listed |
| Manual controls from the PC | **ISO, shutter, focus, white balance, zoom, profiles** | Mostly in Pro | Mostly in Pro | Mostly in Pro | Not listed |
| Wi-Fi and USB | **Switches automatically and reconnects** | Supported | Chosen by hand | Supported | Wireless (USB not listed) |
| Pairing and encrypted Wi-Fi | **6-digit code, encrypted, key-pinned** | Not listed | Not listed | Not listed | Not listed |
| Floating camera bubble | **Built in, with click-through** | Not listed | Not listed | Not listed | Not listed |
| Account needed | **No** | Yes | No | No | Not listed |

"Not listed" means the app's own website does not mention it. Other apps change their plans and prices often, so check their sites for current details.

## If the phone cannot find the PC

- Iruist shows a warning on the connect screen when Windows Firewall blocks phones on the current network. Click Allow phones and accept the admin prompt.
- On Linux, the package opens the phone port (TCP 47824) and discovery (UDP 5353) in ufw or firewalld when one is on. Another firewall needs the same two rules.
- Phone and PC need the same Wi-Fi. Guest networks and some public networks keep devices apart; use a USB cable there.
- Turn off VPNs on both, or type the PC's address in the app. Iruist lists it under "Phone can't find this PC?".
- Some antivirus apps (Avast, AVG) hold new unsigned programs for a scan the first time. Let the scan finish, or allow Iruist in the antivirus.

## Tested on

- Windows 11, and clean Windows Server 2025 and Server 2022 machines (close to Windows 10), on every change
- The Linux package installed and started on Ubuntu 22.04 and 24.04, Debian 12 and 13, Linux Mint 22 and Kali on every change, and a phone picture read through Iruist Camera on Ubuntu 22.04 and 24.04
- Android 10 to 15 on emulators on every change, including Android without Google services
- Real phones in Firebase Test Lab: Galaxy S22 and S22 Ultra (Android 16), Galaxy A14 5G, Galaxy S9 (Android 10), Pixel 5, and a tablet
- A Xiaomi phone streaming to a real PC over Wi-Fi and USB

Your phone not on the list? [TESTING.md](TESTING.md) has a 15-minute checklist and a report form. What changed in each version is in [CHANGELOG.md](CHANGELOG.md).

## Known limits

- Not code-signed. Signing certificates cost money every year and Iruist is free, so Windows shows an unknown-publisher warning. Choose More info, then Run anyway.
- The Windows Camera app and Store apps do not see the camera. They need a newer kind of virtual camera that takes a much bigger rewrite. Desktop apps like Zoom, Teams, Discord, OBS and browsers work.
- No microphone driver of its own on Windows: it only loads drivers signed with a paid certificate. Use the free VB-Audio Cable.
- On Linux, video is decoded by the processor: about 10% of one core for 1080p at 30 fps, and only while an app uses the camera.
- On Linux with Secure Boot, the camera module built by DKMS has to be enrolled once. Ubuntu asks for a password during the install, then the next boot shows an "Enroll MOK" screen.
- On Wayland, the camera bubble cannot be moved by the app (it does not snap to screen edges), and the global shortcuts are Windows only.
- Not on the Play Store, which charges to publish. Get the APK from the website or the releases page.
- Public Wi-Fi often blocks devices from seeing each other. Use USB there.

## Requirements

- Windows 10 (1809 or newer) or Windows 11, 64-bit
- Or Linux, 64-bit: Ubuntu 22.04, Debian 12 or newer, or a system based on them, with PulseAudio or PipeWire
- Android 10 or newer
- Phone and PC on the same network, or a USB cable

## Build from source

Windows needs Rust, Visual Studio Build Tools with C++, a JDK 17+ and the Android SDK.

```
scripts\register-camera.bat   (once: builds and registers the camera, asks for admin)
build.bat                     (PC app)
scripts\build-apk.bat         (phone app)
scripts\package.ps1           (setup, portable zip and APK in dist\)
```

Put Android platform-tools in `tools\platform-tools\` for USB mode.

Linux needs Rust and the packages in `scripts/linux-deps.sh`:

```
sudo scripts/linux-deps.sh                 (once: build tools, libraries, adb, v4l2loopback)
sudo packaging/linux/iruist-camera-setup   (once: loads the virtual camera)
cargo run --release -p iruist-desktop      (PC app)
scripts/package-deb.sh                     (the .deb in dist/)
```

## License

MIT. The Windows virtual camera is based on [softcam](https://github.com/tshino/softcam) (MIT). On Linux, Iruist uses [v4l2loopback](https://github.com/v4l2loopback/v4l2loopback) and FFmpeg from the system, and [tract](https://github.com/sonos/tract) (MIT or Apache-2.0) for the background effects.
