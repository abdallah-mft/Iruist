@echo off
rem Builds third_party\softcam (virtual camera DLL) with Visual Studio Build Tools.
setlocal
for /f "usebackq tokens=*" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -find MSBuild\**\Bin\MSBuild.exe`) do set MSBUILD=%%i
if not defined MSBUILD (echo MSBuild not found. Install Visual Studio Build Tools with C++. & exit /b 1)
pushd "%~dp0..\third_party\softcam"
"%MSBUILD%" src\softcam\softcam.vcxproj -m -nologo -v:q -p:Configuration=Release -p:Platform=x64 -p:PlatformToolset=v145 -p:OutDir=%CD%\dist\bin\x64\ || goto :err
"%MSBUILD%" examples\softcam_installer\softcam_installer.vcxproj -m -nologo -v:q -p:Configuration=Release -p:Platform=x64 -p:PlatformToolset=v145 || goto :err
popd
echo Built third_party\softcam\dist\bin\x64\softcam.dll
exit /b 0
:err
popd
exit /b 1
