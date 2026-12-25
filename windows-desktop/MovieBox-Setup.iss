; Inno Setup 6 script for MovieBox Desktop (Windows 10 & 11 x64)
; Compiled in GitHub Actions via ISCC.exe /DMyAppVersion=<version>

#ifndef MyAppVersion
  #define MyAppVersion "2.0.0"
#endif

#define MyAppName "MovieBox Desktop"
#define MyAppPublisher "MrGodFavourite"
#define MyAppURL "https://github.com/MrGodFavourite/Moviebox-Desktop"

[Setup]
AppId={{8E7C3A92-4B21-4F6D-9B77-2C5819D4E610}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={localappdata}\MovieBox-Desktop
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=moviebox-desktop-windows-x64-setup
SetupIconFile=assets\icon.ico
UninstallDisplayIcon={app}\assets\icon.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
LicenseFile=..\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &Desktop shortcut"; GroupDescription: "Additional shortcuts:"
Name: "addtopath"; Description: "Add MovieBox Desktop to your user &PATH (run 'moviebox-desktop' in any terminal)"; GroupDescription: "System integration:"
Name: "installwezterm"; Description: "Install &WezTerm via winget (recommended for crisp Kitty Graphics posters)"; GroupDescription: "Recommended dependencies:"
Name: "installmpv"; Description: "Install &mpv video player via winget (if not already installed)"; GroupDescription: "Recommended dependencies:"

[Files]
Source: "bin\moviebox-tui.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "moviebox-desktop.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "moviebox-desktop.cmd"; DestDir: "{app}"; Flags: ignoreversion
Source: "uninstall-windows.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "assets\icon.ico"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File ""{app}\moviebox-desktop.ps1"""; WorkingDir: "{app}"; IconFilename: "{app}\assets\icon.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File ""{app}\moviebox-desktop.ps1"""; WorkingDir: "{app}"; IconFilename: "{app}\assets\icon.ico"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "winget.exe"; Parameters: "install --id wez.wezterm -e --accept-source-agreements --accept-package-agreements"; StatusMsg: "Installing WezTerm for crisp terminal posters..."; Tasks: installwezterm; Check: ShouldInstallWezTerm; Flags: waituntilterminated
Filename: "winget.exe"; Parameters: "install --id shinchiro.mpv -e --accept-source-agreements --accept-package-agreements"; StatusMsg: "Installing mpv video player..."; Tasks: installmpv; Check: ShouldInstallMpv; Flags: waituntilterminated
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File ""{app}\moviebox-desktop.ps1"""; Description: "Launch {#MyAppName}"; Flags: nowait postinstall skipifsilent

[Code]
function NeedsAddPath(Param: string): boolean;
var
  OrigPath: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Param) + ';', ';' + Uppercase(OrigPath) + ';') = 0;
end;

function HasWinget(): boolean;
begin
  Result := FileExists(ExpandConstant('{localappdata}\Microsoft\WindowsApps\winget.exe'));
end;

function ShouldInstallWezTerm(): boolean;
begin
  if not HasWinget() then
  begin
    Result := False;
    exit;
  end;
  Result := (not FileExists('C:\Program Files\WezTerm\wezterm.exe'))
    and (not FileExists(ExpandConstant('{localappdata}\Programs\WezTerm\wezterm.exe')));
end;

function ShouldInstallMpv(): boolean;
begin
  if not HasWinget() then
  begin
    Result := False;
    exit;
  end;
  Result := (not FileExists('C:\Program Files\mpv\mpv.exe'))
    and (not FileExists(ExpandConstant('{localappdata}\Microsoft\WinGet\Links\mpv.exe')))
    and (not FileExists('C:\Program Files\VideoLAN\VLC\vlc.exe'));
end;
