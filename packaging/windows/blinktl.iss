#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef AppArch
  #define AppArch "x64"
#endif
#ifndef BinaryPath
  #define BinaryPath "..\..\target\release\blinktl.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
AppId={{8E74A9D1-4B3C-4F17-9A62-3D5C1B0E8F42}
AppName=BlinkTL
AppVersion={#AppVersion}
AppVerName=BlinkTL {#AppVersion}
AppPublisher=SusantiYanto
AppPublisherURL=https://github.com/susantiyanto/BlinkTL
AppSupportURL=https://github.com/susantiyanto/BlinkTL/issues
AppUpdatesURL=https://github.com/susantiyanto/BlinkTL/releases
DefaultDirName={autopf}\BlinkTL
DefaultGroupName=BlinkTL
AllowNoIcons=yes
LicenseFile=..\..\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename=blinktl-v{#AppVersion}-windows-{#AppArch}-setup
SetupIconFile=..\..\assets\icons\blinktl.ico
UninstallDisplayIcon={app}\blinktl.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
CloseApplications=yes
RestartApplications=no
#if AppArch == "x64"
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#elif AppArch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Start BlinkTL automatically when Windows starts"; GroupDescription: "Startup options:"; Flags: unchecked

[Files]
Source: "{#BinaryPath}"; DestDir: "{app}"; DestName: "blinktl.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\BlinkTL"; Filename: "{app}\blinktl.exe"
Name: "{group}\Uninstall BlinkTL"; Filename: "{uninstallexe}"
Name: "{autodesktop}\BlinkTL"; Filename: "{app}\blinktl.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "BlinkTL"; ValueData: """{app}\blinktl.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\blinktl.exe"; Description: "{cm:LaunchProgram,BlinkTL}"; Flags: nowait postinstall skipifsilent
