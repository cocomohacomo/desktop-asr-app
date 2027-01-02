# インストール → 上書き → 関連付けで開く → アンインストール (データは残す)。利用者のデータは起動に使わず、前後で同じことを確かめる
param([string]$Old, [string]$New, [string]$Run = 'inst')
$ErrorActionPreference = 'Stop'; $rc = 'D:\DX\desktop-asr-app\target\device-test-rc'; $dt = 'D:\DX\desktop-asr-app\target\device-test-1222'; Set-Location $rc
$log = "$rc\install.log"; function Say($m) { Add-Content -Encoding UTF8 $log "[$(Get-Date -Format 'HH:mm:ss')] $m" }
$keys = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
function Entry { Get-ItemProperty $keys -EA 0 | Where-Object { $_.DisplayName -like 'VDoc Studio*' } }
$data = "$env:LOCALAPPDATA\app.desktop-asr.desktop"
function Snap { if (Test-Path $data) { (Get-ChildItem $data -Recurse -File -Force | Where-Object FullName -notmatch '\\EBWebView\\' | Sort-Object FullName | ForEach-Object { "$($_.FullName) $((Get-FileHash -LiteralPath $_.FullName).Hash)" }) -join "`n" } else { '' } }
function Links { @(Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs", ([Environment]::GetFolderPath('Desktop')) -Recurse -Filter 'VDoc Studio*.lnk' -EA 0 | ForEach-Object FullName) }
function Show($w) { $e = Entry; $d = "$($e.InstallLocation)".Trim('"'); $f = if ($d -and (Test-Path $d)) { @(Get-ChildItem $d -Recurse -File).Count } else { 0 }; Say "$w 版=$($e.DisplayVersion) 件=$(@($e).Count) 場所=$d ファイル=$f ショートカット=$(@(Links).Count) 関連付け=$((Get-ItemProperty 'HKCU:\Software\Classes\.vdoc' -EA 0).'(default)') 利用者データ同じ=$((Snap) -eq $s0)"; $d }
function Go($exe, $a) { $t = Get-Date; $p = Start-Process $exe -ArgumentList $a -PassThru -Wait; "$($p.ExitCode) $([int]((Get-Date) - $t).TotalSeconds)秒" }
try {
  if (Entry) { throw '既にインストール版がある。触らない' }; if (Get-Process desktop-asr -EA 0) { throw 'VDoc が開いている' }
  if ((Test-Path $data) -and -not (Test-Path userdata-backup)) { Copy-Item -Recurse -LiteralPath $data userdata-backup }
  $s0 = Snap; Say "利用者データ $(@($s0 -split "`n").Count) 件"
  foreach ($o in $Old.Split('|')) { Say "前の版を入れる $(Split-Path $o -Leaf) $(Go $o '/S')"; [void](Show '前の版') }
  Say "候補を上書き $(Go $New '/S')"; $d = Show '上書き後'
  $app = (Get-ChildItem app -Directory)[0].FullName; $same = (Get-FileHash "$d\desktop-asr.exe").Hash -eq (Get-FileHash "$app\desktop-asr.exe").Hash; $asr = (Get-ChildItem $d -Recurse -Filter sherpa_embed_asr.dll | Select-Object -First 1).DirectoryName
  $df = 'const f=require("fs"),[a,b]=process.argv.slice(2).map((p)=>f.readFileSync(p)),d=[];if(a.length===b.length)for(let i=0;i<a.length;i++)if(a[i]!==b[i])d.push(i);console.log(a.length,b.length,"違うバイト",d.length,d.length?a.toString("latin1",d[0]-24,d[0]+8).replace(/[^ -~]/g,".")+" / "+b.toString("latin1",d[0]-24,d[0]+8).replace(/[^ -~]/g,"."):"")'
  Set-Content -Encoding UTF8 df.cjs $df; Say "本体の比べ $((& node df.cjs "$d\desktop-asr.exe" "$app\desktop-asr.exe") -join ' ')"
  $miss = @(Get-ChildItem "$app\asr" -Recurse -File | Where-Object { $x = $_.FullName.Replace("$app\asr", $asr); -not (Test-Path -LiteralPath $x) -or (Get-FileHash -LiteralPath $x).Hash -ne (Get-FileHash -LiteralPath $_.FullName).Hash }).Count; Say "本体が持ち運び版と同じ=$same 音声認識の違い=$miss 件"
  $env:INSTALLED = $d; & powershell -NoProfile -ExecutionPolicy Bypass -File rc.ps1 -Run $Run -Tests 'INSTALLED' -From c1; $r = Get-Content "$Run.log" -Encoding UTF8 -Tail 4; Say "起動の試験 $r"
  if (Get-Process desktop-asr -EA 0) { throw '試験のアプリが残っている' }
  $u = Get-ChildItem $d -Filter 'uninstall*.exe' | Select-Object -First 1; Copy-Item $u.FullName "$rc\un.exe" -Force
  Say "アンインストール $(Go "$rc\un.exe" "/S _?=$d")"; Start-Sleep 5; [void](Show '削除後'); Say "残ったもの: $(if (Test-Path $d) { (Get-ChildItem $d -Recurse -File | ForEach-Object Name) -join ' ' } else { 'なし' })"
  Say '完了'
} catch { Say "STOP $($_.Exception.Message)"; exit 1 }
