# Iruist installer: per-user, no admin except one prompt to register the virtual camera.
# Run install.cmd from the unzipped folder.
$ErrorActionPreference = 'Stop'
$src = $PSScriptRoot
$dst = Join-Path $env:LOCALAPPDATA 'Programs\Iruist'
$exe = Join-Path $dst 'iruist.exe'

Write-Host "Installing Iruist to $dst"
# A running copy locks its files: close it first.
Get-Process iruist -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | ForEach-Object {
    Write-Host 'Closing the running Iruist...'
    $_ | Stop-Process -Force
    Start-Sleep -Seconds 1
}
New-Item -ItemType Directory -Force -Path $dst | Out-Null
Copy-Item -Path (Join-Path $src '*') -Destination $dst -Recurse -Force

# Virtual camera (DirectShow): registering it needs admin once (UAC prompt).
Write-Host 'Registering the virtual camera (accept the admin prompt)...'
$reg = Start-Process -FilePath (Join-Path $dst 'softcam_installer.exe') -ArgumentList "register `"$(Join-Path $dst 'softcam.dll')`"" -Verb RunAs -Wait -PassThru
if ($reg.ExitCode -ne 0) { Write-Warning 'Virtual camera not registered. Run install.cmd again to retry.' }

# Start menu shortcut.
$shell = New-Object -ComObject WScript.Shell
$lnk = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Iruist.lnk'))
$lnk.TargetPath = $exe
$lnk.WorkingDirectory = $dst
$lnk.Description = 'Use your phone as a webcam'
$lnk.Save()

# Apps & features entry.
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Iruist'
New-Item -Path $key -Force | Out-Null
$version = (Get-Content (Join-Path $dst 'VERSION') -ErrorAction SilentlyContinue) -join ''
Set-ItemProperty $key DisplayName 'Iruist'
Set-ItemProperty $key DisplayVersion $version
Set-ItemProperty $key Publisher 'Iruist (open source)'
Set-ItemProperty $key DisplayIcon $exe
Set-ItemProperty $key InstallLocation $dst
Set-ItemProperty $key UninstallString "powershell -NoProfile -ExecutionPolicy Bypass -File `"$(Join-Path $dst 'uninstall.ps1')`""
Set-ItemProperty $key NoModify 1
Set-ItemProperty $key NoRepair 1

Write-Host 'Done. Starting Iruist.'
Start-Process $exe
