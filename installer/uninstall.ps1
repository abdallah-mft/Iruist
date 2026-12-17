# Removes Iruist: virtual camera, shortcuts, autostart, files. Settings in %APPDATA%\Iruist stay.
$dst = $PSScriptRoot
$exe = Join-Path $dst 'iruist.exe'
Get-Process iruist -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
Start-Sleep -Seconds 1
Start-Process -FilePath (Join-Path $dst 'softcam_installer.exe') -ArgumentList "unregister `"$(Join-Path $dst 'softcam.dll')`"" -Verb RunAs -Wait -ErrorAction SilentlyContinue
Remove-Item (Join-Path ([Environment]::GetFolderPath('Programs')) 'Iruist.lnk') -ErrorAction SilentlyContinue
Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' Iruist -ErrorAction SilentlyContinue
Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Iruist' -Recurse -ErrorAction SilentlyContinue
# This script runs from the folder it deletes: finish from a separate process.
Start-Process cmd -ArgumentList "/c timeout /t 2 >nul & rmdir /s /q `"$dst`"" -WindowStyle Hidden
Write-Host 'Iruist removed.'
