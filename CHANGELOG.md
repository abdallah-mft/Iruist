# Changelog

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
