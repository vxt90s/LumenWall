#define AppName "LumenWall"
#define AppVersion "0.1.0"
#define AppPublisher "vxt90s"

[Setup]
AppId={{9E4A1C72-6D8B-4F3A-91E2-5C8D3A7B1E4F}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={localappdata}\Programs\LumenWall
DefaultGroupName=LumenWall
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyMemo=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=LumenWall-Setup
SetupIconFile=..\assets\brand\lumenwall_app.ico
UninstallDisplayIcon={app}\lumenwall-studio.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
CloseApplicationsFilter=*.exe
RestartApplications=no
Uninstallable=yes
VersionInfoDescription=LumenWall Setup
VersionInfoProductName=LumenWall
VersionInfoProductVersion={#AppVersion}

[Files]
Source: "..\dist\LumenWall-Release\lumenwall-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\lumenwall-studio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\tools\dxc\dxc.exe"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\tools\dxc\dxcompiler.dll"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\tools\dxc\LICENCE-MIT.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\tools\dxc\LICENSE-LLVM.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\tools\dxc\LICENSE-MS.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\tools\dxc\LICENSE.TXT"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\tools\dxc\ThirdPartyNotices.txt"; DestDir: "{app}\tools\dxc"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\shaders\examples\anime_multiverse.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\shaders\examples\nebula_drift.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion
Source: "..\dist\LumenWall-Release\shaders\examples\synthwave_grid.hlsl"; DestDir: "{app}\shaders\examples"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\LumenWall"; Filename: "{app}\lumenwall-studio.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\lumenwall-daemon.exe"; Parameters: "--enable-startup"; Flags: runhidden waituntilterminated
Filename: "{app}\lumenwall-studio.exe"; Description: "Launch LumenWall"; WorkingDir: "{app}"; Flags: postinstall nowait skipifsilent

[UninstallRun]
Filename: "{app}\lumenwall-daemon.exe"; Parameters: "--exit"; RunOnceId: "StopLumenWallDaemon"; Flags: runhidden waituntilterminated
Filename: "{app}\lumenwall-daemon.exe"; Parameters: "--disable-startup"; RunOnceId: "RemoveLumenWallStartup"; Flags: runhidden waituntilterminated

[Code]
procedure CurStepChanged(CurStep: TSetupStep);
var
  DaemonPath: string;
  ResultCode: Integer;
begin
  if CurStep = ssInstall then
  begin
    DaemonPath := ExpandConstant('{app}\lumenwall-daemon.exe');
    if FileExists(DaemonPath) then
      Exec(DaemonPath, '--exit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  end;
end;
