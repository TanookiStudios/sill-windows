; Sill for Windows installer (Inno Setup). CI builds it as SillSetup.exe (and SillSetup-arm64.exe
; with /DArm64). It installs just for the current person by default, with no administrator needed;
; /ALLUSERS (or an existing copy in Program Files, which updates pass on) installs for everyone.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppName=Sill for Windows
AppVersion={#AppVersion}
AppPublisher=Tanooki Studios
AppPublisherURL=https://sillforwindows.tanookistudios.com
AppSupportURL=https://sillforwindows.tanookistudios.com/help.html
DefaultDirName={autopf}\Sill for Windows
DefaultGroupName=Sill for Windows
DisableProgramGroupPage=yes
#ifdef Arm64
OutputBaseFilename=SillSetup-arm64
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
OutputBaseFilename=SillSetup
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
Compression=lzma2
SolidCompression=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline dialog
UninstallDisplayName=Sill for Windows
UninstallDisplayIcon={app}\SillHost.exe
SetupIconFile=..\assets\icon.ico
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: "startup"; Description: "Start Sill when I sign in to Windows"
Name: "desktop"; Description: "Add a desktop shortcut"; Flags: unchecked

[Files]
#ifdef Arm64
Source: "..\dist-arm64\SillHost.exe"; DestDir: "{app}"; Flags: ignoreversion
#else
Source: "..\dist\SillHost.exe"; DestDir: "{app}"; Flags: ignoreversion
#endif
Source: "..\dist\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Sill for Windows"; Filename: "{app}\SillHost.exe"
Name: "{group}\Sill for Windows settings"; Filename: "{app}\SillHost.exe"; Parameters: "--settings"
Name: "{group}\About Maddie"; Filename: "{app}\SillHost.exe"; Parameters: "--about"
Name: "{group}\Uninstall Sill for Windows"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Sill for Windows"; Filename: "{app}\SillHost.exe"; Tasks: desktop

[Registry]
; The same entry Sill's own "Start Sill when I sign in" setting turns on and off.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Sill for Windows"; ValueData: """{app}\SillHost.exe"""; Tasks: startup; Flags: uninsdeletevalue

[Run]
; Installed for everyone (as administrator): the firewall rule goes in here, and Windows never has to
; ask. Installed just for one person, Windows asks about the firewall the first time Sill starts.
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall add rule name=""Sill for Windows"" dir=in action=allow program=""{app}\SillHost.exe"" enable=yes profile=private,domain"; Flags: runhidden; Check: IsAdminInstallMode
Filename: "{app}\SillHost.exe"; Description: "Start Sill now"; Flags: nowait postinstall skipifsilent
; An update from inside Sill (/FROM=version): Sill starts again by itself, as the person, not as administrator.
Filename: "{app}\SillHost.exe"; Parameters: "--updated-from {param:FROM|}"; Flags: nowait runasoriginaluser; Check: IsUpdate

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Sill for Windows"""; Flags: runhidden; RunOnceId: "firewall"; Check: IsAdminInstallMode

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:FROM|}') <> '';
end;
