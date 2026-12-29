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
DisableDirPage=no
DisableReadyPage=yes
DisableProgramGroupPage=yes
AllowUNCPath=no
SetupIconFile=jmux.ico
WizardStyle=modern windows11
WizardSizePercent=120,106
WizardSmallImageFile=..\web\public\icon-192.png
WizardImageFile=wizard.png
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

[Languages]
Name: "zhcn"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[LangOptions]
DialogFontName=Microsoft YaHei UI
DialogFontSize=10

[Messages]
SetupWindowTitle=JMux 安装向导
WizardSelectDir=安装 JMux
SelectDirDesc=Windows x64    ·    {#AppVersion}    ·    仅当前用户
SelectDirLabel3=安装位置
SelectDirBrowseLabel=选择一个当前用户可写的本地文件夹。
ButtonInstall=开始安装(&I)
WizardInstalling=正在安装 JMux
InstallingLabel=正在复制程序并创建开始菜单快捷方式。
FinishedHeadingLabel=JMux 已安装
SetupAppRunningError=JMux 正在运行。请从系统托盘退出 JMux，再点击“确定”继续。%n%n退出前请保存专用终端中的工作。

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
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\JMux.Windows.x64_is1';

var
  SavedExe: String;
  FirewallCheck: TNewCheckBox;
  FirewallResult: String;

procedure InitializeWizard;
var
  FirewallHint: TNewStaticText;
  Margin, TextLeft: Integer;
begin
  with WizardForm do
  begin
    Margin := InnerNotebook.Left;
    WizardSmallBitmapImage.Left := Margin;
    WizardSmallBitmapImage.Width := ScaleX(42);
    WizardSmallBitmapImage.Height := WizardSmallBitmapImage.Width;
    WizardSmallBitmapImage.Top := (MainPanel.Height - WizardSmallBitmapImage.Height) div 2;
    TextLeft := Margin + WizardSmallBitmapImage.Width + ScaleX(12);
    PageNameLabel.Left := TextLeft;
    PageNameLabel.Font.Size := 14;
    PageNameLabel.Font.Color := $341C10;
    PageNameLabel.Height := ScaleY(27);
    PageDescriptionLabel.Left := TextLeft;
    PageDescriptionLabel.Top := PageNameLabel.Top + PageNameLabel.Height;
    PageDescriptionLabel.Font.Color := $725D4B;

    SelectDirBitmapImage.Hide;
    SelectDirLabel.Left := 0;
    SelectDirLabel.Top := ScaleY(8);
    SelectDirLabel.Font.Style := [fsBold];
    SelectDirLabel.Font.Size := 11;
    SelectDirLabel.Height := ScaleY(22);
    DirEdit.Top := SelectDirLabel.Top + SelectDirLabel.Height + ScaleY(4);
    DirBrowseButton.Top := DirEdit.Top + (DirEdit.Height - DirBrowseButton.Height) div 2;
    SelectDirBrowseLabel.Top := DirEdit.Top + DirEdit.Height + ScaleY(6);
    SelectDirBrowseLabel.Font.Color := $725D4B;
    if PrevAppDir <> '' then
    begin
      SelectDirBrowseLabel.Caption := '原目录可直接升级。更换位置将打开旧版卸载向导，保留个人配置，需重新授权防火墙。';
    end;
    AdjustLabelHeight(SelectDirBrowseLabel);

    FirewallCheck := TNewCheckBox.Create(WizardForm);
    FirewallCheck.Parent := SelectDirPage;
    FirewallCheck.SetBounds(0, SelectDirBrowseLabel.Top + SelectDirBrowseLabel.Height +
      ScaleY(24), SelectDirPage.ClientWidth, ScaleY(22));
    FirewallCheck.Caption := '允许本机代理通过 Windows 防火墙连接 JMux';
    FirewallCheck.Font.Style := [fsBold];
    FirewallCheck.Checked := False;
    FirewallHint := TNewStaticText.Create(WizardForm);
    FirewallHint.Parent := SelectDirPage;
    FirewallHint.AutoSize := False;
    FirewallHint.WordWrap := True;
    FirewallHint.Font.Color := $725D4B;
    FirewallHint.SetBounds(ScaleX(16), FirewallCheck.Top + FirewallCheck.Height + ScaleY(4),
      SelectDirPage.ClientWidth - ScaleX(16), ScaleY(48));
    FirewallHint.Caption := '仅允许本机回环地址 127.0.0.1。勾选后，Windows 会请求管理员确认。' + #13#10 +
      '代理在其他电脑上？安装后请在「环境变量」中设置受信代理。';
    AdjustLabelHeight(FirewallHint);
    DiskSpaceLabel.Font.Color := $725D4B;
    FinishedHeadingLabel.Font.Color := $341C10;
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectDir then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall)
  else if (CurPageID = wpFinished) and not WizardSilent then
  begin
    WizardForm.FinishedLabel.Caption := '从 Windows 开始菜单打开 JMux。' + #13#10#13#10 +
      FirewallResult;
    WizardForm.AdjustLabelHeight(WizardForm.FinishedLabel);
  end;
end;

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
    Params := Params + ' -Silent'
  else if Mode = 'Install' then
    Params := Params + ' -Wizard';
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
    FirewallResult := '无法保存防火墙设置。请检查当前用户的注册表权限后重新安装。';
    Exit;
  end;
  FirewallResult := '已跳过防火墙授权。需要时可在「环境变量」中重试授权。';
  if WizardSilent or not FirewallCheck.Checked then
    Exit;
  WizardForm.StatusLabel.Caption := '正在等待 Windows 防火墙授权…';
  WizardForm.FilenameLabel.Caption := '';
  Code := RunFirewall('Install', False);
  case Code of
    0: FirewallResult := '防火墙已允许本机代理连接 JMux。';
    1223: FirewallResult := '已取消防火墙授权。需要时可在「环境变量」中重试授权。';
  else
    FirewallResult := Format('防火墙设置失败（%d）。请在「环境变量」中重试授权。', [Code]);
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

// 原路径的卸载记录、登录启动项和防火墙规则由原版卸载向导清理，必须由用户确认。
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Previous, Uninstaller: String;
  Code: Integer;
begin
  Result := '';
  if CheckForMutexes('{#Running}') then
  begin
    Result := '请先通过 JMux 托盘菜单退出，或在控制台按 Ctrl+C 查看终端清单。独立终端模式下请先启动原服务并选择 STOP。确认退出后重试。';
    Exit;
  end;
  Previous := RemoveBackslashUnlessRoot(WizardForm.PrevAppDir);
  if (Previous = '') or (CompareText(Previous, RemoveBackslashUnlessRoot(WizardDirValue)) = 0)
      or not RegKeyExists(HKCU, UninstallKey) then
    Exit;
  Result := '更换安装位置前，请先卸载旧版 JMux。也可返回并选择原目录升级。';
  if WizardSilent or not RegQueryStringValue(HKCU, UninstallKey, 'UninstallString', Uninstaller) then
    Exit;
  Uninstaller := RemoveQuotes(Uninstaller);
  if (CompareText(ExtractFileDir(Uninstaller), Previous) <> 0) or
     not WildcardMatch(Lowercase(ExtractFileName(Uninstaller)), 'unins???.exe') then
    Exit;
  if ExecAsOriginalUser(Uninstaller, '', Previous, SW_SHOW, ewWaitUntilTerminated, Code)
     and (Code = 0) and not RegKeyExists(HKCU, UninstallKey) then
    Result := '';
end;
