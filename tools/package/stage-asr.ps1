# Windows 配布用に ASR 一式を apps\desktop\src-tauri\asr\ へ集める（Windows の上で）。
#   tools\package\stage-asr.ps1 -Dist <sherpa-embed-asr の配布フォルダ> [-Repo <ソース>] [-Out <出力先>]
# 配布フォルダは sherpa-embed-asr の scripts\windows\pack_distro.ps1 が作る dist\sherpa-embed-asr
# （bin\ と models\ を持つ）。既定の配布物は CC BY-SA の句読点・正文化を入れないので、
# -Repo にソースを渡すと configs の bin/tsv と models\seibunka と NOTICE を足す。
# 最後に bin\asr_bundle_check.exe で揃っていることを確かめる。
param(
  [Parameter(Mandatory = $true)][string]$Dist,
  [string]$Repo = "",
  # 英語モデル（任意の機能だが製品には同梱する）が無ければ止める。release.yml が付ける
  [switch]$RequireEnglish,
  [string]$Out = (Join-Path $PSScriptRoot '..\..\apps\desktop\src-tauri\asr')
)
$ErrorActionPreference = 'Stop'

function Copy-TextAssets([string]$FromDir, [string]$ToDir) {
  if (-not (Test-Path $FromDir)) { return }
  New-Item -ItemType Directory -Force -Path $ToDir | Out-Null
  Get-ChildItem -Path $FromDir -File | Where-Object {
    $_.Extension -in '.bin', '.tsv'
  } | ForEach-Object {
    Copy-Item $_.FullName (Join-Path $ToDir $_.Name) -Force
  }
}

$Dist = (Resolve-Path $Dist).Path
$lib = Join-Path $Dist 'bin\sherpa_embed_asr.dll'
if (-not (Test-Path $lib)) { throw "$lib がありません" }

