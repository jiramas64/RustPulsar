; Windows 用インストーラ。package.ps1 から呼ぶ。
; 管理者権限なしで、利用者ごとの場所に入れる。

#ifndef AppVersion
  #error package.ps1 から実行してください
#endif
#define Root "..\.."

[Setup]
AppId={{B7C6E0B1-5D0B-4C55-9D0E-6A1F3C2E8D47}
AppName=RustPulsar
AppVersion={#AppVersion}
AppPublisher=jiramas64
AppPublisherURL=https://github.com/jiramas64/RustPulsar
DefaultDirName={autopf}\RustPulsar
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
ChangesEnvironment=yes
LicenseFile={#Root}\LICENSE
SetupIconFile={#Root}\assets\rustpulsar.ico
UninstallDisplayIcon={app}\rpulsar-gui.exe
VersionInfoVersion={#AppVersion}
WizardStyle=modern
SolidCompression=yes
OutputDir={#Root}\dist
OutputBaseFilename=RustPulsar-{#AppVersion}-windows-x64-setup

[Languages]
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
ja.AddToPath=コマンド rpulsar をターミナルから使えるようにする (PATH に追加)
en.AddToPath=Make the rpulsar command available in terminals (add to PATH)

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "path"; Description: "{cm:AddToPath}"; Flags: unchecked

[Files]
Source: "{#Root}\target\release\rpulsar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\target\release\rpulsar-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\RustPulsar"; Filename: "{app}\rpulsar-gui.exe"
Name: "{autodesktop}\RustPulsar"; Filename: "{app}\rpulsar-gui.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rpulsar-gui.exe"; Description: "{cm:LaunchProgram,RustPulsar}"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvKey = 'Environment';

procedure AddToPath(Dir: string);
var
  Path: string;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then
    Path := '';
  if Pos(';' + Lowercase(Dir) + ';', ';' + Lowercase(Path) + ';') > 0 then
    exit;
  if (Path <> '') and (Path[Length(Path)] <> ';') then
    Path := Path + ';';
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Path + Dir);
end;

procedure RemoveFromPath(Dir: string);
var
  Path: string;
  At: Integer;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then
    exit;
  At := Pos(';' + Lowercase(Dir) + ';', ';' + Lowercase(Path) + ';');
  if At = 0 then
    exit;
  { 先頭に ; を足して探したので、At はそのまま Path の中での開始位置になる }
  Delete(Path, At, Length(Dir) + 1);
  if (At > Length(Path)) and (Path <> '') and (Path[Length(Path)] = ';') then
    Delete(Path, Length(Path), 1);
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Path);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('path') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
