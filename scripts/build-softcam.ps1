# Builds Iruist's virtual camera (softcam renamed "Iruist Camera", own class id) and its
# register tool into target\softcam-iruist, with the C runtime linked in (no VC++ Redist).
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$msbuild = & $vswhere -latest -products * -requires Microsoft.Component.MSBuild -find 'MSBuild\**\Bin\MSBuild.exe' | Select-Object -First 1
if (-not $msbuild) { throw 'MSBuild not found: install Visual Studio Build Tools with C++' }
$toolset = (Get-ChildItem (Join-Path (Split-Path (Split-Path (Split-Path $msbuild))) 'Microsoft\VC\*\Platforms\x64\PlatformToolsets\*') -Directory |
    Sort-Object Name -Descending | Select-Object -First 1).Name
# _CL_ is appended to every cl.exe command line, so /MT wins over the project's /MD.
$env:_CL_ = '/MT'
$out = Join-Path $root 'target\softcam-iruist\'
# A running app or camera user keeps softcam.dll loaded: a loaded DLL can still be renamed.
$dll = Join-Path $out 'softcam.dll'
if (Test-Path $dll) {
    Get-ChildItem $out -Filter 'softcam.dll.old*' | Remove-Item -ErrorAction SilentlyContinue
    try { Remove-Item $dll -ErrorAction Stop } catch { Rename-Item $dll "softcam.dll.old$(Get-Random)" }
}
$common = @('/p:Configuration=Release', '/p:Platform=x64', "/p:PlatformToolset=$toolset", '/p:PostBuildEventUseInBuild=false',
    "/p:OutDir=$out", '/m', '/v:m', '/nologo')
& $msbuild (Join-Path $root 'third_party\softcam\softcam.sln') /t:softcam:Rebuild @common
if ($LASTEXITCODE -ne 0) { throw 'softcam build failed' }
& $msbuild (Join-Path $root 'third_party\softcam\examples\softcam_installer\softcam_installer.vcxproj') "/p:IntDir=$(Join-Path $root 'target\softcam-obj\installer\')" "/p:SolutionDir=$(Join-Path $root 'third_party\softcam\')" @common
if ($LASTEXITCODE -ne 0) { throw 'softcam_installer build failed' }
Write-Host "Built $out"
