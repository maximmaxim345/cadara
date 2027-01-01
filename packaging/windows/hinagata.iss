; The Windows installer, for the current user and without administrator rights.
; ci/release-package.sh compiles it with Version, Source (the unpacked zip package), Output and Name.
; It lists only the program's own files, so removing it leaves the projects in %USERPROFILE%\Hinagata.

[Setup]
AppId=app.hinagata.Hinagata
AppName=Hinagata
AppVersion={#Version}
AppVerName=Hinagata {#Version}
AppPublisher=Hinagata
AppPublisherURL=https://hinagata.app/
AppSupportURL=https://github.com/maximmaxim345/hinagata/issues
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Hinagata
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\icon\hinagata.ico
UninstallDisplayIcon={app}\hinagata.exe
UninstallDisplayName=Hinagata
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
; [Code] below waits for an open Hinagata before anything is touched. The question of Setup itself has an
; Ignore, which leaves a mix of old and new files.
CloseApplications=no
OutputDir={#Output}
OutputBaseFilename={#Name}

; A file that an earlier version brought and this one no longer does goes into [InstallDelete] by its own name.
; A whole folder there would take files of the user with it.
[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Hinagata"; Filename: "{app}\hinagata.exe"; AppUserModelID: "app.hinagata.Hinagata"

[Run]
Filename: "{app}\hinagata.exe"; Description: "Open Hinagata"; Flags: nowait postinstall skipifsilent

[Code]
// Windows lets nobody write into a program that runs.
function Runs(const Path: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(Path) then
    try
      Stream := TFileStream.Create(Path, fmOpenReadWrite);
      Stream.Free;
    except
      Result := True;
    end;
end;

// Runs before the first file changes. An answer stops the installer there.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Helper: String;
  I: Integer;
begin
  Result := '';
  while Runs(ExpandConstant('{app}\hinagata.exe')) do
    if SuppressibleMsgBox('Hinagata is still open.' + #13#10#13#10 + 'Go to its window, let a running export finish and close it there. Then click Retry.', mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
    begin
      Result := 'Hinagata is still open, so nothing was changed. Close it and start the installer again.';
      Exit;
    end;
  // The assistant helper ends with the window, and one that hangs or serves another copy of Hinagata with the
  // assistant that started it. Nothing here ends it, the assistant may be in the middle of something.
  Helper := ExpandConstant('{app}\hinagata-mcp.exe');
  repeat
    for I := 1 to 10 do
      if Runs(Helper) then
        Sleep(500);
    if not Runs(Helper) then
      Exit;
  until SuppressibleMsgBox('Your AI assistant still uses Hinagata.' + #13#10#13#10 + 'Close the assistant, then click Retry.', mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY;
  Result := 'Your AI assistant still uses Hinagata, so nothing was changed. Close the assistant and start the installer again.';
end;
