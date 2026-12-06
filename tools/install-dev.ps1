# 開発中のプラグインをビルドして、OBSのプラグイン置き場（ProgramData）へ入れる。
# OBSを起動したままだと上書きできないので、先にOBSを閉じる。
param(
    [string]$TargetDir = $env:CARGO_TARGET_DIR
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $TargetDir) { $TargetDir = Join-Path $root "target" }

if (Get-Process obs64 -ErrorAction SilentlyContinue) {
    Write-Host "OBSが起動しています。閉じてからもう一度実行してください。"
    exit 1
}

Push-Location $root
try {
    $env:CARGO_TARGET_DIR = $TargetDir
    # cargo は進み具合を標準エラーに出すので、ここだけエラー扱いをやめる
    $ErrorActionPreference = "Continue"
    cargo build -p obs-plugin --release 2>&1 | ForEach-Object { "$_" }
    $ErrorActionPreference = "Stop"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

$dest = Join-Path $env:ProgramData "obs-studio\plugins\discord-voice-overlay"
New-Item -ItemType Directory -Force (Join-Path $dest "bin\64bit") | Out-Null
New-Item -ItemType Directory -Force (Join-Path $dest "data") | Out-Null
Copy-Item (Join-Path $TargetDir "release\discord_voice_overlay.dll") (Join-Path $dest "bin\64bit\discord-voice-overlay.dll") -Force
Write-Host "入れました: $dest"
