# インストール不要の Windows 版（ZIP）を作る（Windows の上で）。Linux からは pack-portable-windows.sh。
#   pnpm --filter desktop build
#   cargo build --release -p desktop-asr --features tauri/custom-protocol
#   tools\package\stage-asr.ps1 -Dist <sherpa-embed-asr の配布フォルダ>
#   tools\package\pack-portable.ps1
param(
  [string]$Bin = "$PSScriptRoot\..\..\target\release",
  [string]$Asr = "$PSScriptRoot\..\..\apps\desktop\src-tauri\asr",
  [string]$Out = "$PSScriptRoot\..\..\target\portable"
)
$ErrorActionPreference = "Stop"
$root = Resolve-Path "$PSScriptRoot\..\.."
$version = (Get-Content "$root\apps\desktop\src-tauri\tauri.conf.json" -Raw | ConvertFrom-Json).version
$name = "desktop-asr-$version-windows-x64-portable"

foreach ($f in "desktop-asr.exe", "WebView2Loader.dll") {
  if (-not (Test-Path "$Bin\$f")) { throw "$Bin\$f がありません（先にアプリを作ってください）" }
}
if (-not (Test-Path "$Asr\sherpa_embed_asr.dll")) { throw "$Asr\sherpa_embed_asr.dll がありません（stage-asr.ps1 で集めてください）" }

$stage = Join-Path $Out $name
$zip = Join-Path $Out "$name.zip"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
if (Test-Path $zip) { Remove-Item -Force $zip }
New-Item -ItemType Directory -Force "$stage\data" | Out-Null
Copy-Item "$Bin\desktop-asr.exe" $stage
# MSVC で作ると WebView2Loader は実行ファイルに入る。別のファイルがあるときだけ写す（GNU で作ったとき）。
if (Test-Path "$Bin\WebView2Loader.dll") { Copy-Item "$Bin\WebView2Loader.dll" $stage }
Copy-Item -Recurse $Asr "$stage\asr"
# data フォルダがあると持ち運び版として動く（設定・バックアップ・ログ・WebView のデータをここに置く）。
Copy-Item "$root\tools\package\portable-README.txt" "$stage\はじめにお読みください.txt"
Set-Content -Encoding UTF8 "$stage\data\README.txt" "このフォルダにアプリのデータ（設定・バックアップ・ログ）が入ります。消すと初期状態に戻ります。"
Compress-Archive -Path $stage -DestinationPath $zip
Get-Item $zip | Select-Object Name, Length
