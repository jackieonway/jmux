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
#ifdef PreviousConsole
Name: "{userprograms}\JMux"; Filename: "{app}\jmux.exe"; Parameters: "start --interactive"; WorkingDir: "{app}"

#elif defined(HeadlessTray)
Name: "{userprograms}\JMux"; Filename: "{sys}\conhost.exe"; Parameters: "--headless ""{app}\jmux.exe"" tray"; WorkingDir: "{app}"; IconFilename: "{app}\jmux.exe"
#else
Name: "{userprograms}\JMux"; Filename: "{app}\jmux.exe"; Parameters: "tray"; WorkingDir: "{app}"
#endif

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function LegacyStartup: String;
begin
  Result := '"' + ExpandConstant('{app}\jmux.exe') + '" tray --autostart';
end;

#ifdef HeadlessTray
function TrayStartup: String;
begin
  Result := '"' + ExpandConstant('{sys}\conhost.exe') + '" --headless ' + LegacyStartup;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Current: String;
begin
  if (CurStep = ssPostInstall) and
     RegQueryStringValue(HKCU, RunKey, 'JMux', Current) and
     (CompareText(Current, LegacyStartup) = 0) then
    if not RegWriteStringValue(HKCU, RunKey, 'JMux', TrayStartup) then
      RaiseException('无法迁移 JMux 登录启动项，请核对当前用户注册表权限。');
end;
#endif

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Current: String;
begin
  if (CurUninstallStep = usUninstall) and
     RegQueryStringValue(HKCU, RunKey, 'JMux', Current) then
    if (CompareText(Current, LegacyStartup) = 0)
#ifdef HeadlessTray
       or (CompareText(Current, TrayStartup) = 0)
#endif
    then RegDeleteValue(HKCU, RunKey, 'JMux');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if CheckForMutexes('{#Running}') then
    Result := '请先通过 JMux 托盘菜单退出，或在控制台按 Ctrl+C 查看终端清单。确认退出后重试，或取消本次安装。';
end;
