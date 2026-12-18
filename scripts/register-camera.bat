@echo off
rem Developer setup: registers the Iruist Camera built by scripts\build-softcam.ps1 (asks for admin).
cd /d "%~dp0.."
if not exist target\softcam-iruist\softcam.dll powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-softcam.ps1 || exit /b 1
powershell -NoProfile -Command "Start-Process -Verb RunAs -Wait '%cd%\target\softcam-iruist\softcam_installer.exe' -ArgumentList 'register','\"%cd%\target\softcam-iruist\softcam.dll\"'"
