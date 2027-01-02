# 通し試験の状態を短く出す: status.ps1 [-Wait c1] [-Show c0,c1] (-Wait はその回が終わるまで、長くて 9 分半待つ)
param([string]$Wait = '', [string]$Show = '')
Set-Location 'D:\DX\desktop-asr-app\target\device-test-rc'
if ($Wait) { for ($i = 0; $i -lt 38 -and -not (Select-String -Path rc.log -Pattern "終了 $Wait " -Encoding UTF8 -Quiet); $i++) { Start-Sleep 15 } }
Get-Date -Format HH:mm:ss; Get-Content rc.log -Tail 4 -Encoding UTF8; Get-Content queue.log -Tail 3 -Encoding UTF8 -EA 0
foreach ($n in $Show.Split(',')) { if ($n -and (Test-Path "$n.log")) { "-- $n"; Get-Content "$n.log" -Encoding UTF8 | Select-String 'NG|^==|^    [^o ]|PASS' | ForEach-Object { $_.Line.Substring(0, [Math]::Min(300, $_.Line.Length)) } } }
