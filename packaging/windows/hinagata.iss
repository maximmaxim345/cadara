; The Windows installer, for the current user and without administrator rights.
; ci/release-package.sh compiles it with Version, Source (the unpacked zip package), Output and Name.
; It lists only the program's own files, so removing it leaves the projects in %USERPROFILE%\CADara.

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

[InstallDelete]
; What an earlier version brought and this one may not.
Type: filesandordirs; Name: "{app}\licenses"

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
  I, Code: Integer;
begin
  Result := '';
  while Runs(ExpandConstant('{app}\hinagata.exe')) do
    if SuppressibleMsgBox('Hinagata is still open.' + #13#10#13#10 + 'Go to its window, let a running export finish and close it there. Then click Retry.', mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
    begin
      Result := 'Hinagata is still open, so nothing was changed. Close it and start the installer again.';
      Exit;
    end;
  // The assistant helper ends with the window. One that hangs is ended, which loses nothing, since it
  // only passes messages on.
  Helper := ExpandConstant('{app}\hinagata-mcp.exe');
  for I := 1 to 20 do
    if Runs(Helper) then
    begin
      if I = 10 then
        Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM hinagata-mcp.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
      Sleep(500);
    end;
  if Runs(Helper) then
    Result := 'The assistant helper hinagata-mcp.exe is still running, so nothing was changed. Close your AI assistant and start the installer again.';
end;