# 出力先は作り直す。入力やこのリポジトリを含むフォルダーを指定していたら、消す前に止める。
$target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out).TrimEnd('\', '/') + '\'
foreach ($from in @($Dist, $Repo, (Join-Path $PSScriptRoot '..\..'))) {
  if ($from -eq '') { continue }
  if (((Resolve-Path $from).Path.TrimEnd('\', '/') + '\').StartsWith($target, [StringComparison]::OrdinalIgnoreCase)) {
    throw "出力先 $Out は $from を含むため使えません"
  }
}
if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Path $Out | Out-Null
$Out = (Resolve-Path $Out).Path
# ライブラリと依存する DLL（ONNX Runtime・VC++ ランタイムがあればそれも）を同じフォルダへ。
Copy-Item (Join-Path $Dist 'bin\*.dll') $Out
# アプリが使うモデルだけ（bench 版の配布フォルダにある LLM・評価用のモデルなどは入れない）。
# 一覧は tools\package\asr-files.txt（Linux のスクリプトと共通）。a|b は先にあるほうだけ。
foreach ($line in Get-Content -Encoding UTF8 (Join-Path $PSScriptRoot 'asr-files.txt')) {
  $line = $line.Trim()
  if ($line -eq '' -or $line.StartsWith('#') -or $line.StartsWith('=')) { continue }
  $line = $line.TrimStart('!')
  foreach ($entry in $line.Split('|')) {
    $src = Join-Path $Dist $entry
    if (-not (Test-Path $src)) { continue }
    $dst = Join-Path $Out $entry
    New-Item -ItemType Directory -Force -Path (Split-Path $dst) | Out-Null
    Copy-Item -Recurse $src $dst
    break
  }
}
New-Item -ItemType Directory -Force -Path (Join-Path $Out 'configs') | Out-Null
Copy-TextAssets (Join-Path $Dist 'configs') (Join-Path $Out 'configs')
$licenses = Join-Path $Dist 'licenses'
if (Test-Path $licenses) { Copy-Item -Recurse $licenses (Join-Path $Out 'licenses') }
$license = Join-Path $Dist 'LICENSE'
if (Test-Path $license) {
  New-Item -ItemType Directory -Force -Path (Join-Path $Out 'licenses') | Out-Null
  Copy-Item $license (Join-Path $Out 'licenses\sherpa-embed-asr.LICENSE.txt')
}
if ($Repo -ne "") {
  $Repo = (Resolve-Path $Repo).Path
  Copy-TextAssets (Join-Path $Repo 'configs') (Join-Path $Out 'configs')
  $seibunka = Join-Path $Repo 'models\seibunka'
  if (Test-Path $seibunka) {
    $dst = Join-Path $Out 'models\seibunka'
    New-Item -ItemType Directory -Force -Path $dst | Out-Null
    Copy-Item (Join-Path $seibunka '*') $dst -Force
    $mozcNotice = Join-Path $seibunka 'NOTICE'
    if (Test-Path $mozcNotice) {
      New-Item -ItemType Directory -Force -Path (Join-Path $Out 'licenses') | Out-Null
      Copy-Item $mozcNotice (Join-Path $Out 'licenses\mozc_dictionary_oss.NOTICE.txt') -Force
    }
  }
  # 正文化は既定で有効。かな漢字表が無いまま配ると製品で正文化が使えないので止める
  foreach ($need in @('models\seibunka\kana_kanji.tsv', 'models\seibunka\NOTICE')) {
    if (-not (Test-Path (Join-Path $Out $need))) {
      throw "$need がありません（asr-src で python scripts\fetch_text_assets.py --only seibunka）"
    }
  }
  foreach ($notice in @('punct_ja_conv.NOTICE.txt', 'punct_ja_cv.NOTICE.txt', 'seibunka_ngram.NOTICE.txt')) {
    $src = Join-Path $Repo "licenses\$notice"
    if (Test-Path $src) {
      New-Item -ItemType Directory -Force -Path (Join-Path $Out 'licenses') | Out-Null
      Copy-Item $src (Join-Path $Out 'licenses') -Force
    }
  }
}

# 英語モデル: 同梱したならライセンス表記（NOTICE と Apache-2.0 の本文）を licenses へ。
$enDir = Join-Path $Out 'models\sherpa-onnx-zipformer-en-2023-06-26'
$enFiles = @('encoder-epoch-99-avg-1.int8.onnx', 'decoder-epoch-99-avg-1.int8.onnx', 'joiner-epoch-99-avg-1.int8.onnx', 'tokens.txt')
$enMissing = @($enFiles | Where-Object { -not (Test-Path (Join-Path $enDir $_)) })
if ($enMissing.Count -eq 0) {
  $licDir = Join-Path $Out 'licenses'
  New-Item -ItemType Directory -Force -Path $licDir | Out-Null
  Copy-Item (Join-Path $PSScriptRoot 'asr-notices\sherpa-onnx-zipformer-en-2023-06-26.NOTICE.txt') $licDir -Force
  if (-not (Test-Path (Join-Path $licDir 'Apache-2.0.txt'))) {
    Copy-Item (Join-Path $PSScriptRoot 'license-texts\Apache-2.0.txt') $licDir
  }
}

$check = Join-Path $Dist 'bin\asr_bundle_check.exe'
if (Test-Path $check) {
  & $check $Out
  if ($LASTEXITCODE -ne 0) { throw 'asr_bundle_check: 足りないものがあります' }
}
# 必須の同梱物（asr-files.txt の ! と =）を確かめる。英語モデルも求めるときは -RequireEnglish（S4-001）。
$checkArgs = @((Join-Path $PSScriptRoot 'check-asr-bundle.mjs'), $Out)
if ($RequireEnglish) { $checkArgs += '--require-english' }
& node @checkArgs
if ($LASTEXITCODE -ne 0) { throw 'ASR の同梱物が足りません（check-asr-bundle.mjs）' }
$size = (Get-ChildItem -Recurse $Out | Measure-Object -Sum Length).Sum / 1MB
'{0} ({1:N0} MB)' -f $Out, $size
