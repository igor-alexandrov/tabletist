; The Windows installer, built with Inno Setup 6.3 or later from a release
; binary (the release workflow does this on every tag):
;
;   iscc /DVersion=0.1.0 /DArch=x86_64 /DBinary=...\tabletist.exe ^
;        /DConsole=...\tabletist-console.exe /DOutputDir=dist ^
;        packaging\windows\tabletist.iss
;
; Console is the console program (`cargo build --features console`),
; installed as tabletist.com beside tabletist.exe: a console runs it first
; when `tabletist` is typed, waits for it and takes its exit code.
;
; Arch is x86_64 or aarch64, as in the Rust target triple. No administrator
; rights needed: the program goes to the user's own Programs folder with a
; Start menu entry, and a running copy is closed before an update.

#ifndef Version
  #error Version must be defined on the ISCC command line
#endif
#ifndef Arch
  #error Arch must be defined on the ISCC command line (x86_64 or aarch64)
#endif
#ifndef Binary
  #error Binary must be defined on the ISCC command line
#endif
#ifndef Console
  #error Console must be defined on the ISCC command line
#endif
#ifndef OutputDir
  #error OutputDir must be defined on the ISCC command line
#endif
#if Arch == "aarch64"
  #define InnoArch "arm64"
#else
  #define InnoArch "x64compatible"
#endif

#define AppName "Tabletist"
#define AppExeName "tabletist.exe"

[Setup]
; Never change: this is how Windows tells an update from a new program.
AppId={{BCEAD0A6-B951-499D-BEA2-9D34B12A288F}
AppName={#AppName}
AppVersion={#Version}
AppVerName={#AppName} {#Version}
AppPublisher=Igor Alexandrov
AppPublisherURL=https://github.com/igor-alexandrov/tabletist
AppSupportURL=https://github.com/igor-alexandrov/tabletist/issues
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed={#InnoArch}
ArchitecturesInstallIn64BitMode={#InnoArch}
MinVersion=10.0
LicenseFile=..\..\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename=tabletist-v{#Version}-{#Arch}-pc-windows-msvc-setup
SetupIconFile=tabletist.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
; Inno's own list and the console program (tabletist.com): a console that
; waits on a command holds its file.
CloseApplicationsFilter=*.exe,*.dll,*.chm,*.com
RestartApplications=no
UninstallDisplayIcon={app}\{#AppExeName}
; The file version has to be numbers: a pre-release's -rc1 comes off.
#define Dash Pos("-", Version)
#if Dash > 0
  #define NumericVersion Copy(Version, 1, Dash - 1)
#else
  #define NumericVersion Version
#endif
VersionInfoVersion={#NumericVersion}.0

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Files]
Source: "{#Binary}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Console}"; DestDir: "{app}"; DestName: "tabletist.com"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
; Tells the updater this copy came from the installer, wherever it was put.
Source: "tabletist-installer.txt"; DestDir: "{app}"; Flags: ignoreversion

[UninstallDelete]
; The updater keeps the last update's staging folder beside the app until
; the next update (fastframe-update); it goes with the app.
Type: filesandordirs; Name: "{app}\.tabletist-update-*"

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent

[Code]
{ The background service (`tabletist service`) runs this program's file and
  has no window, so Windows cannot ask it to close. The copy that is
  installed is asked instead, before any file is touched. }

const
  ServiceRuns = 'Tabletist''s background service is running. It has to stop first, and changes that programs proposed and nobody has approved are discarded.';
  ServiceStays = 'Tabletist''s background service is still running. Run "tabletist service stop" in a terminal, then try again.';

function AskService(const What: String; var Said: AnsiString): Integer;
var
  Console, Answer: String;
  Code: Integer;
begin
  Result := -1;
  Said := '';
  Console := ExpandConstant('{app}\tabletist.com');
  Answer := ExpandConstant('{tmp}\tabletist-service.json');
  if not FileExists(Console) then
    Exit;
  if Exec(ExpandConstant('{cmd}'), '/D /C ""' + Console + '" service ' + What +
    ' --format json > "' + Answer + '" 2>nul"', '', SW_HIDE, ewWaitUntilTerminated, Code) then
  begin
    Result := Code;
    LoadStringFromFile(Answer, Said);
  end;
end;

{ Why Setup or Uninstall may not go on; empty where it may. A version before
  the service refuses the question, and nothing runs then. With nobody to
  ask (a silent run) it is stopped only where no proposal waits. }
function StopService(): String;
var
  Said: AnsiString;
  Unasked: Integer;
begin
  Result := '';
  if AskService('status', Said) <> 0 then
    Exit;
  if Pos('"state":"background"', String(Said)) = 0 then
    Exit;
  Unasked := IDCANCEL;
  if Pos('"proposals_pending":0,', String(Said)) > 0 then
    Unasked := IDOK;
  if SuppressibleMsgBox(ServiceRuns, mbConfirmation, MB_OKCANCEL, Unasked) <> IDOK then
    Result := ServiceStays
  else if AskService('stop', Said) <> 0 then
    Result := ServiceStays;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := StopService();
end;

function InitializeUninstall(): Boolean;
var
  Why: String;
begin
  Why := StopService();
  Result := Why = '';
  if not Result then
    SuppressibleMsgBox(Why, mbError, MB_OK, IDOK);
end;
