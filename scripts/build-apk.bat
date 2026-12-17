@echo off
rem Builds the Android app and copies it to Iruist.apk in the project folder.
setlocal
pushd "%~dp0..\android"
call "%~dp0..\android\gradlew.bat" assembleRelease -q || (popd & exit /b 1)
popd
copy /y "%~dp0..\android\app\build\outputs\apk\release\app-release.apk" "%~dp0..\Iruist.apk" >nul
echo Built Iruist.apk
