; Iruist setup (Inno Setup 6). Built by scripts\package.ps1, which stages the files in dist\Iruist.
; One setup .exe: app, Iruist Camera (registered here), adb for USB, the phone APK,
; Microsoft Edge WebView2 when Windows lacks it, and a firewall rule.

#define AppVersion GetEnv("IRUIST_VERSION")
#if AppVersion == ""
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6F3D2B1A-7C55-4E0B-9A41-1D2C3E4F5A60}
AppName=Iruist
AppVersion={#AppVersion}
AppVerName=Iruist {#AppVersion}
AppPublisher=Iruist (open source)
DefaultDirName={autopf}\Iruist
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 1809 or newer (WebView2 and the camera need it).
MinVersion=10.0.17763
OutputDir=..\dist
OutputBaseFilename=Iruist-Setup-{#AppVersion}
SetupIconFile=..\crates\desktop\assets\iruist.ico
UninstallDisplayIcon={app}\iruist.exe
UninstallDisplayName=Iruist
LicenseFile=..\LICENSE
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
CloseApplications=force
RestartApplications=no

[Tasks]
Name: desktopicon; Description: "Desktop shortcut"; Flags: unchecked
Name: autostart; Description: "Start with Windows (waits in the tray)"; Flags: unchecked

[Files]
Source: "..\dist\Iruist\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion; Excludes: "portable.txt,install.ps1,uninstall.ps1,install.cmd"
Source: "..\target\webview2\MicrosoftEdgeWebview2Setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall; Check: NeedsWebView2

[Icons]
Name: "{autoprograms}\Iruist"; Filename: "{app}\iruist.exe"; Comment: "Use your phone as a webcam"
Name: "{autodesktop}\Iruist"; Filename: "{app}\iruist.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Iruist"; ValueData: """{app}\iruist.exe"" --tray"; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{tmp}\MicrosoftEdgeWebview2Setup.exe"; Parameters: "/silent /install"; StatusMsg: "Installing Microsoft Edge WebView2..."; Check: NeedsWebView2; Flags: waituntilterminated
Filename: "{app}\softcam_installer.exe"; Parameters: "register ""{app}\softcam.dll"""; StatusMsg: "Registering the Iruist Camera..."; Flags: waituntilterminated
; Phones reach the PC on private networks. Public networks stay closed unless the user allows it.
; Every rule for the exe goes first, including block rules the Windows prompt makes when
; only one network type is ticked (a block rule beats any allow). Then one allow rule for
; all network types: Windows calls most home Wi-Fi "Public". Only the paired TLS port is
; reachable from the network.
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\iruist.exe"""; Flags: runhidden waituntilterminated
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Iruist"" dir=in action=allow program=""{app}\iruist.exe"" profile=any"; Flags: runhidden waituntilterminated
Filename: "{app}\iruist.exe"; Description: "Start Iruist"; Flags: nowait postinstall skipifsilent runasoriginaluser
; In-app updates install silently: start the new version straight away.
Filename: "{app}\iruist.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im iruist.exe"; Flags: runhidden; RunOnceId: "StopApp"
Filename: "{app}\softcam_installer.exe"; Parameters: "unregister ""{app}\softcam.dll"""; Flags: waituntilterminated; RunOnceId: "UnregisterCamera"
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=all program=""{app}\iruist.exe"""; Flags: runhidden; RunOnceId: "Firewall"

[Code]
const WebView2Key = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';

function HasWebView2(Root: Integer; Key: String): Boolean;
var v: String;
begin
  Result := RegQueryStringValue(Root, Key, 'pv', v) and (v <> '') and (v <> '0.0.0.0');
end;

function NeedsWebView2: Boolean;
begin
  Result := not (HasWebView2(HKLM, 'SOFTWARE\WOW6432Node\' + WebView2Key)
    or HasWebView2(HKLM, 'SOFTWARE\' + WebView2Key)
    or HasWebView2(HKCU, 'Software\' + WebView2Key));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var Code: Integer;
begin
  // The tray app keeps running with its window closed: stop it so files can be replaced.
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im iruist.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Result := '';
end;
