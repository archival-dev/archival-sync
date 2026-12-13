; Archival Sync for Windows: one per-machine installer per architecture. build.ps1 passes
; /DArch, /DVersion, /DAppDir (the published app), /DExplorerDll and /DOutputDir.
;
; Per-machine because the Explorer overlay handlers register under HKLM. The installer registers
; the Explorer DLL (its DllRegisterServer holds the classes and handler names), starts the app at
; sign-in with --background, adds a Start menu shortcut, and restarts Explorer so it loads the
; handlers. On upgrade, Restart Manager closes the app and Explorer and reopens them.
;
; The app's updater runs a newer installer with /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /RELAUNCH.
; /RELAUNCH is this script's own switch: it starts the app again, as it starts at sign-in, for the
; person who was running it.

#ifndef Arch
  #define Arch "x64"
#endif
#ifndef Version
  #define Version "0.1.0"
#endif
#ifndef AppDir
  #error AppDir must name the published app
#endif
#ifndef ExplorerDll
  #error ExplorerDll must name archival_sync_explorer.dll
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

#define RepoRoot AddBackslash(SourcePath) + "..\..\.."
#if Arch == "arm64"
  #define Allowed "arm64"
#else
  #define Allowed "x64compatible"
#endif

[Setup]
AppId={{8C3D2E71-5B4F-4A8E-9F0D-6E2B7C1A9D44}
AppName=Archival Sync
AppVersion={#Version}
AppPublisher=Fuck Billionaires, LLC
AppPublisherURL=https://github.com/archival-dev/archival-sync
DefaultDirName={autopf}\Archival Sync
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=admin
ArchitecturesAllowed={#Allowed}
ArchitecturesInstallIn64BitMode={#Allowed}
MinVersion=10.0.17763
OutputDir={#OutputDir}
OutputBaseFilename=ArchivalSync-{#Arch}-setup
SetupIconFile={#RepoRoot}\assets\icons\icon.ico
UninstallDisplayIcon={app}\ArchivalSync.exe
UninstallDisplayName=Archival Sync
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
CloseApplications=force
RestartApplications=yes

[Files]
Source: "{#AppDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#ExplorerDll}"; DestDir: "{app}"; Flags: ignoreversion regserver restartreplace uninsrestartdelete
Source: "{#RepoRoot}\apps\explorer\badges\*.ico"; DestDir: "{app}\badges"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Archival Sync"; Filename: "{app}\ArchivalSync.exe"; AppUserModelID: "dev.archival.sync"

[Registry]
; Starts at sign-in without a window; listed in Settings > Apps > Startup.
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; \
  ValueName: "Archival Sync"; ValueData: """{app}\ArchivalSync.exe"" --background"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\ArchivalSync.exe"; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\ArchivalSync.exe"; Parameters: "--background"; Flags: nowait runasoriginaluser; Check: Relaunch

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im ArchivalSync.exe"; Flags: runhidden; RunOnceId: "StopApp"

[Code]
function Relaunch(): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/RELAUNCH') = 0 then
      Result := True;
end;

{ Explorer reads the overlay handlers when it starts, so it is restarted for the signed-in person. }
procedure RestartExplorer();
var
  Code: Integer;
begin
  ExecAsOriginalUser(ExpandConstant('{sys}\taskkill.exe'), '/f /im explorer.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(1500);
  ExecAsOriginalUser(ExpandConstant('{win}\explorer.exe'), '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    RestartExplorer();
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RestartExplorer();
end;
