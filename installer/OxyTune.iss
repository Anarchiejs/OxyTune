; OxyTune Windows installer
; Build with Inno Setup 6: ISCC.exe installer\OxyTune.iss

#ifndef MyAppVersion
  #define MyAppVersion "0.3.5"
#endif

#define MyAppName "OxyTune"
#define MyAppPublisher "OxyTune contributors"
#define MyAppURL "https://github.com/Anarchiejs/OxyTune"
#define MyAppExeName "OxyTune.exe"
#define MyAppId "{{B1711ACA-85D1-4834-A433-1D1F4894EC87}"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
AppCopyright=Copyright (C) 2026 {#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=no
DisableWelcomePage=no
LicenseFile=..\LICENSE
InfoBeforeFile=
OutputDir=..\dist
OutputBaseFilename=OxyTune-Setup-{#MyAppVersion}
SetupIconFile=..\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ArchiveExtraction=full
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#MyAppVersion}.0
VersionInfoProductVersion={#MyAppVersion}
VersionInfoProductTextVersion={#MyAppVersion}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Setup
VersionInfoOriginalFileName=OxyTune-Setup-{#MyAppVersion}.exe

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\installer-staging\OxyTune.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\installer-staging\cli\oxytune.exe"; DestDir: "{app}\cli"; Flags: ignoreversion
Source: "finish-setup.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
; Soloist is downloaded from Spotify's official server during installation and is not embedded in this installer.
Source: "https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip"; DestName: "soloist.zip"; DestDir: "{app}\soloist"; ExternalSize: 11000000; Flags: external download ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autoprograms}\{#MyAppName}\OxyTune Setup"; Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\finish-setup.ps1"" -AppDir ""{app}"""; WorkingDir: "{app}"; Comment: "Run the Spotify and Soloist setup again"
Name: "{autoprograms}\{#MyAppName}\Renew Spotify Soloist"; Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\finish-setup.ps1"" -AppDir ""{app}"" -RenewSoloist"; WorkingDir: "{app}"; Comment: "Download the current Spotify Soloist; each build expires after 90 days"
Name: "{autoprograms}\{#MyAppName}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\finish-setup.ps1"" -AppDir ""{app}"" -ExtractSoloistOnly"; WorkingDir: "{app}"; StatusMsg: "Extracting Spotify Soloist..."; Flags: runhidden waituntilterminated logoutput
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\finish-setup.ps1"" -AppDir ""{app}"""; WorkingDir: "{app}"; Description: "Run OxyTune setup now"; StatusMsg: "Starting OxyTune setup..."; Flags: postinstall nowait skipifsilent
