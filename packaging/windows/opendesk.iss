; OpenDesk installer for Windows (Inno Setup 6.3 or newer).
; Build it with scripts\build_installer.ps1, which stages the files and passes the two values below.

#ifndef AppVersion
  #error AppVersion is not set: build with scripts\build_installer.ps1
#endif
#ifndef StageDir
  #error StageDir is not set: build with scripts\build_installer.ps1
#endif

[Setup]
; Never change AppId: it is how an update finds the installed copy.
AppId={{4176B278-CBDE-4537-8ECD-24CEC6777893}
AppName=OpenDesk
AppVersion={#AppVersion}
AppPublisher=MAGOOSKEE
VersionInfoVersion={#AppVersion}
; Installs for the current user, so no administrator prompt.
PrivilegesRequired=lowest
DefaultDirName={autopf}\OpenDesk
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; The single-instance mutex in crates\app\src\main.rs: Setup asks to close a running OpenDesk first.
AppMutex=opendesk-8c1f2a
LicenseFile={#StageDir}\LICENSE
SetupIconFile=..\..\assets\opendesk.ico
UninstallDisplayIcon={app}\opendesk.exe
OutputDir=..\..\dist
OutputBaseFilename=OpenDesk-{#AppVersion}-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\OpenDesk"; Filename: "{app}\opendesk.exe"
Name: "{autodesktop}\OpenDesk"; Filename: "{app}\opendesk.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\opendesk.exe"; Description: "{cm:LaunchProgram,OpenDesk}"; Flags: nowait postinstall skipifsilent
; The app's own updater installs without questions and wants OpenDesk open again afterwards.
Filename: "{app}\opendesk.exe"; Flags: nowait; Check: Relaunch

[Code]
function Relaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;

// The app's "start with Windows" option writes this Run entry. Remove it on uninstall, but only when it points at
// the installed copy: a portable copy elsewhere keeps its own. Settings in %APPDATA%\OpenDesk are kept.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Command: String;
begin
  if CurUninstallStep <> usUninstall then
    exit;
  if not RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'OpenDesk', Command) then
    exit;
  if Pos(Lowercase(ExpandConstant('{app}\opendesk.exe')), Lowercase(Command)) = 0 then
    exit;
  RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'OpenDesk');
  RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run', 'OpenDesk');
end;
