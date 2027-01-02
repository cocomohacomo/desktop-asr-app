# 候補の通し試験を順に回す (背景で)。1 つが不合格でも次へ進む。queue.ps1 [-Steps c0,c1,c2,inst,c3,c4,c5]
param([string]$Steps = 'c0,c1,c2,inst,c3,c3b,c4,c5', [string]$After = '') # After: その回が終わってから始める
$rc = 'D:\DX\desktop-asr-app\target\device-test-rc'; $dt = 'D:\DX\desktop-asr-app\target\device-test-1222'; Set-Location $rc
function Ps1 { & powershell -NoProfile -ExecutionPolicy Bypass -File @args }
$old = (Get-ChildItem "$dt\zip-v30" -Directory | Where-Object Name -like '*portable')[0].FullName
for ($i = 0; -not (Select-String -Path rc.log -Pattern '展開 完了' -Encoding UTF8 -Quiet); $i++) { if ($i -gt 120) { Add-Content -Encoding UTF8 queue.log '候補の取り込みが終わらない'; exit 1 }; Start-Sleep 15 } # 候補の取り込みを待つ
if ($After) { while (-not (Select-String -Path rc.log -Pattern "終了 $After " -Encoding UTF8 -Quiet)) { Start-Sleep 5 }; Start-Sleep 15 }
foreach ($s in $Steps.Split(',')) {
  Add-Content -Encoding UTF8 queue.log "[$(Get-Date -Format 'MM-dd HH:mm:ss')] $s 空き D $([int]((Get-PSDrive D).Free/1GB))GB"
  switch ($s) {
    'c0' { Ps1 rc.ps1 -Run c0 -Tests OLDMAKE -App $old }
    'c1' { Ps1 rc.ps1 -Run c1 -Tests 'HOME,OLDVP,SPLIT,REREC,PEOPLE,NAMES,LAYOUT,UNDO,RESTORE,DRAFT,RESERVE,DICT,SAFE' -Old "$rc\c0\made-old.oed" }
    'c1b' { Ps1 rc.ps1 -Run c1b -Tests 'OLDVP,SPLIT,REREC,PEOPLE,NAMES,LAYOUT,UNDO,RESTORE,DRAFT,RESERVE,DICT,SAFE' -Old "$rc\c0\made-old.oed" -From c1 }
    'c2' { Ps1 rc.ps1 -Run c2 -Tests 'EDITOPS,TYPING,EXPORT,INFO,PLAY,MEDIA,STOPGO,BATCH,CLOSE,KILLREC,KILLASR,SHARE,BIG,PORTABLE' -From c1 }
    'inst' { Ps1 install.ps1 -Old ((@('v27', 'v30') | ForEach-Object { (Get-ChildItem "$dt\release-$_" -Recurse -Filter '*setup.exe')[0].FullName }) -join '|') -New (Get-ChildItem dist -Recurse -Filter '*setup.exe')[0].FullName }
    'inst2' { Ps1 install.ps1 -Run inst2 -Old (Get-ChildItem "$dt\release-v30" -Recurse -Filter '*setup.exe')[0].FullName -New (Get-ChildItem dist -Recurse -Filter '*setup.exe')[0].FullName }
    'c3' { Ps1 rc.ps1 -Run c3 -Tests HOUR -From c1 }
    'c3b' { $env:HOUR_DOC = "$rc\c3\hour.vdoc"; Ps1 rc.ps1 -Run c3b -Tests HOURDOC -From c1 }
    'c4b' { Ps1 rc.ps1 -Run c4b -Tests BIG4G }
    'c4' { Ps1 rc.ps1 -Run c4 -Tests BIG4G }
    'c5' { Ps1 rc.ps1 -Run c5 -Tests LONGREC }
  }
}
Add-Content -Encoding UTF8 queue.log "[$(Get-Date -Format 'MM-dd HH:mm:ss')] 完了"
