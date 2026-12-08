# Windows 配布用に ASR 一式を apps\desktop\src-tauri\asr\ へ集める（Windows の上で）。
#   tools\package\stage-asr.ps1 -Dist <sherpa-embed-asr の配布フォルダ> [-Out <出力先>]
# 配布フォルダは sherpa-embed-asr の scripts\windows\pack_distro.ps1 が作る dist\sherpa-embed-asr
# （bin\ と models\ を持つ）。最後に bin\asr_bundle_check.exe で揃っていることを確かめる。
param(
  [Parameter(Mandatory = $true)][string]$Dist,
  [string]$Out = (Join-Path $PSScriptRoot '..\..\apps\desktop\src-tauri\asr')
)
$ErrorActionPreference = 'Stop'
$Dist = (Resolve-Path $Dist).Path
$lib = Join-Path $Dist 'bin\sherpa_embed_asr.dll'
if (-not (Test-Path $lib)) { throw "$lib がありません" }

if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Path $Out | Out-Null
$Out = (Resolve-Path $Out).Path
# ライブラリと依存する DLL（ONNX Runtime・VC++ ランタイムがあればそれも）を同じフォルダへ。
Copy-Item (Join-Path $Dist 'bin\*.dll') $Out
foreach ($dir in 'models', 'configs', 'licenses') {
  $src = Join-Path $Dist $dir
  if (Test-Path $src) { Copy-Item -Recurse $src (Join-Path $Out $dir) }
}
$license = Join-Path $Dist 'LICENSE'
if (Test-Path $license) { Copy-Item $license (Join-Path $Out 'licenses\sherpa-embed-asr.LICENSE.txt') }

$check = Join-Path $Dist 'bin\asr_bundle_check.exe'
if (Test-Path $check) {
  & $check $Out
  if ($LASTEXITCODE -ne 0) { throw 'asr_bundle_check: 足りないものがあります' }
}
$size = (Get-ChildItem -Recurse $Out | Measure-Object -Sum Length).Sum / 1MB
'{0} ({1:N0} MB)' -f $Out, $size
