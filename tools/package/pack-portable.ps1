# インストール不要の Windows 版（ZIP）を作る（Windows の上で）。Linux からは pack-portable-windows.sh。
#   pnpm --filter desktop build
#   cargo build --release -p desktop-asr --features tauri/custom-protocol
#   tools\package\stage-asr.ps1 -Dist <sherpa-embed-asr の配布フォルダ> -Repo <ソース>
#   tools\package\pack-portable.ps1
param(
  [string]$Bin = "$PSScriptRoot\..\..\target\release",
  [string]$Asr = "$PSScriptRoot\..\..\apps\desktop\src-tauri\asr",
  [string]$Out = "$PSScriptRoot\..\..\target\portable"
)
$ErrorActionPreference = "Stop"
$root = Resolve-Path "$PSScriptRoot\..\.."
# ReadAllText は BOM を外す（Windows PowerShell 5.1 の ConvertFrom-Json は BOM 付きだと失敗する）。
$version = ([System.IO.File]::ReadAllText("$root\apps\desktop\src-tauri\tauri.conf.json") | ConvertFrom-Json).version
$name = "desktop-asr-$version-windows-x64-portable"

if (-not (Test-Path "$Bin\desktop-asr.exe")) {
  throw "$Bin\desktop-asr.exe がありません（先にアプリを作ってください）"
}
if (-not (Test-Path "$Asr\sherpa_embed_asr.dll")) { throw "$Asr\sherpa_embed_asr.dll がありません（stage-asr.ps1 で集めてください）" }

# Portable ZIP is a release artifact, so validate the feature-critical model manifest
# independently of the earlier staging step. This catches stale/incomplete staging dirs.
$requiredAsrFiles = @(
  'models\silero_vad.int8.onnx',
  'models\sherpa-onnx-zipformer-ja-reazonspeech-2024-08-01\encoder-epoch-99-avg-1.int8.onnx',
  'models\sherpa-onnx-zipformer-ja-reazonspeech-2024-08-01\decoder-epoch-99-avg-1.onnx',
  'models\sherpa-onnx-zipformer-ja-reazonspeech-2024-08-01\joiner-epoch-99-avg-1.int8.onnx',
  'models\sherpa-onnx-zipformer-ja-reazonspeech-2024-08-01\tokens.txt',
  'models\sherpa-onnx-pyannote-segmentation-3-0\model.onnx',
  'models\seibunka\kana_kanji.tsv',
  'models\seibunka\NOTICE',
  'licenses\mozc_dictionary_oss.NOTICE.txt'
)
$missingAsrFiles = @($requiredAsrFiles | Where-Object { -not (Test-Path (Join-Path $Asr $_)) })
if ($missingAsrFiles.Count -gt 0) {
  throw "ASR 同梱物が不足しています。stage-asr.ps1 を再実行してください: $($missingAsrFiles -join ', ')"
}
$hasSpeakerModel = (Test-Path "$Asr\models\campplus_split") -or
  (Test-Path "$Asr\models\3dspeaker_speech_campplus_sv_zh-cn_16k-common.onnx")
if (-not $hasSpeakerModel) { throw '話者埋め込みモデルがありません（campplus_split または 3dspeaker model）' }

$stage = Join-Path $Out $name
$zip = Join-Path $Out "$name.zip"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
if (Test-Path $zip) { Remove-Item -Force $zip }
New-Item -ItemType Directory -Force "$stage\data" | Out-Null
Copy-Item "$Bin\desktop-asr.exe" $stage
# MSVC で作ると WebView2Loader は実行ファイルに入る。別のファイルがあるときだけ写す（GNU で作ったとき）。
if (Test-Path "$Bin\WebView2Loader.dll") { Copy-Item "$Bin\WebView2Loader.dll" $stage }
Copy-Item -Recurse $Asr "$stage\asr"
# アプリと依存のライセンス（W3-3）。ASR 一式のものは asr\licenses。
New-Item -ItemType Directory -Force "$stage\licenses" | Out-Null
Copy-Item "$root\apps\desktop\src-tauri\licenses\*" "$stage\licenses"
Copy-Item "$root\LICENSE" "$stage\licenses\desktop-asr.LICENSE.txt"
# data フォルダがあると持ち運び版として動く（設定・バックアップ・ログ・WebView のデータをここに置く）。
Copy-Item "$root\tools\package\portable-README.txt" "$stage\はじめにお読みください.txt"
Set-Content -Encoding UTF8 "$stage\data\README.txt" "このフォルダにアプリのデータ（設定・バックアップ・ログ）が入ります。消すと初期状態に戻ります。"
Compress-Archive -Path $stage -DestinationPath $zip
Get-Item $zip | Select-Object Name, Length
