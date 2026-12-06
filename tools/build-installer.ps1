# インストーラ（dist\DiscordVoiceOverlay-Setup-版.exe）を作る。
# 版はルートの Cargo.toml の [workspace.package] version から読む。
param(
    [string]$TargetDir = $env:CARGO_TARGET_DIR
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $TargetDir) { $TargetDir = "C:\t\dvo" }

# 版を Cargo.toml から読む
$toml = Get-Content (Join-Path $root "Cargo.toml") -Raw -Encoding UTF8
if ($toml -notmatch '(?ms)^\[workspace\.package\]\s*(.*?)(?=^\[|\z)') {
    throw "Cargo.toml に [workspace.package] がありません"
}
$section = $Matches[1]
if ($section -notmatch '(?m)^\s*version\s*=\s*"([^"]+)"') {
    throw "[workspace.package] に version がありません"
}
$version = $Matches[1]
Write-Host "版: $version"

# ISCC（Inno Setup 6）の場所
$iscc = Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"
if (-not (Test-Path $iscc)) {
    $iscc = "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"
}
if (-not (Test-Path $iscc)) {
    throw "ISCC.exe が見つかりません。Inno Setup 6 を入れてください"
}

Push-Location $root
try {
    $env:CARGO_TARGET_DIR = $TargetDir
    # cargo は進み具合を標準エラーに出すので、ここだけエラー扱いをやめる
    $ErrorActionPreference = "Continue"
    cargo build --release -p obs-plugin 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) { throw "obs-plugin のビルドに失敗しました" }
    cargo build --release -p discord-voice --bin rpc-log 2>&1 | ForEach-Object { "$_" }
    if ($LASTEXITCODE -ne 0) { throw "rpc-log のビルドに失敗しました" }
    $ErrorActionPreference = "Stop"
} finally {
    Pop-Location
}

$dll = Join-Path $TargetDir "release\discord_voice_overlay.dll"
$exe = Join-Path $TargetDir "release\rpc-log.exe"
if (-not (Test-Path $dll)) { throw "見つかりません: $dll" }
if (-not (Test-Path $exe)) { throw "見つかりません: $exe" }

# インストーラを作る（出力は dist\）
$iss = Join-Path $root "installer\discord-voice-overlay.iss"
& $iscc "/DAppVersion=$version" "/DTargetDir=$TargetDir" $iss
if ($LASTEXITCODE -ne 0) { throw "ISCC が失敗しました（終了コード $LASTEXITCODE）" }

$out = Join-Path $root "dist\DiscordVoiceOverlay-Setup-$version.exe"
Write-Host "できました: $out"
