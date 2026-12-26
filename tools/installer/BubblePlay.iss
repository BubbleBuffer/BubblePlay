; BubblePlay one-file installer (Inno Setup 6). A thin shell around the tested setup scripts:
; the release ZIP rides inside as one payload, is unpacked to a temporary folder and
; host\scripts\setup-tray.ps1 does the real work. Default: an install for the current user, no administrator prompt.
; "Admin mode" (checkbox, /ADMINMODE) is the protected install in Program Files (one UAC prompt, ACLs, tasks,
; verification, rollback), /NOADMINMODE the per-user one; without either an installed layout is kept.
; This file only asks the questions, hands them over, and removes BubblePlay on uninstall through the
; uninstall script of the installed layout.
;
; Build: tools\build-installer.ps1 (passes AppVersion, PayloadZip, RelayCheck, OutputDir).
#ifndef AppVersion
  #error AppVersion is required (tools/build-installer.ps1 passes it from the VERSION file).
#endif
#ifndef PayloadZip
  #error PayloadZip is required.
#endif
#ifndef ManifestSha256
  #error ManifestSha256 is required (tools/build-installer.ps1 hashes release-manifest.json of the package).
#endif
#ifndef RelayCheck
  #error RelayCheck is required (host\scripts\setup-relay.ps1).
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
AppId={{A432E64B-A1E0-4EFE-B96D-5978EC0C80AC}
AppName=BubblePlay
AppVersion={#AppVersion}
AppVerName=BubblePlay {#AppVersion}
AppPublisher=BubbleBuffer
AppPublisherURL=https://github.com/BubbleBuffer/BubblePlay
; Nothing but the uninstaller lives here. Apps & Features and the Start menu entry are written by setup-tray.ps1,
; so Inno's own uninstall registry key is off. The folder is not under %LOCALAPPDATA%\BubblePlay (user data,
; removable on uninstall) nor Programs\BubblePlay (the legacy tree setup removes).
DefaultDirName={localappdata}\Programs\BubblePlay Setup
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableReadyMemo=yes
DisableFinishedPage=no
CreateUninstallRegKey=no
Uninstallable=yes
; The setup script asks for administrator rights itself, once, and only for the Admin mode layout, so the wizard
; stays unelevated: the per-user configuration, shortcuts and the tray belong to the signed-in user.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutputDir}
OutputBaseFilename=BubblePlay-Setup-{#AppVersion}
; The payload is already a ZIP.
Compression=none
SolidCompression=no
WizardStyle=modern
; The product's own icon (branding/out) for the installer and uninstaller. There is no wizard picture in a format Inno takes, so none is shown
; (the code below hides Inno's default box) rather than drawing a new one.
SetupIconFile=..\..\branding\out\bubbleplay.ico
SetupMutex=BubblePlaySetupMutex
CloseApplications=no
RestartApplications=no
UsePreviousAppDir=no
UninstallDisplayName=BubblePlay
VersionInfoVersion={#NumericVersion}
VersionInfoProductName=BubblePlay
VersionInfoDescription=BubblePlay installer

[Files]
Source: "{#PayloadZip}"; DestName: "payload.zip"; Flags: dontcopy nocompression
Source: "{#RelayCheck}"; DestName: "setup-relay.ps1"; Flags: dontcopy nocompression

[Code]
function SetEnvText(Name, Value: String): Boolean;
  external 'SetEnvironmentVariableW@kernel32.dll stdcall';
function UnsetEnv(Name: String; Value: Cardinal): Boolean;
  external 'SetEnvironmentVariableW@kernel32.dll stdcall';

var
  ModePage: TInputOptionWizardPage;
  RelayPage: TWizardPage;
  RelayEdit: TNewEdit;
  TokenEdit: TPasswordEdit;
  SkipBox: TNewCheckBox;
  RelayUrl: String;      { normalised address from the check, empty = none }
  ViewerOnly: Boolean;
  StageDir: String;      { the private folder the payload is unpacked into; removed when setup ends }
  StageParentMade: Boolean;

function PowerShellExe: String;
begin
  { A setup started from PowerShell 7 hands down its module path, which Windows PowerShell cannot load (Get-Acl fails):
    give the child the Windows PowerShell 5.1 default path. }
  SetEnvText('PSModulePath', ExpandConstant('{userdocs}\WindowsPowerShell\Modules;{pf64}\WindowsPowerShell\Modules;{sys}\WindowsPowerShell\v1.0\Modules'));
  Result := ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe');
end;

{ The payload is unpacked into a folder only this user, SYSTEM and Administrators can change. Setup refuses a package
  whose files other accounts can change; some tools give their sandbox accounts such rights on %TEMP%, and when the
  installer runs without administrator rights the unpacked files inherit them. The folder is created with that access list in one step, inheritance off, so no file ever lies
  there with inherited rights; no existing folder's permissions are touched. It sits under the user's own BubblePlay
  data folder, which setup's own staging area uses too. An existing name is never reused. }
function CreateStageDir(var Dir: String): Boolean;
var
  Parent: String;
  Code, Attempt: Integer;
begin
  Result := False;
  Parent := ExpandConstant('{localappdata}\BubblePlay');
  StageParentMade := not DirExists(Parent);
  if not ForceDirectories(Parent) then Exit;
  for Attempt := 1 to 5 do
  begin
    Dir := GenerateUniqueName(Parent, '.stage');
    SetEnvText('BUBBLEPLAY_STAGE_DIR', Dir);
    if Exec(PowerShellExe,
      '-NoProfile -ExecutionPolicy Bypass -Command "$p = $env:BUBBLEPLAY_STAGE_DIR; ' +
      'if ([IO.Directory]::Exists($p) -or [IO.File]::Exists($p)) { exit 3 }; ' +
      '$s = New-Object Security.AccessControl.DirectorySecurity; $s.SetAccessRuleProtection($true, $false); ' +
      'foreach ($id in @(''S-1-5-18'', ''S-1-5-32-544'', [Security.Principal.WindowsIdentity]::GetCurrent().User.Value)) { ' +
      '$s.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule((New-Object Security.Principal.SecurityIdentifier $id), ' +
      '''FullControl'', ''ContainerInherit,ObjectInherit'', ''None'', ''Allow''))) }; ' +
      '[void][IO.Directory]::CreateDirectory($p, $s)"', '', SW_HIDE, ewWaitUntilTerminated, Code) then
    begin
      if Code = 0 then begin Result := DirExists(Dir); UnsetEnv('BUBBLEPLAY_STAGE_DIR', 0); Exit; end;
      if Code <> 3 then Break;
    end
    else Break;
  end;
  UnsetEnv('BUBBLEPLAY_STAGE_DIR', 0);
end;

procedure RemoveStageDir;
begin
  { DelTree does not follow a junction or symbolic link inside the folder. }
  if StageDir <> '' then DelTree(StageDir, True, True, True);
  StageDir := '';
  if StageParentMade then RemoveDir(ExpandConstant('{localappdata}\BubblePlay'));  { only if empty }
end;

procedure DeinitializeSetup;
begin
  RemoveStageDir;
end;

function HostConfigured: Boolean;
begin
  Result := FileExists(ExpandConstant('{localappdata}\BubblePlay\host.json'));
end;

{ The protected layout is installed (Program Files), as opposed to the per-user one. }
function MachineInstalled: Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\BubblePlay\bubbleplay_tray.exe'));
end;

function SwitchPresent(Name: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/' + Name) = 0 then Result := True;
end;

{ Only characters an address can hold reach a command line. }
function SafeAddress(const S: String): Boolean;
var
  I: Integer;
  C: Char;
begin
  Result := (Length(S) > 0) and (Length(S) < 300);
  for I := 1 to Length(S) do
  begin
    C := S[I];
    if not (((C >= 'a') and (C <= 'z')) or ((C >= 'A') and (C <= 'Z')) or ((C >= '0') and (C <= '9')) or
      (Pos(C, ':/.-_[]') > 0)) then Result := False;
  end;
end;

{ Runs the shared relay-address rules (setup-relay.ps1). Returns '' and sets Url, or the reason. }
function CheckRelay(const Address: String; var Url: String): String;
var
  Code: Integer;
  ResultFile, Text: String;
  Raw: AnsiString;
begin
  Url := '';
  if not SafeAddress(Address) then
  begin
    Result := 'The relay address may only contain letters, digits and : / . - _ [ ].';
    Exit;
  end;
  ExtractTemporaryFile('setup-relay.ps1');
  ResultFile := ExpandConstant('{tmp}\relay-check.txt');
  DeleteFile(ResultFile);
  if not Exec(PowerShellExe, '-NoProfile -ExecutionPolicy Bypass -File "' + ExpandConstant('{tmp}\setup-relay.ps1') +
    '" "' + Address + '" "' + ResultFile + '"', '', SW_HIDE, ewWaitUntilTerminated, Code) or
    not LoadStringFromFile(ResultFile, Raw) then
  begin
    Result := 'The relay address could not be checked.';
    Exit;
  end;
  Text := Trim(String(Raw));
  if Copy(Text, 1, 3) = 'OK ' then
    Url := Copy(Text, 4, Length(Text))
  else
    Result := Copy(Text, 5, Length(Text));
  if (Url = '') and (Result = '') then Result := 'The relay address was not accepted.';
end;

procedure InitializeWizard;
var
  Info: TNewStaticText;
  L1, L2: TNewStaticText;
begin
  RelayPage := CreateCustomPage(wpWelcome, 'Connect to your relay',
    'BubblePlay needs the relay address and registration token of the PC you want to reach from other devices.');
  Info := TNewStaticText.Create(RelayPage);
  Info.Parent := RelayPage.Surface;
  Info.Caption := 'Relay address (for example relay.example):';
  Info.Top := 0;
  RelayEdit := TNewEdit.Create(RelayPage);
  RelayEdit.Parent := RelayPage.Surface;
  RelayEdit.Top := Info.Top + Info.Height + ScaleY(4);
  RelayEdit.Width := RelayPage.SurfaceWidth;
  L1 := TNewStaticText.Create(RelayPage);
  L1.Parent := RelayPage.Surface;
  L1.Caption := 'Registration token:';
  L1.Top := RelayEdit.Top + RelayEdit.Height + ScaleY(12);
  TokenEdit := TPasswordEdit.Create(RelayPage);
  TokenEdit.Parent := RelayPage.Surface;
  TokenEdit.Top := L1.Top + L1.Height + ScaleY(4);
  TokenEdit.Width := RelayPage.SurfaceWidth;
  L2 := TNewStaticText.Create(RelayPage);
  L2.Parent := RelayPage.Surface;
  L2.Caption := 'The token is stored encrypted for your Windows account only.';
  L2.Top := TokenEdit.Top + TokenEdit.Height + ScaleY(4);
  SkipBox := TNewCheckBox.Create(RelayPage);
  SkipBox.Parent := RelayPage.Surface;
  SkipBox.Caption := 'Skip: install the viewer only (no PC to reach from other devices)';
  SkipBox.Top := L2.Top + L2.Height + ScaleY(20);
  SkipBox.Width := RelayPage.SurfaceWidth;
  { Created last: a page made after wpWelcome goes in right behind it, so the Admin mode choice is the first page. }
  ModePage := CreateInputOptionPage(wpWelcome, 'Options', '', '', False, False);
  ModePage.Add('Admin mode: control admin windows and prompts');
  ModePage.Values[0] := MachineInstalled;
  WizardForm.WizardSmallBitmapImage.Visible := False;
  WizardForm.WizardBitmapImage.Visible := False;
  WizardForm.WizardBitmapImage2.Visible := False;
end;

{ The relay questions are for a first install on a PC without a relay configuration, and never for a silent run. }
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := False;
  if PageID = RelayPage.ID then Result := HostConfigured or WizardSilent;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Reason: String;
begin
  Result := True;
  if (CurPageID = RelayPage.ID) and not SkipBox.Checked then
  begin
    Reason := CheckRelay(Trim(RelayEdit.Text), RelayUrl);
    if Reason <> '' then
    begin
      MsgBox(Reason, mbError, MB_OK);
      Result := False;
    end
    else if Length(TokenEdit.Text) < 32 then
    begin
      MsgBox('The registration token must contain at least 32 characters.', mbError, MB_OK);
      Result := False;
    end;
  end;
end;

function ReadStatus(const Path: String): String;
var
  Raw: AnsiString;
begin
  Result := '';
  if LoadStringFromFile(Path, Raw) then Result := Trim(String(Raw));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
  Payload, Status, Args, TokenText, Reason, PageTitle, PageText: String;
begin
  Result := '';
  Status := ExpandConstant('{tmp}\setup-status.txt');
  DeleteFile(Status);
  if not CreateStageDir(StageDir) then
  begin
    Result := 'The installer could not create its private working folder. Nothing was changed.';
    Exit;
  end;
  Payload := StageDir;
  ExtractTemporaryFile('payload.zip');
  if not Exec(ExpandConstant('{sys}\tar.exe'), '-xf "' + ExpandConstant('{tmp}\payload.zip') + '" -C "' + Payload + '"',
    '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) or not FileExists(Payload + '\setup-tray.ps1') then
  begin
    Result := 'The installer package could not be unpacked. Download the installer again.';
    Exit;
  end;

  TokenText := '';
  ViewerOnly := False;
  Args := '-NoProfile -ExecutionPolicy Bypass -File "' + Payload + '\setup-tray.ps1" -SourceDir "' + Payload + '"' +
    ' -ExpectedManifestSha256 {#ManifestSha256} -StatusFile "' + Status + '" -UninstallCommand "' + ExpandConstant('{app}\unins000.exe') + '"';
  { The layout: an installed one is kept unless the person chose otherwise; a first install is per-user. }
  if SwitchPresent('ADMINMODE') then Args := Args + ' -AdminMode'
  else if SwitchPresent('NOADMINMODE') then Args := Args + ' -PerUser'
  else if WizardSilent then
  begin
    if not MachineInstalled then Args := Args + ' -PerUser';
  end
  else if ModePage.Values[0] then
  begin
    if not MachineInstalled then Args := Args + ' -AdminMode';
  end
  else Args := Args + ' -PerUser';
  if not HostConfigured then
  begin
    if WizardSilent then
    begin
      { Unattended first install: /RELAY=<address> with the token in BUBBLEPLAY_SETUP_TOKEN; otherwise viewer only. }
      if ExpandConstant('{param:RELAY|}') <> '' then
      begin
        Reason := CheckRelay(ExpandConstant('{param:RELAY|}'), RelayUrl);
        if Reason <> '' then begin Result := Reason; Exit; end;
      end
      else ViewerOnly := True;
    end
    else if SkipBox.Checked then ViewerOnly := True
    else TokenText := TokenEdit.Text;
    if ViewerOnly then Args := Args + ' -ViewerOnly'
    else Args := Args + ' -WorkerUrl "' + RelayUrl + '"';
  end;
  if SwitchPresent('NOLAUNCH') then Args := Args + ' -NoLaunch';

  { The token travels in this process's environment to the setup script, which reads and removes it:
    never on a command line, in a file or a log. }
  if TokenText <> '' then SetEnvText('BUBBLEPLAY_SETUP_TOKEN', TokenText);
  { Setup asks for administrator rights now and then waits until no session runs. The elevated part has no way to say
    that it waits, so the line is there from the prompt on. }
  PageTitle := WizardForm.PageNameLabel.Caption;
  PageText := WizardForm.PageDescriptionLabel.Caption;
  if not WizardSilent and CheckForMutexes('Local\BubblePlay.App.ViewerSession,Local\BubblePlay.Tray.HostSession') then
  begin
    WizardForm.PageNameLabel.Caption := 'Disconnect to finish the update.';
    WizardForm.PageDescriptionLabel.Caption := '';
  end;
  try
    if not Exec(PowerShellExe, Args, '', SW_HIDE, ewWaitUntilTerminated, Code) then Code := -1;
  finally
    if TokenText <> '' then UnsetEnv('BUBBLEPLAY_SETUP_TOKEN', 0);
    WizardForm.PageNameLabel.Caption := PageTitle;
    WizardForm.PageDescriptionLabel.Caption := PageText;
  end;
  TokenText := '';
  if Code <> 0 then
  begin
    Result := ReadStatus(Status);
    if Result = '' then Result := 'Setup did not finish (exit code ' + IntToStr(Code) + ').';
    { After a rollback the reason already says so, and an incomplete install was not left as it was. }
    if (Pos('The previous version is back', Result) = 0) and (Pos('marked incomplete', Result) = 0) then
      Result := Result + #13#10#13#10 + 'Your previous BubblePlay, if any, was left as it was.';
  end;
end;

{ Uninstall: the protected script removes the machine part (one UAC prompt) and the user entries; the
  question about settings and keys is asked here, and defaults to keeping them. }
function InitializeUninstall: Boolean;
var
  Code: Integer;
  Script, Args: String;
  Answer: Integer;
  RemoveData: Boolean;
begin
  Result := True;
  Script := ExpandConstant('{commonpf64}\BubblePlay\uninstall-tray.ps1');
  if not FileExists(Script) then Script := ExpandConstant('{localappdata}\Programs\BubblePlay\uninstall-tray.ps1');
  if UninstallSilent then
    RemoveData := SwitchPresent('REMOVEDATA')
  else
  begin
    Answer := MsgBox('Also delete your BubblePlay settings, relay credentials, device keys and pairings?' + #13#10#13#10 +
      'Yes removes everything. No keeps them for a later reinstall.', mbConfirmation, MB_YESNOCANCEL);
    if Answer = IDCANCEL then begin Result := False; Exit; end;
    RemoveData := Answer = IDYES;
  end;
  if not FileExists(Script) then Exit;
  Args := '-NoProfile -ExecutionPolicy Bypass -File "' + Script + '"';
  if RemoveData then Args := Args + ' -RemoveData';
  if not Exec(PowerShellExe, Args, '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
  begin
    SuppressibleMsgBox('BubblePlay could not be removed (exit code ' + IntToStr(Code) + '). Nothing was changed that needs repair; ' +
      'try again from Apps & Features.', mbError, MB_OK, IDOK);
    Result := False;
  end;
end;
