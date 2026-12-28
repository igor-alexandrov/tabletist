; The Windows installer, built with Inno Setup 6.4 or later from a release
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

; ExecAndCaptureOutput, which [Code] uses, came with 6.4.
#if Ver < EncodeVer(6, 4, 0)
  #error Inno Setup 6.4 or later is needed
#endif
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
  has no window, so Windows cannot ask it to close. Setup and Uninstall do
  not stop it either: what programs proposed would be lost, and one more may
  arrive between a question and a stop. The person stops it. }

const
  ServiceRuns = 'Tabletist''s background service is running, or something holds its folder and does not answer. Nothing was changed. Run "tabletist service stop" in a terminal, which discards the changes that programs proposed and nobody has approved. Then try again.';

{ Whether the installed copy says that a service may run. It is started by
  its path, with no shell between. A version before the service refuses the
  question as a wrong argument (2), and a copy that does not start or
  crashes can be repaired: neither holds an update up. One that ran and
  could not tell does. An open window is closed by Setup as ever. }
function ServiceMayRun(): Boolean;
var
  Console: String;
  Code: Integer;
  Output: TExecOutput;
  Said: String;
  Started: Boolean;
begin
  Result := False;
  Console := ExpandConstant('{app}\tabletist.com');
  if not FileExists(Console) then
    Exit;
  try
    Started := ExecAndCaptureOutput(Console, 'service status --format json', '',
      SW_HIDE, ewWaitUntilTerminated, Code, Output);
  except
    { It ran, or may have, and was not heard. }
    Log(GetExceptionMessage);
    Result := True;
    Exit;
  end;
  if not Started or (Code = 2) or (Code < 0) or (Code > 255) then
    Exit;
  Said := StringJoin('', Output.StdOut);
  Result := Output.Error or (Code <> 0) or
    ((Pos('"state":"stopped"', Said) = 0) and (Pos('"state":"embedded"', Said) = 0));
end;

{ Asked again for as long as the person tries again. A silent run has nobody
  to ask, and refuses. }
function ServiceRefuses(): Boolean;
begin
  Result := ServiceMayRun();
  while Result do
  begin
    if SuppressibleMsgBox(ServiceRuns, mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
      Exit;
    Result := ServiceMayRun();
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if ServiceRefuses() then
    Result := ServiceRuns;
end;

function InitializeUninstall(): Boolean;
begin
  Result := not ServiceRefuses();
end;

{ Start at login goes with the copy that it starts. The installed copy itself
  looks: only a task that is wholly Tabletist's, of this user, and that names
  this very program is removed. Whatever it answers, and also where it cannot
  be started, the uninstall goes on: a task that is left finds no program. }
procedure RemoveStartAtLogin();
var
  Console: String;
  Code: Integer;
  Output: TExecOutput;
begin
  Console := ExpandConstant('{app}\tabletist.com');
  if not FileExists(Console) then
    Exit;
  try
    if ExecAndCaptureOutput(Console, 'service uninstall --of-this-copy --format json', '',
      SW_HIDE, ewWaitUntilTerminated, Code, Output) then
      Log(Format('Start at login: the program exited %d.', [Code]))
    else
      Log('Start at login: the program did not start.');
  except
    Log(GetExceptionMessage);
  end;
end;

{ usUninstall comes after the person confirmed, and before a file goes. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    RemoveStartAtLogin();
end;
