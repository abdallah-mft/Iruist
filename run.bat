@echo off
rem Starts Iruist. Builds only if the exe is missing; use build.bat after code changes.
cd /d "%~dp0"
if not exist target\release\iruist.exe call build.bat || exit /b 1
target\release\iruist.exe %*
