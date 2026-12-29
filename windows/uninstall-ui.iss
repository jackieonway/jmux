// Inno 的 /SILENT 跳过通用的确认和完成消息。仅交互入口额外传入 JMUXUI。
var
  Guided, Moving, DeleteData: Boolean;
  RemoveButton: TNewButton;
  DataCheck: TNewCheckBox;
  DataNote: TNewStaticText;
  Brand: TPngImage;

function UninstallText(Form: TSetupForm; X, Y, H: Integer; S: String): TNewStaticText;
begin
  Result := TNewStaticText.Create(Form);
  with Result do
  begin
    Parent := Form;
    AutoSize := False;
    StyleElements := [seBorder];
    ShowAccelChar := False;
    WordWrap := True;
    Color := clWhite;
    Font.Color := $715B48;
    SetBounds(ScaleX(X), ScaleY(Y), Form.ClientWidth - ScaleX(X + 22), ScaleY(H));
    Caption := S;
  end;
end;

procedure UpdateDataChoice(Sender: TObject);
begin
  if DataCheck.Checked then
  begin
    RemoveButton.Caption := '卸载并删除';
    DataNote.Font.Color := $2546A0;
    DataNote.Caption := '将永久删除配置、配对记录、数据库、备份、缓存和托管 FRP 凭据。此操作无法恢复。';
  end else
  begin
    RemoveButton.Caption := '卸载';
    DataNote.Font.Color := $715B48;
    DataNote.Caption := '保留配置和配对记录，重装后可继续使用。';
  end;
end;

function UninstallDialog(Done: Boolean): Boolean;
var
  Form: TSetupForm;
  Mark: TBitmapImage;
  Heading: TNewStaticText;
  BackButton: TNewButton;
  Title, Detail: String;
  Height, Footer: Integer;
begin
  Height := 136;
  if Done then
  begin
    Title := 'JMux 已卸载';
    if DeleteData then
      Detail := '已清除本机的 JMux 数据。'
    else
      Detail := '已保留配置和配对记录，重装后可继续使用。';
    if FileExists(AppFile) or FileExists(ExpandConstant('{app}\uninstall.exe')) then
    begin
      Title := '仍有文件未移除';
      Detail := '请退出相关程序后，检查原安装目录中的剩余文件。';
    end;
  end else if Moving then
  begin
    Title := '更换 JMux 安装位置？';
    Detail := '将保留配置和配对记录，卸载旧版后再安装到新位置。请在安装后重新授权防火墙。';
  end else
  begin
    Height := 196;
    Title := '卸载 JMux？';
    Detail := '将移除应用、快捷方式和相关的防火墙规则。';
  end;
  Form := CreateCustomForm(400, Height, True, True);
  try
    Form.Caption := 'JMux';
    Form.StyleElements := [seBorder];
    Form.Color := clWhite;
    Mark := TBitmapImage.Create(Form);
    Mark.Parent := Form;
    Mark.Stretch := True;
    Mark.BackColor := clWhite;
    Mark.PngImage := Brand;
    Mark.SetBounds(ScaleX(20), ScaleY(20), ScaleX(37), ScaleX(37));
    Heading := UninstallText(Form, 70, 16, 24, Title);
    Heading.Font.Size := 13;
    Heading.Font.Style := [fsBold];
    Heading.Font.Color := $341C10;
    UninstallText(Form, 70, 43, 44, Detail);

    Footer := Form.ClientHeight - ScaleY(42);
    with TPanel.Create(Form) do
    begin
      Parent := Form;
      BevelOuter := bvNone;
      StyleElements := [];
      ParentBackground := False;
      Color := $F9F7F5;
      SetBounds(0, Footer, Form.ClientWidth, ScaleY(42));
    end;
    RemoveButton := TNewButton.Create(Form);
    RemoveButton.Parent := Form;
    RemoveButton.SetBounds(Form.ClientWidth - ScaleX(86), Footer + ScaleY(10), ScaleX(70), ScaleY(22));
    RemoveButton.ModalResult := mrOk;
    if Done then
    begin
      RemoveButton.SetBounds(Form.ClientWidth - ScaleX(76), RemoveButton.Top, ScaleX(60), RemoveButton.Height);
      RemoveButton.Caption := '完成';
      RemoveButton.Default := True;
      Form.ActiveControl := RemoveButton;
    end else
    begin
      BackButton := TNewButton.Create(Form);
      BackButton.Parent := Form;
      BackButton.SetBounds(RemoveButton.Left - ScaleX(66), RemoveButton.Top, ScaleX(60), RemoveButton.Height);
      BackButton.Caption := '取消';
      BackButton.Cancel := True;
      BackButton.Default := True;
      BackButton.ModalResult := mrCancel;
      Form.ActiveControl := BackButton;
      if Moving then
        RemoveButton.Caption := '继续安装'
      else
      begin
        DataCheck := TNewCheckBox.Create(Form);
        DataCheck.Parent := Form;
        DataCheck.StyleElements := [seBorder];
        DataCheck.Color := clWhite;
        DataCheck.Caption := '同时删除我的所有 JMux 数据';
        DataCheck.Font.Color := $341C10;
        DataCheck.Font.Style := [fsBold];
        DataCheck.SetBounds(ScaleX(20), ScaleY(79), Form.ClientWidth - ScaleX(48), ScaleY(23));
        DataNote := UninstallText(Form, 39, 103, 43, '');
        DataCheck.OnClick := @UpdateDataChoice;
        UpdateDataChoice(nil);
      end;
    end;
    Result := Form.ShowModal = mrOk;
    if Result and not Done and not Moving then
      DeleteData := DataCheck.Checked;
  finally
    Form.Free;
  end;
end;

function InitializeUninstall: Boolean;
begin
  Guided := UninstallSilent and (ExpandConstant('{param:JMUXUI|0}') = '1');
  Moving := ExpandConstant('{param:JMUXKEEPDATA|0}') = '1';
  Result := True;
  if Guided then
  begin
    Brand := TPngImage.Create;
    if FileExists(ExpandConstant('{app}\jmux-icon.png')) then
      Brand.LoadFromFile(ExpandConstant('{app}\jmux-icon.png'));
    Result := UninstallDialog(False);
  end;
end;

procedure InitializeUninstallProgressForm;
begin
  if Guided then
    with UninstallProgressForm do
    begin
      WizardSmallBitmapImage.PngImage := Brand;
      WizardSmallBitmapImage.Stretch := True;
      WizardSmallBitmapImage.Width := ScaleX(40);
      WizardSmallBitmapImage.Height := WizardSmallBitmapImage.Width;
      WizardSmallBitmapImage.Top := (MainPanel.Height - WizardSmallBitmapImage.Height) div 2;
      PageNameLabel.Font.Color := $341C10;
      PageDescriptionLabel.Font.Color := $715B48;
    end;
end;

procedure DeinitializeUninstall;
begin
  if Guided then
    Brand.Free;
end;
