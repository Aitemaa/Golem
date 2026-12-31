; Golem Macro Windows Installer (Inno Setup 6)
; Build from repo root:
;   ISCC.exe /DAppVersion=0.3.0 /DSourceDir=<abs>\target\release /DOutputDir=<abs>\target\release packaging\windows\golem.iss
;
; Installs per user by default (no admin prompt) into %LOCALAPPDATA%\Programs\Golem Macro.
; User data in %APPDATA%\golem is never touched by the installer or uninstaller.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\target\release"
#endif

[Setup]
; Never change AppId after first release.
AppId={{6130171C-1A57-4879-BA39-C66C0304C5F5}
AppName=Golem Macro
AppVersion={#AppVersion}
AppVerName=Golem Macro {#AppVersion}
AppPublisher=Ignatius Karel
AppPublisherURL=https://github.com/Aitemaa/Golem
AppSupportURL=https://github.com/Aitemaa/Golem/issues
AppCopyright=Copyright (c) Ignatius Karel
VersionInfoVersion={#AppVersion}
VersionInfoDescription=Golem Macro Setup
DefaultDirName={autopf}\Golem Macro
DefaultGroupName=Golem Macro
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\golem.exe
UninstallDisplayName=Golem Macro
WizardStyle=modern
Compression=lzma2/ultra
SolidCompression=yes
OutputDir={#OutputDir}
OutputBaseFilename=golem-{#AppVersion}-windows-x64-setup
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked
Name: "startup"; Description: "Start Golem Macro when I sign in"; GroupDescription: "Startup:"; Flags: unchecked

[Files]
Source: "{#SourceDir}\golem.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Golem Macro"; Filename: "{app}\golem.exe"; Comment: "Instant native keyboard & mouse macro runner"
Name: "{autodesktop}\Golem Macro"; Filename: "{app}\golem.exe"; Comment: "Instant native keyboard & mouse macro runner"; Tasks: desktopicon
Name: "{autostartup}\Golem Macro"; Filename: "{app}\golem.exe"; Comment: "Instant native keyboard & mouse macro runner"; Tasks: startup

[Registry]
; Enable "golem" in Win+R Run dialog.
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\golem.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\golem.exe"; Flags: uninsdeletekey

[Run]
Filename: "{app}\golem.exe"; Description: "Launch Golem Macro"; Flags: nowait postinstall skipifsilent

[Code]
// `golem quit` returns once the running instance has exited.
procedure QuitRunningGolem();
var
  ExePath: String;
  ResultCode: Integer;
begin
  ExePath := ExpandConstant('{app}\golem.exe');
  if FileExists(ExePath) then
    Exec(ExePath, 'quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  QuitRunningGolem();
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    QuitRunningGolem();
end;
