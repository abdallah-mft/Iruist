@echo off
set ROOT=%~dp0..\third_party\softcam
"%ROOT%\examples\softcam_installer\x64\Release\softcam_installer.exe" unregister "%ROOT%\dist\bin\x64\softcam.dll"
pause
