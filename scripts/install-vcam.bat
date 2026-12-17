@echo off
rem Registers the "DirectShow Softcam" virtual camera (asks for admin via UAC).
rem Run once. The DLL must stay at this path afterwards.
set ROOT=%~dp0..\third_party\softcam
"%ROOT%\examples\softcam_installer\x64\Release\softcam_installer.exe" register "%ROOT%\dist\bin\x64\softcam.dll"
if %ERRORLEVEL%==0 (echo Virtual camera installed.) else (echo Install cancelled or failed.)
pause
