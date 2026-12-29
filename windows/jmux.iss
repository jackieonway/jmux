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
SetupLogging=yes
UninstallDisplayIcon={app}\jmux.exe
AppMutex={#Running}

[Files]
Source: "..\target\release\jmux.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "firewall.ps1"; DestDir: "{app}"; Flags: ignoreversion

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

var
  SavedExe: String;

function AppFile: String;
begin
  Result := ExpandConstant('{app}\jmux.exe');
end;

function Busy(const Path: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(Path) then
    try
      Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareDenyNone);
      Stream.Free;
    except
      Result := True;
    end;
end;

// 只清理由本安装器按内容摘要命名的旧程序，保留其他文件。
function CleanOldImages: Boolean;
var
  Item: TFindRec;
  Path, Prefix: String;
begin
  Result := True;
  Prefix := AppFile + '.previous-';
  if FindFirst(Prefix + '*.old', Item) then
    try
      repeat
        Path := ExpandConstant('{app}\') + Item.Name;
        if (Length(Path) = Length(Prefix) + 68) and FileExists(Path) then
          try
            if CompareText(Path, Prefix + GetSHA256OfFile(Path) + '.old') = 0 then
              if not DeleteFile(Path) then
                Result := False;
          except
            Log('Could not verify previous JMux executable');
            Result := False;
          end;
      until not FindNext(Item);
    finally
      FindClose(Item);
    end;
end;

// Codex 共享转发进程可能比托盘活得更久。保持原进程和新启动路径相互独立。
procedure SaveBusyImage;
var
  Backup: String;
begin
  if not Busy(AppFile) then
    Exit;
  Backup := AppFile + '.previous-' + GetSHA256OfFile(AppFile) + '.old';
  if FileExists(Backup) or not RenameFile(AppFile, Backup) then
  begin
    SuppressibleMsgBox('旧版程序仍被占用，无法安全升级。请退出 JMux 托盘和使用共享连接的 Codex 桌面窗口后重试。原程序已保留。',
      mbError, MB_OK, IDOK);
    Abort;
  end;
  SavedExe := Backup;
  Log('Preserved a running JMux executable for upgrade');
end;

procedure DeinitializeSetup;
begin
  if (SavedExe <> '') and not FileExists(AppFile) then
    if not RenameFile(SavedExe, AppFile) then
      SuppressibleMsgBox('无法恢复旧版程序，请在安装目录核对 ' + ExtractFileName(SavedExe) + '。', mbError, MB_OK, IDOK);
end;

function FirewallScope: String;
begin
  Result := 'JMux.Windows.x64.' + GetSHA256OfString(Lowercase(ExpandConstant('{app}')));
end;

procedure RemoveLegacyShortcut;
var
  LinkPath, ExpectedArgs: String;
  Shell, Shortcut: Variant;
begin
  LinkPath := ExpandConstant('{userprograms}\JMux 防火墙设置.lnk');
  if not FileExists(LinkPath) then
    Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Shortcut := Shell.CreateShortcut(LinkPath);
    ExpectedArgs := '-NoProfile -ExecutionPolicy Bypass -File "' +
      ExpandConstant('{app}\firewall.ps1') + '" -Mode Configure -Scope ' + FirewallScope;
    if CompareText(Shortcut.Arguments, ExpectedArgs) = 0 then
      if not DeleteFile(LinkPath) then
        Log('Failed to remove legacy JMux firewall shortcut');
  except
    Log(GetExceptionMessage);
  end;
end;

function RunFirewall(Mode: String; Silent: Boolean): Integer;
var
  Code: Integer;
  Params: String;
begin
  Params := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' +
    ExpandConstant('{app}\firewall.ps1') + '" -Mode ' + Mode + ' -Scope ' + FirewallScope;
  if Silent then
    Params := Params + ' -Silent';
  if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    Params, ExpandConstant('{sys}'), SW_HIDE, ewWaitUntilTerminated, Code) then
  begin
    Log(Format('JMux firewall launch error %d: %s', [Code, SysErrorMessage(Code)]));
    Result := -1;
    Exit;
  end;
  Result := Code;
  Log(Format('JMux firewall %s exit code %d', [Mode, Result]));
end;

function LegacyStartup: String;
begin
  Result := '"' + ExpandConstant('{app}\jmux.exe') + '" tray --autostart';
end;

#ifdef HeadlessTray
function TrayStartup: String;
begin
  Result := '"' + ExpandConstant('{sys}\conhost.exe') + '" --headless ' + LegacyStartup;
end;

#endif

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
#ifdef HeadlessTray
  Current: String;
#endif
begin
  if CurStep = ssInstall then
  begin
    CleanOldImages;
    SaveBusyImage;
  end;
  if CurStep <> ssPostInstall then
    Exit;
  if not FileExists(AppFile) then
    Exit;
  SavedExe := '';
  CleanOldImages;
  RemoveLegacyShortcut;
#ifdef HeadlessTray
  if RegQueryStringValue(HKCU, RunKey, 'JMux', Current) and
     (CompareText(Current, LegacyStartup) = 0) then
    if not RegWriteStringValue(HKCU, RunKey, 'JMux', TrayStartup) then
      RaiseException('无法迁移 JMux 登录启动项，请核对当前用户注册表权限。');
#endif
  if not RegWriteStringValue(HKCU, 'Software\JMux', 'FirewallScope', FirewallScope) then
  begin
    Log('Could not save JMux firewall scope');
    SuppressibleMsgBox('JMux 已安装。无法保存防火墙规则标识，请检查用户注册表权限后重新安装。',
      mbInformation, MB_OK, IDOK);
    Exit;
  end;
  if WizardSilent then
    Exit;
  if SuppressibleMsgBox('允许 JMux 接收本机代理的网络连接吗？' + #13#10 +
      'Windows 将请求管理员确认，仅允许本机回环 TCP 连接。跨电脑代理可稍后在「环境变量」中配置。',
      mbConfirmation, MB_YESNO, IDNO) = IDYES then
  begin
    Code := RunFirewall('Install', False);
    if (Code <> 0) and (Code <> 2) then
      SuppressibleMsgBox(Format('JMux 已安装。防火墙配置失败（%d），请在「环境变量」中重试。', [Code]),
        mbInformation, MB_OK, IDOK);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
  Current: String;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  while Busy(AppFile) or not CleanOldImages do
    if SuppressibleMsgBox('旧版转发程序仍在运行。请退出 JMux 和使用共享连接的 Codex 桌面窗口后重试，或取消卸载。',
      mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
      Abort;
  repeat
    Code := RunFirewall('Remove', UninstallSilent);
    if Code <> 0 then
    begin
      if UninstallSilent then
        Abort;
      if SuppressibleMsgBox(Format('未能清理 JMux 防火墙规则（%d）。请重试或取消卸载。', [Code]),
        mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
        Abort;
    end;
  until Code = 0;
  if RegQueryStringValue(HKCU, 'Software\JMux', 'FirewallScope', Current) and
     (CompareText(Current, FirewallScope) = 0) then
    RegDeleteValue(HKCU, 'Software\JMux', 'FirewallScope');
  if RegQueryStringValue(HKCU, RunKey, 'JMux', Current) then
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
    Result := '请先通过 JMux 托盘菜单退出，或在控制台按 Ctrl+C 查看终端清单。独立终端模式下请先启动原服务并选择 STOP。确认退出后重试。';
end;
