# 候補の配布版を取り込み、試験を順に回す (背景で動かす)。終わりまで音は消音。
#   rc.ps1 -Get <run id>                     取り込み・照合・展開
#   rc.ps1 -Run <回の名前> -Tests <A,B> [-From <回>] [-Max <時間の上限 (分)>]
param([string]$Get = '', [string]$Run = '', [string]$Tests = '', [string]$From = '', [string]$App = '', [string]$Asr = '', [string]$Old = '-')
$ErrorActionPreference = 'Stop'; $dt = 'D:\DX\desktop-asr-app\target\device-test-1222'; $rc = 'D:\DX\desktop-asr-app\target\device-test-rc'
$env:PATH += ";$env:LOCALAPPDATA\Programs\gh\bin"; Set-Location $rc
function Say($m) { Add-Content -Encoding UTF8 "$rc\rc.log" "[$(Get-Date -Format 'MM-dd HH:mm:ss')] $m" }
try {
  if ($Get) {
    Say "取り込み $Get"; if (Test-Path dist) { throw 'dist が既にある' }
    $ErrorActionPreference = 'Continue'; gh run download $Get -R cocomohacomo/desktop-asr-app -n desktop-asr-windows-x64 -D dist 2>&1 | Out-Null; if ($LASTEXITCODE) { throw 'ダウンロードに失敗' }; $ErrorActionPreference = 'Stop'
    $sums = Get-ChildItem dist -Recurse -Filter SHA256SUMS.txt | Select-Object -First 1
    foreach ($l in Get-Content $sums.FullName) { $h, $n = $l -split '\s+\*?', 2; $f = Get-ChildItem dist -Recurse -File | Where-Object Name -eq ($n.Trim() -replace '^.*/') | Select-Object -First 1; $g = (Get-FileHash $f.FullName).Hash; if ($g -ne $h) { throw "SHA-256 が違う $n" }; Say "照合 OK $n $h $($f.Length)" }
    Expand-Archive (Get-ChildItem dist -Recurse -Filter *portable.zip)[0].FullName app; Say "展開 完了"
  }
  if ($Run) {
    if (-not $App) { $App = (Get-ChildItem app -Directory)[0].FullName }; if (-not $Asr) { $Asr = "$App\asr" }; $wav = (Get-Content wav.txt -Encoding UTF8 -TotalCount 1).Trim()
    if (Get-Process desktop-asr -EA 0) { throw 'VDoc が開いている' }
    $before = & powershell -NoProfile -ExecutionPolicy Bypass -File "$dt\v7-mute.ps1" -Set 1; Say "開始 $Run $Tests (消音: $before)"
    try { $env:EXTRA = "$rc\release-check.mjs"; $env:R = $dt; $a = @('app-check.mjs', $App, $Asr, "$rc\$Run", $wav, $Old, $Tests); if ($From) { $a += "$rc\$From" }
      $p = Start-Process node -ArgumentList ($a | ForEach-Object { '"' + $_ + '"' }) -NoNewWindow -PassThru -Wait -RedirectStandardOutput "$rc\$Run.log" -RedirectStandardError "$rc\$Run.err"; Say "終了 $Run code $($p.ExitCode)"
    } finally { if ("$before" -notmatch 'before mute=True') { & powershell -NoProfile -ExecutionPolicy Bypass -File "$dt\v7-mute.ps1" -Set 0 | Out-Null; Say '消音を戻した' } }
  }
} catch { Say "STOP $($_.Exception.Message)"; exit 1 }
