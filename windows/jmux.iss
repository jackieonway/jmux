#ifndef AppVersion
  #error Supply AppVersion from package.ps1
#endif
#define Running "Local\JMux.Windows.x64.Running"

[Setup]
SetupArchitecture=x64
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
SetupWindowTitle=安装 JMux
UninstallAppFullTitle=卸载 JMux
ConfirmUninstall=要卸载 JMux 吗？%n%n接下来可以选择是否保留本机数据。
WizardUninstalling=正在卸载 JMux
UninstallStatusLabel=正在移除应用和快捷方式，请稍候。
StatusUninstalling=正在清理安装文件…
UninstalledAll=JMux 已卸载。
UninstalledMost=JMux 已卸载。部分文件仍被占用，请退出相关程序后检查原安装目录。
WizardSelectDir=安装 JMux
SelectDirDesc=Windows x64    ·    {#AppVersion}    ·    仅当前用户
SelectDirLabel3=安装位置
SelectDirBrowseLabel=选择一个当前用户可写的本地文件夹。
ButtonInstall=开始安装
ButtonFinish=完成
WizardInstalling=正在安装 JMux
InstallingLabel=正在复制程序并创建开始菜单快捷方式。
FinishedHeadingLabel=JMux 已安装
SetupAppRunningError=JMux 正在运行。请从系统托盘退出 JMux，再点击“确定”继续。%n%n退出前请保存专用终端中的工作。

[Files]
Source: "..\target\release\jmux.exe"; DestDir: "{app}"; Flags: ignoreversion
#ifdef UninstallEntry
Source: "..\web\public\icon-192.png"; DestDir: "{app}"; DestName: "jmux-icon.png"; Flags: ignoreversion
Source: "..\target\release\uninstall.exe"; DestDir: "{app}"; Flags: ignoreversion
#endif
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
  GuidedArgs = ' /SILENT /NORESTART /JMUXUI=1';
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\JMux.Windows.x64_is1';

var
  SavedExe, BlockedImage: String;
  FirewallCheck, LaunchCheck, ShortcutCheck: TNewCheckBox;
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
    LaunchCheck := TNewCheckBox.Create(WizardForm);
    LaunchCheck.Parent := FinishedPage;
    LaunchCheck.Caption := '启动 JMux';
    LaunchCheck.Checked := True;
    ShortcutCheck := TNewCheckBox.Create(WizardForm);
    ShortcutCheck.Parent := FinishedPage;
    ShortcutCheck.Caption := '创建桌面快捷方式';
    ShortcutCheck.Checked := True;
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectDir then
  begin
    with WizardForm do
    begin
      NextButton.Caption := SetupMessage(msgButtonInstall);
      CancelButton.SetBounds(ClientWidth - ScaleX(72), CancelButton.Top, ScaleX(60), ScaleY(22));
      NextButton.SetBounds(CancelButton.Left - ScaleX(76), CancelButton.Top, ScaleX(70), ScaleY(22));
    end;
  end
  else if (CurPageID = wpFinished) and not WizardSilent then
  begin
    with WizardForm do
    begin
      NextButton.SetBounds(ClientWidth - ScaleX(72), NextButton.Top, ScaleX(60), ScaleY(22));
      FinishedLabel.Caption := FirewallResult;
      AdjustLabelHeight(FinishedLabel);
      LaunchCheck.SetBounds(FinishedLabel.Left, FinishedLabel.Top + FinishedLabel.Height +
        ScaleY(20), FinishedLabel.Width, ScaleY(26));
      ShortcutCheck.SetBounds(FinishedLabel.Left, LaunchCheck.Top + LaunchCheck.Height +
        ScaleY(4), FinishedLabel.Width, ScaleY(26));
    end;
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
  BlockedImage := '';
  Prefix := AppFile + '.previous-';
  if FindFirst(Prefix + '*.old', Item) then
    try
      repeat
        Path := ExpandConstant('{app}\') + Item.Name;
        if (Length(Path) = Length(Prefix) + 68) and FileExists(Path) then
          try
            if CompareText(Path, Prefix + GetSHA256OfFile(Path) + '.old') = 0 then
              if not DeleteFile(Path) then
              begin
                BlockedImage := Path;
                Result := False;
                Exit;
              end;
          except
            Log('Could not verify previous JMux executable');
            BlockedImage := Path;
            Result := False;
            Exit;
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

function DesktopLink: String;
begin
  Result := ExpandConstant('{userdesktop}\JMux.lnk');
end;

// 使用安装器创建的开始菜单入口，保留图标、工作目录和无控制台启动参数。
procedure FinishSetup;
var
  Link: String;
  Code: Integer;
begin
  Link := ExpandConstant('{userprograms}\JMux.lnk');
  if ShortcutCheck.Checked and not FileExists(DesktopLink) then
    if not CopyFile(Link, DesktopLink, True) then
      MsgBox('未能创建桌面快捷方式。仍可从开始菜单打开 JMux。', mbError, MB_OK);
  if not LaunchCheck.Checked then
    Exit;
#ifdef HeadlessTray
  if not ExecAsOriginalUser(ExpandConstant('{sys}\conhost.exe'), '--headless "' + AppFile + '" tray',
#elif defined(PreviousConsole)
  if not ExecAsOriginalUser(AppFile, 'start --interactive',
#else
  if not ExecAsOriginalUser(AppFile, 'tray',
#endif
    ExpandConstant('{app}'), SW_SHOWNORMAL, ewNoWait, Code) then
    MsgBox(Format('无法启动 JMux（%d）。请从开始菜单重试。', [Code]), mbError, MB_OK);
end;

procedure RemoveDesktopLink;
var
  Shell, Link, Menu: Variant;
  MenuPath: String;
begin
  MenuPath := ExpandConstant('{userprograms}\JMux.lnk');
  if not FileExists(DesktopLink) or not FileExists(MenuPath) then
    Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Link := Shell.CreateShortcut(DesktopLink);
    Menu := Shell.CreateShortcut(MenuPath);
    if (CompareText(Link.TargetPath, Menu.TargetPath) = 0) and
       (CompareText(Link.Arguments, Menu.Arguments) = 0) and
       (CompareText(Link.WorkingDirectory, ExpandConstant('{app}')) = 0) then
      if not DeleteFile(DesktopLink) then
        Log('Could not remove JMux desktop shortcut');
  except
    Log(GetExceptionMessage);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
#ifdef HeadlessTray
  Current: String;
#endif
begin
  if (CurStep = ssDone) and not WizardSilent then
    FinishSetup;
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
#ifdef UninstallEntry
  if not RegWriteStringValue(HKCU, UninstallKey, 'UninstallString',
      '"' + ExpandConstant('{uninstallexe}') + '"' + GuidedArgs) then
    RaiseException('无法登记卸载向导，请核对当前用户注册表权限。');
  if not RegWriteStringValue(HKCU, 'Software\JMux', 'UninstallEntryHash',
      GetSHA256OfFile(ExpandConstant('{app}\uninstall.exe'))) then
    RaiseException('无法登记卸载入口，请核对当前用户注册表权限。');
#endif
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

#ifdef UninstallEntry
#include "uninstall-ui.iss"

procedure AskRemoveData;
var
  DataDir, Reason: String;
  Output: TExecOutput;
  Code: Integer;
begin
  if Moving or (UninstallSilent and not Guided) then
    Exit;
  DataDir := ExpandConstant('{localappdata}\JMux\data');
  if not Guided then
    DeleteData := SuppressibleMsgBox('是否删除当前用户的所有 JMux 数据？' + #13#10 + DataDir + #13#10#13#10 +
      '选择“是”将永久删除配置、设备配对、数据库、备份、缓存、诊断记录和本实例的托管 FRP 凭据。此操作无法恢复。' + #13#10 +
      '选择“否”可在重装后继续使用。', mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES;
  if not DeleteData then
    Exit;
  while DirExists(DataDir) do
  begin
    if CheckForMutexes('{#Running}') then
      Reason := 'JMux 已重新启动，请先从系统托盘退出。'
    else if not ExecAndCaptureOutput(AppFile, '--purge-default-data --yes "' + DataDir + '"',
        ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code, Output) then
      Reason := Format('无法启动清理程序（%d）。%s', [Code, SysErrorMessage(Code)])
    else if Code <> 0 then
    begin
      Reason := Format('清理程序异常退出（%d）。', [Code]);
      if (Code = 1) and (GetArrayLength(Output.StdErr) > 0) then
        Reason := Output.StdErr[0];
    end else if not DirExists(DataDir) then
      Exit
    else
      Reason := '数据目录仍然存在，请检查是否有程序重新创建了它。';
    if MsgBox('未能清空 JMux 数据。' + #13#10 + Reason + #13#10 + DataDir + #13#10#13#10 +
      '处理后请重试。取消卸载不会恢复已经删除的文件。',
      mbError, MB_RETRYCANCEL) <> IDRETRY then
      Abort;
  end;
end;
#endif

// 仅交互卸载可请求正常退出。每次返回后都由卸载器重新检查互斥量和文件。
procedure ResolveOccupant(const Path: String; Quiet: Boolean);
var
  Hint: String;
#ifdef UninstallEntry
  Helper, Digest: String;
  Code: Integer;
#endif
begin
  if Quiet then
    Abort;
#ifdef UninstallEntry
  Helper := ExpandConstant('{app}\uninstall.exe');
  if FileExists(Helper) and RegQueryStringValue(HKCU, 'Software\JMux', 'UninstallEntryHash', Digest)
     and (CompareText(GetSHA256OfFile(Helper), Digest) = 0)
     and Exec(Helper, '--resolve-lock "' + Path + '"', ExpandConstant('{app}'),
       SW_SHOWNORMAL, ewWaitUntilTerminated, Code) then
  begin
    if Code = 0 then Exit;
    if Code = 2 then Abort;
  end;
#endif
  if CheckForMutexes('{#Running}') then
    Hint := 'JMux 仍在运行。请先保存专用终端中的工作，再从系统托盘或原控制台退出。'
  else
    Hint := '无法移除下列文件。请退出使用共享连接的 Codex 桌面端，并检查文件占用和写入权限。' + #13#10 + Path;
  if MsgBox(Hint, mbError, MB_RETRYCANCEL) <> IDRETRY then
    Abort;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code, Attempt: Integer;
  Current: String;
  Quiet: Boolean;
begin
  Quiet := UninstallSilent;
#ifdef UninstallEntry
  Quiet := Quiet and not Guided;
  if (CurUninstallStep = usDone) and Guided and not Moving then
    UninstallDialog(True);
#endif
  if CurUninstallStep = usAppMutexCheck then
    while CheckForMutexes('{#Running}') do
      ResolveOccupant(AppFile, Quiet);
  if CurUninstallStep <> usUninstall then
    Exit;
  // 安装刚结束时文件可能短暂被占用，先等句柄释放再提示用户。
  for Attempt := 1 to 8 do
  begin
    if not Busy(AppFile) then
      Break;
    Sleep(200);
  end;
  repeat
    if CheckForMutexes('{#Running}') or Busy(AppFile) then
      ResolveOccupant(AppFile, Quiet)
    else if not CleanOldImages then
      ResolveOccupant(BlockedImage, Quiet)
    else
      Break;
  until False;
  repeat
    Code := RunFirewall('Remove', Quiet);
    if Code <> 0 then
    begin
      if Quiet then
        Abort;
      if SuppressibleMsgBox(Format('未能清理 JMux 防火墙规则（%d）。请重试或取消卸载。', [Code]),
        mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
        Abort;
    end;
  until Code = 0;
#ifdef UninstallEntry
  AskRemoveData;
  RegDeleteValue(HKCU, 'Software\JMux', 'UninstallEntryHash');
#endif
  RemoveDesktopLink;
  if RegQueryStringValue(HKCU, 'Software\JMux', 'FirewallScope', Current) and
     (CompareText(Current, FirewallScope) = 0) then
    RegDeleteValue(HKCU, 'Software\JMux', 'FirewallScope');
  RegDeleteKeyIfEmpty(HKCU, 'Software\JMux');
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
  Previous, Uninstaller, Args: String;
  Code: Integer;
begin
  Result := '';
  if CheckForMutexes('{#Running}') then
  begin
    Result := '请先通过 JMux 托盘菜单退出，或在控制台按 Ctrl+C 查看终端清单。独立终端模式下请先启动原服务并选择 STOP。确认退出后重试。';
    Exit;
  end;
  Previous := RemoveBackslashUnlessRoot(WizardForm.PrevAppDir);
#ifdef UninstallEntry
  Uninstaller := AddBackslash(WizardDirValue) + 'uninstall.exe';
  if FileExists(Uninstaller) and
     ((CompareText(Previous, RemoveBackslashUnlessRoot(WizardDirValue)) <> 0) or
      not RegQueryStringValue(HKCU, 'Software\JMux', 'UninstallEntryHash', Result) or
      (CompareText(Result, GetSHA256OfFile(Uninstaller)) <> 0)) then
  begin
    Result := '该目录已有其他卸载程序。请选择单独的 JMux 安装目录。';
    Exit;
  end;
  Result := '';
#endif
  if (Previous = '') or (CompareText(Previous, RemoveBackslashUnlessRoot(WizardDirValue)) = 0)
      or not RegKeyExists(HKCU, UninstallKey) then
    Exit;
  Result := '更换安装位置前，请先卸载旧版 JMux。也可返回并选择原目录升级。';
  if WizardSilent or not RegQueryStringValue(HKCU, UninstallKey, 'UninstallString', Uninstaller) then
    Exit;
  Args := '/JMUXKEEPDATA=1';
  if Copy(Uninstaller, Length(Uninstaller) - Length(GuidedArgs) + 1, Length(GuidedArgs)) = GuidedArgs then
  begin
    Delete(Uninstaller, Length(Uninstaller) - Length(GuidedArgs) + 1, Length(GuidedArgs));
    Args := Args + GuidedArgs;
  end;
  Uninstaller := RemoveQuotes(Uninstaller);
  if (CompareText(ExtractFileDir(Uninstaller), Previous) <> 0) or
     not WildcardMatch(Lowercase(ExtractFileName(Uninstaller)), 'unins???.exe') then
    Exit;
  if ExecAsOriginalUser(Uninstaller, Args, Previous, SW_SHOW, ewWaitUntilTerminated, Code)
     and (Code = 0) and not RegKeyExists(HKCU, UninstallKey) then
    Result := '';
end;
