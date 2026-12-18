# Builds the release downloads in dist\:
#   Iruist-Setup-<version>.exe     one-file installer (Inno Setup)
#   Iruist-<version>-portable.zip  unzip and run; settings stay in the folder
#   Iruist.apk                     the phone app
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

cargo build --release -p iruist-desktop
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
& "$PSScriptRoot\build-softcam.ps1"
& cmd /c "$PSScriptRoot\build-apk.bat"
if ($LASTEXITCODE -ne 0) { throw 'APK build failed' }
$version = ((Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value)

# Stage the app folder.
$out = Join-Path $root 'dist\Iruist'
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path "$out\platform-tools" | Out-Null
Copy-Item target\release\iruist.exe $out
Copy-Item target\softcam-iruist\softcam.dll, target\softcam-iruist\softcam_installer.exe $out
Copy-Item third_party\softcam\LICENSE "$out\softcam-LICENSE.txt"
Copy-Item tools\platform-tools\adb.exe, tools\platform-tools\AdbWinApi.dll, tools\platform-tools\AdbWinUsbApi.dll, tools\platform-tools\NOTICE.txt "$out\platform-tools"
Copy-Item Iruist.apk $out
Copy-Item LICENSE "$out\LICENSE.txt"
Set-Content "$out\VERSION" $version -NoNewline

# Portable zip: same files plus portable.txt (settings in .\data, camera set up from the app).
$portable = Join-Path $root "dist\Iruist-$version-portable"
Remove-Item $portable -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item $out $portable -Recurse
Set-Content "$portable\portable.txt" "Portable Iruist: settings are kept in the data folder next to iruist.exe.`r`nFirst run: click 'Set up camera' in the Iruist window (one admin prompt) so apps can see the Iruist Camera.`r`nNeeds Microsoft Edge WebView2 (built into Windows 11; on Windows 10 get it from microsoft.com/edge/webview2)."
$zip = Join-Path $root "dist\Iruist-$version-portable.zip"
Remove-Item $zip -ErrorAction SilentlyContinue
# .NET zip with retries: a virus scan of the fresh exe can briefly lock it (Compress-Archive gives up).
Add-Type -AssemblyName System.IO.Compression.FileSystem
for ($try = 1; ; $try++) {
    try { [IO.Compression.ZipFile]::CreateFromDirectory($portable, $zip, 'Optimal', $true); break }
    catch { if ($try -ge 10) { throw }; Remove-Item $zip -ErrorAction SilentlyContinue; Start-Sleep 2 }
}
Remove-Item $portable -Recurse -Force

# WebView2 bootstrapper (Microsoft's redistributable), fetched once.
$wv = Join-Path $root 'target\webview2\MicrosoftEdgeWebview2Setup.exe'
if (-not (Test-Path $wv)) {
    New-Item -ItemType Directory -Force -Path (Split-Path $wv) | Out-Null
    Invoke-WebRequest 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $wv
}

# Setup exe.
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 not found: winget install JRSoftware.InnoSetup' }
$env:IRUIST_VERSION = $version
& $iscc /Q (Join-Path $root 'installer\iruist.iss')
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }
Copy-Item Iruist.apk (Join-Path $root 'dist\Iruist.apk')
# Checksums: the in-app updater only runs an installer listed here.
$sums = Get-ChildItem (Join-Path $root 'dist') -File | Where-Object { $_.Name -ne 'SHA256SUMS.txt' } | ForEach-Object { "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)" }
[IO.File]::WriteAllText((Join-Path $root 'dist\SHA256SUMS.txt'), ($sums -join "`n") + "`n")
Write-Host "Built dist\Iruist-Setup-$version.exe, dist\Iruist-$version-portable.zip, dist\Iruist.apk, dist\SHA256SUMS.txt"
