; OpenGrid Plugin Manager installer for Windows (Inno Setup 6 or later). scripts\build_win.bat runs:
;   iscc /DAppVersion=0.2.0 /DRoot=<repository> installer\windows\OpenGridPluginManager.iss
; after building target\release\ogpm-gui.exe and ogpm.exe for x64.

#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef Root
  #error Root (the repository folder) is required
#endif

[Setup]
AppId={{3F6B8E2A-91C4-4D7B-A5E0-2C8D41F97B36}
AppName=OpenGrid Plugin Manager
AppVersion={#AppVersion}
AppVerName=OpenGrid Plugin Manager {#AppVersion}
AppPublisher=OpenGrid
AppPublisherURL=https://opengrid.studio
AppSupportURL=https://github.com/MistaMin/OpenGridPluginManager
DefaultDirName={autopf}\OpenGrid Plugin Manager
DisableProgramGroupPage=yes
LicenseFile={#Root}\LICENSE
OutputDir={#Root}\dist
OutputBaseFilename=OpenGrid-Plugin-Manager-{#AppVersion}-windows-x64-setup
SetupIconFile={#Root}\app\resources\AppIcon.ico
UninstallDisplayIcon={app}\AppIcon.ico
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
; An update started from the running manager closes it first.
CloseApplications=yes
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
VersionInfoVersion={#AppVersion}
VersionInfoCompany=OpenGrid
VersionInfoProductName=OpenGrid Plugin Manager

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Root}\target\release\ogpm-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\target\release\ogpm.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\app\resources\AppIcon.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Root}\THIRD_PARTY_LICENSES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\OpenGrid Plugin Manager"; Filename: "{app}\ogpm-gui.exe"; IconFilename: "{app}\AppIcon.ico"
Name: "{autodesktop}\OpenGrid Plugin Manager"; Filename: "{app}\ogpm-gui.exe"; IconFilename: "{app}\AppIcon.ico"; Tasks: desktopicon

[Run]
; The installer runs as administrator; the manager starts as the user who ran it.
Filename: "{app}\ogpm-gui.exe"; Description: "{cm:LaunchProgram,OpenGrid Plugin Manager}"; Flags: nowait postinstall skipifsilent runasoriginaluser
