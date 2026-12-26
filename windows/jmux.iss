#ifndef AppVersion
  #error Supply AppVersion from package.ps1
#endif
#define Running "Local\JMux.Windows.x64.Running"

[Setup]
AppId=JMux.Windows.x64
AppName=JMux
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\JMux
PrivilegesRequired=lowest
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.19045
OutputDir=..\target\windows-x64
OutputBaseFilename=JMux-{#AppVersion}-x64
Compression=lzma2
SolidCompression=yes
CloseApplications=no
RestartApplications=no
UninstallDisplayIcon={app}\jmux.exe
AppMutex={#Running}

[Files]
Source: "..\target\release\jmux.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\JMux"; Filename: "{app}\jmux.exe"; Parameters: "start --interactive"; WorkingDir: "{app}"

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if CheckForMutexes('{#Running}') then
    Result := '请先在 JMux 控制台按 Ctrl+C 查看终端清单。确认退出后重试，或取消本次安装。';
end;
