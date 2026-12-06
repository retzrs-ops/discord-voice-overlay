; Discordボイスオーバーレイ インストーラ（Inno Setup 6）
; 版（/DAppVersion=）とビルド成果物の場所（/DTargetDir=）は外から受け取る。
; 通常は tools\build-installer.ps1 から呼ばれる。

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef TargetDir
  #error "TargetDir を /DTargetDir=<ビルド成果物のフォルダ> で渡してください"
#endif

#define AppName "Discordボイスオーバーレイ"
#define PluginDirName "discord-voice-overlay"

[Setup]
; 新しく作った固定のID。アップデート時に同じ値を使うこと。
AppId={{A9DE88B2-11CC-4F1B-8191-C3FD54160DDB}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
UninstallDisplayName={#AppName} {#AppVersion}
DefaultDirName={autopf}\DiscordVoiceOverlay
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=DiscordVoiceOverlay-Setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
UninstallDisplayIcon={app}\rpc-log.exe

[Languages]
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Messages]
FinishedLabel=インストールが終わりました。最初に「Discord接続の設定」を開き、Discordとつないでください。
FinishedLabelNoIcons=インストールが終わりました。最初に「Discord接続の設定」を開き、Discordとつないでください。

[Files]
; OBS用のプラグイン本体（ファイル名を discord-voice-overlay.dll に変えて入れる）
Source: "{#TargetDir}\release\discord_voice_overlay.dll"; DestDir: "{commonappdata}\obs-studio\plugins\{#PluginDirName}\bin\64bit"; DestName: "discord-voice-overlay.dll"; Flags: ignoreversion
; 設定ツール
Source: "{#TargetDir}\release\rpc-log.exe"; DestDir: "{app}"; Flags: ignoreversion

[Dirs]
Name: "{commonappdata}\obs-studio\plugins\{#PluginDirName}\data"

[Icons]
Name: "{group}\Discord接続の設定"; Filename: "{app}\rpc-log.exe"; Comment: "Discordとつなぐ設定を行います"
Name: "{group}\Discord接続の情報を消す"; Filename: "{app}\rpc-log.exe"; Parameters: "--reset"; Comment: "保存しているDiscordの接続情報を消します"

[Run]
; 入れ終わった後に設定ツールを開く（利用者の画面で動かすため runasoriginaluser）
Filename: "{app}\rpc-log.exe"; Description: "Discord接続の設定を開く（最初にここを行ってください）"; Flags: postinstall skipifsilent runasoriginaluser nowait

[UninstallDelete]
; 利用者の設定（%APPDATA%\DiscordVoiceOverlay）は残す
Type: filesandordirs; Name: "{commonappdata}\obs-studio\plugins\{#PluginDirName}"
Type: filesandordirs; Name: "{app}"

[Code]
// OBS（obs64.exe）が起動中かどうか。起動中は DLL が上書きできず、アンインストールも壊れるため止める。
function ObsIsRunning(): Boolean;
var
  ResultCode: Integer;
begin
  Result := False;
  if Exec(ExpandConstant('{sys}\cmd.exe'),
    '/c tasklist /FI "IMAGENAME eq obs64.exe" /NH | find /I "obs64.exe" >nul',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
    Result := (ResultCode = 0);
end;

function InitializeSetup(): Boolean;
begin
  Result := True;
  if ObsIsRunning() then
  begin
    MsgBox('OBSが起動しています。OBSを閉じてからもう一度インストールしてください。',
      mbError, MB_OK);
    Result := False;
  end;
end;

function InitializeUninstall(): Boolean;
begin
  Result := True;
  if ObsIsRunning() then
  begin
    MsgBox('OBSが起動しています。OBSを閉じてからもう一度アンインストールしてください。',
      mbError, MB_OK);
    Result := False;
  end;
end;
