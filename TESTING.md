# Testing Iruist

Thanks for helping. About 15 minutes. You need a Windows 10 or 11 PC, or a Linux PC (Ubuntu 22.04, Debian 12 or newer, or a system based on them), and an Android 10+ phone.

## Install

1. On the PC, install the latest `Iruist-Setup` (Windows) or `iruist_<version>_amd64.deb` (Linux: `sudo apt install ./iruist_<version>_amd64.deb`) from the [releases page](https://github.com/abdallah-mft/Iruist/releases/latest).
2. On the phone, install `Iruist.apk` from the same page.

## Try these

1. Wi-Fi: open the app on the phone. Does the PC show up in the list by itself?
2. Pair by scanning the QR code on the PC, then once more by typing the 6-digit code instead.
3. Open Zoom, Teams, Discord, OBS or a browser camera test and pick **Iruist Camera**. Is the picture smooth?
4. In the Iruist window on the PC: zoom, tap to focus, switch lens, try a Look and Background blur.
5. Plug the phone in with USB debugging on. Does it switch to the cable? Unplug it: does it go back to Wi-Fi?
6. Lock the phone screen for a minute, then unlock it. Does the video come back?
7. Open the camera bubble: Ctrl+Alt+B on Windows, the Bubble button on Linux.
8. Linux: pick **Iruist Microphone** in a call app and speak into the phone.

## Tell us

Open a [test report](https://github.com/abdallah-mft/Iruist/issues/new?template=test-report.yml). Paste the phone's report:
in the app, tap **Send report** (on the first screen, or in Settings). It lists the phone, its cameras and encoders, and the
last error. It leaves out PC names and cuts addresses to the network part.

On the PC, the log is in `%APPDATA%\Iruist\iruist.log` on Windows and `~/.local/share/Iruist/iruist.log` on Linux (the Open logs button in the Iruist window). Attach it if something went wrong.
