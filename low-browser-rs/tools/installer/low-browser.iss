; Build only from a verified local release executable. No runtime downloads.
#ifndef AppVersion
  #error AppVersion must be supplied by package-windows-setup.ps1
#endif
#ifndef AppBinary
  #error AppBinary must be supplied by package-windows-setup.ps1
#endif
#ifndef AppSHA256
  #error AppSHA256 must be supplied by package-windows-setup.ps1
#endif
#define SetupKey "Software\LOW Browser\Setup"

[Setup]
AppId=LOW-Browser-x64-per-user
AppName=LOW Browser
AppVersion={#AppVersion}
AppPublisher=LOW Browser
AppPublisherURL=https://github.com/Ladan444/low-browser
AppSupportURL=https://github.com/Ladan444/low-browser/issues
AppUpdatesURL=https://github.com/Ladan444/low-browser/releases
DefaultDirName={localappdata}\Programs\LOW Browser
DefaultGroupName=LOW Browser
DisableDirPage=no
DisableProgramGroupPage=yes
UsePreviousAppDir=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
UninstallDisplayIcon={app}\low-browser.exe
UninstallDisplayName=LOW Browser
OutputBaseFilename=low-browser-setup-windows-x86_64
VersionInfoVersion={#AppVersion}.0
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
DisableWelcomePage=no
#ifdef AppIcon
SetupIconFile={#AppIcon}
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[CustomMessages]
english.StartShortcut=Create Start menu shortcut
english.DesktopShortcut=Create desktop shortcut
english.DataNotice=Existing browser profiles and portable folders stay untouched. Close LOW Browser before setup or removal. Import bookmarks or passwords explicitly in LOW settings; web sessions and vault identities are not copied.
english.PathError=Choose a new, empty, local folder outside existing LOW profiles or portable copies. Existing installations must be updated in their current folder. Never install through a redirected folder.
english.Busy=Close LOW Browser before setup and try again.
english.Changed=The installed executable changed since Setup (for example via the browser updater). Use the browser updater, or uninstall first and install the latest Setup. Browser profiles remain untouched.
english.Older=This setup is older than the registered installation. Use a newer setup.
russian.StartShortcut=Создать ярлык в меню «Пуск»
russian.DesktopShortcut=Создать ярлык на рабочем столе
russian.DataNotice=Профили браузера и переносные папки останутся нетронутыми. Закройте LOW Browser перед установкой и удалением. Закладки и пароли импортируются явно в настройках; сеансы сайтов и идентификаторы хранилища не копируются.
russian.PathError=Выберите новую пустую папку на локальном диске вне профиля LOW и переносной копии. Обновляйте существующую установку в её текущей папке. Папки-перенаправления не поддерживаются.
russian.Busy=Закройте LOW Browser перед установкой и повторите попытку.
russian.Changed=Установленный EXE изменился после Setup (например, обновлятором браузера). Используйте обновлятор или удалите приложение и установите последний Setup. Профили останутся нетронутыми.
russian.Older=Этот установщик старше зарегистрированной установки. Используйте более новый установщик.

[Tasks]
Name: "startmenu"; Description: "{cm:StartShortcut}"; Flags: unchecked
Name: "desktopicon"; Description: "{cm:DesktopShortcut}"; Flags: unchecked

[Files]
; Deliberately omit portable.txt, browser state, cookies, user blocklists and secrets.
Source: "{#AppBinary}"; DestDir: "{app}"; DestName: "low-browser.exe"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\LOW Browser\LOW Browser"; Filename: "{app}\low-browser.exe"; WorkingDir: "{app}"; Tasks: startmenu
Name: "{userdesktop}\LOW Browser"; Filename: "{app}\low-browser.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
; Only installer metadata; the uninstaller removes these values, not the profile or vault.
Root: HKCU; Subkey: "{#SetupKey}"; ValueType: string; ValueName: "InstallPath"; ValueData: "{app}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "{#SetupKey}"; ValueType: string; ValueName: "Version"; ValueData: "{#AppVersion}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "{#SetupKey}"; ValueType: string; ValueName: "PayloadSHA256"; ValueData: "{#AppSHA256}"; Flags: uninsdeletevalue uninsdeletekeyifempty

; No [Run], [UninstallDelete], services, privileges override, or shell registration.
[Code]
const
  ReparsePoint = $400;
  InvalidAttributes = $FFFFFFFF;
  FixedDrive = 3;

function NativeGetFileAttributes(FileName: String): Cardinal;
  external 'GetFileAttributesW@kernel32.dll stdcall';
function NativeGetDriveType(RootPathName: String): Cardinal;
  external 'GetDriveTypeW@kernel32.dll stdcall';

function NormalPath(Path: String): String;
begin
  Result := RemoveBackslashUnlessRoot(ExpandFileName(Path));
end;

function AtOrBelow(Path, Parent: String): Boolean;
begin
  Result := (CompareText(Path, Parent) = 0) or
    (CompareText(Copy(Path, 1, Length(AddBackslash(Parent))), AddBackslash(Parent)) = 0);
end;

function PlainLocalPath(Path: String): Boolean;
var
  Cursor, Parent: String;
  Attr: Cardinal;
begin
  Result := False;
  if Length(Path) <= 3 then Exit;
  if (Path[2] <> ':') or (Path[3] <> '\') then Exit;
  if NativeGetDriveType(Copy(Path, 1, 3)) <> FixedDrive then Exit;
  Cursor := Path;
  while Length(Cursor) > 3 do begin
    Attr := NativeGetFileAttributes(Cursor);
    if (Attr <> InvalidAttributes) and ((Attr and ReparsePoint) <> 0) then Exit;
    if FileExists(AddBackslash(Cursor) + 'portable.txt') or
       FileExists(AddBackslash(Cursor) + '.profile.lock') or
       FileExists(AddBackslash(Cursor) + 'state.json') then Exit;
    Parent := ExtractFileDir(Cursor);
    if (Parent = '') or (Parent = Cursor) then Exit;
    Cursor := Parent;
  end;
  Result := True;
end;

function EmptyDir(Path: String): Boolean;
var
  Rec: TFindRec;
begin
  Result := not DirExists(Path);
  if Result then Exit;
  if not FindFirst(AddBackslash(Path) + '*', Rec) then Exit;
  try
    Result := True;
    repeat
      if (Rec.Name <> '.') and (Rec.Name <> '..') then begin
        Result := False;
        Break;
      end;
    until not FindNext(Rec);
  finally
    FindClose(Rec);
  end;
end;

function VersionPart(var Version: String): Integer;
var P: Integer; S: String;
begin
  P := Pos('.', Version);
  if P = 0 then begin S := Version; Version := ''; end
  else begin S := Copy(Version, 1, P - 1); Delete(Version, 1, P); end;
  Result := StrToIntDef(S, -1);
end;

function OlderThanRegistered(Registered: String): Boolean;
var Candidate: String; I, A, B: Integer;
begin
  Candidate := '{#AppVersion}';
  Result := False;
  for I := 1 to 3 do begin
    A := VersionPart(Candidate); B := VersionPart(Registered);
    if (A < 0) or (B < 0) then begin Result := True; Exit; end;
    if A < B then begin Result := True; Exit; end;
    if A > B then Exit;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Target, Previous, PreviousVersion, DataRoot, CustomRoot, PreviousSHA: String;
  Owned: Boolean;
  BinaryStream: TFileStream;
  Attr: Cardinal;
begin
  NeedsRestart := False;
  Result := CustomMessage('PathError');
  Target := NormalPath(WizardDirValue);
  if not PlainLocalPath(Target) then Exit;
  DataRoot := NormalPath(ExpandConstant('{userappdata}\low-browser'));
  if AtOrBelow(Target, DataRoot) or AtOrBelow(DataRoot, Target) then Exit;
  CustomRoot := GetEnv('LOW_BROWSER_DATA');
  if CustomRoot <> '' then begin
    CustomRoot := NormalPath(CustomRoot);
    if AtOrBelow(Target, CustomRoot) or AtOrBelow(CustomRoot, Target) then Exit;
  end;
  if AtOrBelow(Target, NormalPath(ExpandConstant('{win}'))) or
     AtOrBelow(Target, NormalPath(ExpandConstant('{commonpf}'))) or
     AtOrBelow(Target, NormalPath(ExpandConstant('{commonpf32}'))) then Exit;
  if FileExists(AddBackslash(Target) + 'portable.txt') or
     DirExists(AddBackslash(Target) + 'data') then Exit;
  Owned := RegQueryStringValue(HKCU, '{#SetupKey}', 'InstallPath', Previous);
  if Owned then begin
    if CompareText(Target, NormalPath(Previous)) <> 0 then Exit;
    if not FileExists(AddBackslash(Target) + 'unins000.exe') then Exit;
    Attr := NativeGetFileAttributes(AddBackslash(Target) + 'unins000.exe');
    if (Attr = InvalidAttributes) or ((Attr and ReparsePoint) <> 0) then Exit;
    if not RegQueryStringValue(HKCU, '{#SetupKey}', 'Version', PreviousVersion) then Exit;
    if OlderThanRegistered(PreviousVersion) then begin Result := CustomMessage('Older'); Exit; end;
    if not RegQueryStringValue(HKCU, '{#SetupKey}', 'PayloadSHA256', PreviousSHA) then Exit;
  end else if not EmptyDir(Target) then Exit;
  // File in use checks must happen before any write. Do not terminate processes.
  if FileExists(AddBackslash(Target) + 'low-browser.exe') then begin
    Result := CustomMessage('Busy');
    Attr := NativeGetFileAttributes(AddBackslash(Target) + 'low-browser.exe');
    if (Attr = InvalidAttributes) or ((Attr and ReparsePoint) <> 0) then Exit;
    try
      BinaryStream := TFileStream.Create(AddBackslash(Target) + 'low-browser.exe', fmOpenReadWrite or fmShareExclusive);
      BinaryStream.Free;
    except
      Exit;
    end;
    // Never downgrade or overwrite an executable changed by a self-update.
    Result := CustomMessage('Changed');
    try
      if CompareText(GetSHA256OfFile(AddBackslash(Target) + 'low-browser.exe'), PreviousSHA) <> 0 then Exit;
    except
      Exit;
    end;
  end;
  Result := '';
end;

procedure InitializeWizard;
begin
  WizardForm.WelcomeLabel2.Caption := CustomMessage('DataNotice');
end;
