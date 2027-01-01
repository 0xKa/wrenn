; The installer for Windows, built by scripts/release-windows with Inno Setup 6. See docs/windows.md.
; It installs for the current user only, so it needs no administrator.
#ifndef Version
  #error Run scripts/release-windows instead
#endif

[Setup]
AppId=dev.wrenn.Wrenn
AppName=Wrenn
AppVersion={#Version}
AppVerName=Wrenn {#Version}
AppPublisher=Wrenn
AppPublisherURL=https://github.com/0xKa/wrenn
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Wrenn
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; The first Windows with Unix sockets, which a second launch and the terminal commands use.
MinVersion=10.0.17134
WizardStyle=modern
SetupIconFile=..\..\assets\icons\wrenn.ico
UninstallDisplayIcon={app}\wrenn.exe
Compression=lzma2/max
SolidCompression=yes
OutputDir={#Out}
OutputBaseFilename={#Name}
; An update closes the open window first.
CloseApplications=yes
RestartApplications=no

[Files]
Source: "{#Package}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Tasks]
Name: desktop; Description: "Put Wrenn on the desktop"; Flags: unchecked

[Icons]
; The ID is APP_ID in crates/wrenn/src/main.rs. Windows finds Wrenn's name and icon through it.
Name: "{autoprograms}\Wrenn"; Filename: "{app}\wrenn.exe"; AppUserModelID: "dev.wrenn.Wrenn"
Name: "{autodesktop}\Wrenn"; Filename: "{app}\wrenn.exe"; AppUserModelID: "dev.wrenn.Wrenn"; Tasks: desktop

[Run]
Filename: "{app}\wrenn.exe"; Description: "Open Wrenn"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\wrenn-log.txt"

[Code]
// Windows can't delete a running program, so close Wrenn and wait until its file can go.
procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Code, I: Integer;
  App: String;
begin
  if Step <> usUninstall then
    Exit;
  App := ExpandConstant('{app}\wrenn.exe');
  Exec(ExpandConstant('{app}\wrenn.com'), 'quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  for I := 1 to 50 do
  begin
    if not FileExists(App) or DeleteFile(App) then
      Exit;
    Sleep(100);
  end;
end;
