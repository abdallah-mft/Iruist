# Changelog

## 1.1.3

Keep upright. Windows stays on 1.1.0.

- Phone: **Keep upright** turns the picture with the phone. Held sideways, standing up or upside down, even with the screen off, the picture stays straight without setting the rotation by hand. It is on by default, under Orientation in the PC window. Picking a rotation by hand turns it off.

Tested on:
- Xubuntu 24.04 with a Xiaomi phone on Android 16: the picture stayed straight held sideways, upright and upside down

## 1.1.2

Steadier Wi-Fi, and fixes for Linux. Windows stays on 1.1.0.

- Phone: Wi-Fi no longer drops every few seconds on a weak signal. The phone gave up on a working link when its check took over 4 s, because seconds of video waited in the network buffer ahead of it. The buffer is now small, so the bitrate drops instead, and the check waits 10 s.
- Phone: Send report lists the last links lost, with the time and the reason, and sends them to the PC.
- PC: the log says why each phone link ended, and includes what the phone reported.
- Linux: Iruist Camera works after Iruist is restarted. With Ubuntu 24.04's v4l2loopback (0.12.7) it stopped working from the second start until a reboot.
- Linux: zoom shows in the window preview and the camera bubble, not only in the camera.

Tested on:
- Xubuntu 24.04 with a Xiaomi phone on Android 16, over USB and over weak 2.4 GHz Wi-Fi (no drop in 3 minutes, before: every 13 to 60 s)
- Four restarts of Iruist in a row, and one after loading the camera module again, each read back by ffmpeg

## 1.1.1

Fixes Wi-Fi on Linux. Windows stays on 1.1.0: nothing changed there.

- Linux: phones now connect over Wi-Fi. Iruist announced itself under the computer's own name, which avahi-daemon already answers with an IPv6 link-local address; the phone dialed that address and stayed at "trying to connect". Iruist now announces its own name, IPv4 only.
- Linux: the window preview shows the phone's video. WebKitGTK 2.52 rejected the H.264 stream as sent, so the preview stayed at "Waiting for video" while the camera worked in other apps.
- Phone: uses only IPv4 addresses for the PC, and a bad address is a failed attempt that is retried instead of a connection that hangs.

Tested on:
- Xubuntu 24.04 (WebKitGTK 2.52) with a Xiaomi phone on Android 16 over Wi-Fi
- The preview decoder in WebKitGTK 2.52 with a 1080p High-profile stream

## 1.1.0

Iruist now runs on Linux.

- Linux: a `.deb` package for Ubuntu 22.04, Debian 12 and newer, and systems based on them (Linux Mint, Pop!_OS, Zorin, elementary, Kali...).
- Linux: the camera is **Iruist Camera**, a v4l2loopback device. Set up camera in the window installs and loads it after one password prompt. Where the distribution's module does not build (Ubuntu 22.04 on kernel 6.8 and later), it builds the upstream v4l2loopback 0.15.4 instead.
- Linux: the phone microphone is **Iruist Microphone**, built in through PulseAudio or PipeWire. Nothing to install.
- Linux: the package opens the phone port and discovery in ufw or firewalld when one is on.
- Linux: start at login, in-app updates, USB mode with adb, background effects and the camera bubble work as on Windows. Video is decoded by the system's FFmpeg on the processor.
- Phone: the "nothing found" hint no longer names Windows Firewall.
- PC: the preview no longer stops when the web view has no hardware video decoder.

Tested on:
- The package installed and started on Ubuntu 22.04 and 24.04, Debian 12 and 13, Linux Mint 22 and Kali
- A phone picture streamed through Iruist Camera and read back by ffmpeg on Ubuntu 22.04 and 24.04
- The window and live preview under X11 (WebKitGTK 2.50)
- Windows 11 and Windows Server 2025 and 2022, as before

## 1.0.0 (2026-12-19)

The first stable release. No new features since 0.1.9: this version marks the app as complete and tested.

Tested on:
- Windows 11, and on clean Windows Server 2025 and Server 2022 machines (install, firewall, camera, uninstall)
- A Xiaomi phone streaming to a real PC over Wi-Fi and USB
- Android 10 to 15 on emulators, including Android without Google services
- Real phones in Firebase Test Lab: Galaxy S22 and S22 Ultra (Android 16), Galaxy A14 5G (Android 14), Galaxy S9 (Android 10), Pixel 5 (Android 11), and a 10-inch tablet

## 0.1.9 (2026-12-19)

- Phone: idles at 10 fps and a low bitrate while nobody watches, to stay cool and save battery. Full quality is back about a second after an app opens the camera.
- Phone: Check for updates on the first screen.
- PC: the stats row shows phone temperature, encoder, frames sent and dropped, and Wi-Fi signal.
- PC: the pairing QR code is drawn in the app's style.

## 0.1.8 (2026-12-18)

- Phone: says why a connection failed (firewall, other network, Iruist not running, secure connection failed).
- Phone: QR scanning without Google Play services.
- Phone: Send report, with the phone, cameras, encoders and last error.
- Phone: the first screen scrolls on short screens.

## 0.1.7 (2026-12-18)

- Phones on networks Windows calls Public can find the PC. The connect screen warns when the firewall blocks phones and fixes it in one click.
- 20 languages on the PC and the phone, right-to-left safe.
- Color looks, and background blur or a picture.
- QR code pairing. USB installs the phone app by itself.

## 0.1.1 to 0.1.6 (2026-12-18)

- In-app updates from GitHub releases, an update check button, Report a problem.
- Fixes: the installed copy failing to start, the pairing dialog closing on Wi-Fi, and security audit fixes.

## 0.1.0 (2026-12-18)

- First release: phone as a webcam over Wi-Fi or USB, full camera control from the PC, the floating camera bubble, pairing with a code and an encrypted, key-pinned Wi-Fi link, profiles, auto-framing, adaptive bitrate, start with Windows.
