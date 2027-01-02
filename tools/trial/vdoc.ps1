# VDoc Studio の試用版（作業ブランチの最新）を起動する。新しい版があれば、先に取り込む。
#   vdoc.cmd [文書.vdoc] [-NoUpdate] [-UpdateOnly]
# このスクリプトのフォルダに app\（本体・音声認識・データ）を持つ。データは app\data にだけ置き、
# インストール版・ほかの持ち運び版とは混ざらない。更新で替えるのは本体とこのスクリプトだけ。
param(
  [string]$Document = '',
  [switch]$NoUpdate,
  [switch]$UpdateOnly
)
$ErrorActionPreference = 'Stop'
$repo = 'cocomohacomo/desktop-asr-app'
$branch = 'claude/project-thread-iq3zdq'
$app = Join-Path $PSScriptRoot 'app'
$exe = Join-Path $app 'desktop-asr.exe'
$info = Join-Path $app 'trial.json'

function Read-Info([string]$path) {
  if (Test-Path -LiteralPath $path) { [IO.File]::ReadAllText($path) | ConvertFrom-Json }
}

# 外部コマンドの標準エラーで止まらないように実行し、失敗したら例外にする。
function Invoke-Gh([string[]]$arguments) {
  $gh = (Get-Command gh.exe -ErrorAction SilentlyContinue | Select-Object -First 1).Source
  if (-not $gh) { $gh = "$env:LOCALAPPDATA\Programs\gh\bin\gh.exe" }
  if (-not (Test-Path -LiteralPath $gh)) { throw 'GitHub CLI (gh) が見つかりません' }
  $before = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try { $out = & $gh @arguments 2>&1 } finally { $ErrorActionPreference = $before }
  if ($LASTEXITCODE -ne 0) { throw ($out | Out-String).Trim() }
  # 標準エラーの知らせは除く。
  $out | Where-Object { $_ -isnot [Management.Automation.ErrorRecord] }
}

function Update-App {
  $now = Read-Info $info
  # 引数に " を入れない（Windows PowerShell 5.1 は外部コマンドへ正しく渡せない）。
  $json = Invoke-Gh @('run', 'list', '-R', $repo, '--workflow', 'trial.yml', '--branch', $branch,
    '--status', 'success', '--limit', '1', '--json', 'databaseId,headSha')
  $run = $json | Out-String | ConvertFrom-Json | ForEach-Object { $_ } | Select-Object -First 1
  if (-not $run) { throw '取り込める版がまだありません' }
  $id = $run.databaseId
  $commit = $run.headSha
  if ($now -and $now.commit -eq $commit) {
    Write-Host "最新の版です ($($commit.Substring(0, 7)))"
    return
  }
  Write-Host "新しい版を取り込んでいます ($($commit.Substring(0, 7)))..."
  $new = Join-Path $PSScriptRoot "download\$id"
  if (Test-Path -LiteralPath $new) { Remove-Item -Recurse -Force -LiteralPath $new }
  Invoke-Gh @('run', 'download', $id, '-R', $repo, '-n', 'vdoc-trial-windows-x64', '-D', $new) | Out-Null
  $next = Read-Info (Join-Path $new 'trial.json')
  $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $new 'desktop-asr.exe')).Hash
  if ($hash -ne $next.sha256) { throw '取り込んだファイルが壊れています' }
  $asr = (Get-Content -LiteralPath (Join-Path $app 'asr-commit.txt') -TotalCount 1).Trim()
  if ($next.asr -ne $asr) { throw '音声認識の一式も新しくする必要があります。Claude に知らせてください' }
  # 先に隣へ写し終える。入れ替えられなければ前の版へ戻す（どちらで止まっても、起動できる版が残る）。
  Copy-Item -Force -LiteralPath (Join-Path $new 'desktop-asr.exe') "$exe.new"
  if (Test-Path -LiteralPath $exe) { Move-Item -Force -LiteralPath $exe "$exe.old" }
  try { Move-Item -LiteralPath "$exe.new" $exe } catch {
    if (Test-Path -LiteralPath "$exe.old") { Move-Item -LiteralPath "$exe.old" $exe }
    throw
  }
  Copy-Item -LiteralPath (Join-Path $new 'trial.json') $info
  Copy-Item -LiteralPath (Join-Path $new 'vdoc.ps1') (Join-Path $PSScriptRoot 'vdoc.ps1')
  Remove-Item -Recurse -Force -LiteralPath $new
  Write-Host '更新しました'
}

$running = @(Get-Process desktop-asr -ErrorAction SilentlyContinue)
$other = @($running | Where-Object { $_.Path -ne $exe })
if ($other.Count -gt 0) {
  # 同時に開けるのは 1 つだけで、起動しても開いている方が前に出る。
  Write-Warning "別の VDoc Studio が開いています。閉じてからもう一度実行してください: $($other[0].Path)"
  exit 1
}
if ($running.Count -gt 0) {
  Write-Host '試用版はもう開いています。更新するには、閉じてからもう一度実行してください'
  if ($UpdateOnly) { exit 1 }
} elseif (-not $NoUpdate) {
  try { Update-App } catch {
    if ($UpdateOnly -or -not (Test-Path -LiteralPath $exe)) { throw }
    Write-Warning "更新できないので、今の版で起動します: $($_.Exception.Message)"
  }
}
if ($UpdateOnly) { exit 0 }

$data = Join-Path $app 'data'
New-Item -ItemType Directory -Force $data, (Join-Path $data 'recording') | Out-Null
$env:DESKTOP_ASR_RECORDING_DIR = Join-Path $data 'recording'
$start = @{ FilePath = $exe; WorkingDirectory = $app }
if ($Document) { $start.ArgumentList = '"{0}"' -f (Resolve-Path -LiteralPath $Document).ProviderPath }
Start-Process @start
$version = Read-Info $info
if ($version -and $running.Count -eq 0) { Write-Host "起動しました ($($version.commit.Substring(0, 7)))" }
