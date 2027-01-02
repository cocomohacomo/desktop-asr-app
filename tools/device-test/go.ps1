# 台本を新しくし、rc.ps1 か install.ps1 を背景で始める: go.ps1 rc.ps1 -Run a -Tests HOME
$rc = 'D:\DX\desktop-asr-app\target\device-test-rc'; Push-Location D:\DX\desktop-asr-app
git fetch -q origin claude/project-thread-mitmou; git archive -o "$rc\s.zip" FETCH_HEAD:tools/device-test; Expand-Archive -Force "$rc\s.zip" $rc; Pop-Location
if ($args.Count) { $p = Start-Process powershell -WindowStyle Hidden -PassThru -WorkingDirectory $rc -ArgumentList (@('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$rc\$($args[0])") + @($args | Select-Object -Skip 1 | ForEach-Object { '"' + $_ + '"' })); "started $($p.Id)" }
