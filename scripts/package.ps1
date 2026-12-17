# Builds dist\Iruist-<version>.zip: the app, virtual camera, adb, phone APK and installer.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
cargo build --release -p iruist-desktop
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
& cmd /c "$PSScriptRoot\build-apk.bat"
if ($LASTEXITCODE -ne 0) { throw 'APK build failed' }
$version = ((Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value)
$out = Join-Path $root "dist\Iruist"
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path "$out\platform-tools" | Out-Null
Copy-Item target\release\iruist.exe $out
Copy-Item third_party\softcam\dist\bin\x64\softcam.dll $out
Copy-Item third_party\softcam\examples\softcam_installer\x64\Release\softcam_installer.exe $out
Copy-Item third_party\softcam\LICENSE "$out\softcam-LICENSE.txt"
Copy-Item tools\platform-tools\adb.exe, tools\platform-tools\AdbWinApi.dll, tools\platform-tools\AdbWinUsbApi.dll, tools\platform-tools\NOTICE.txt "$out\platform-tools"
Copy-Item Iruist.apk $out
Copy-Item LICENSE "$out\LICENSE.txt"
Copy-Item installer\install.ps1, installer\uninstall.ps1, installer\install.cmd $out
Set-Content "$out\VERSION" $version -NoNewline
$zip = Join-Path $root "dist\Iruist-$version.zip"
Remove-Item $zip -ErrorAction SilentlyContinue
Compress-Archive -Path $out -DestinationPath $zip
Write-Host "Built $zip"
