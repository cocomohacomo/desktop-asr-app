# 画面が描くタイトルバーで、窓の移動・端での大きさの変更・最大化・最小化・終了が効くかを、マウスで確かめる。
# 自動検査の Windows で動かす。空のデータで起動し、利用者の試用版には触れない。
param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class W {
  public struct R { public int L, T, Right, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int he, bool p);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int he, uint f);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public struct P { public int X, Y; }
  delegate bool E(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(E e, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(P p);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  static string Name(IntPtr h) {
    var c = new StringBuilder(128); var t = new StringBuilder(128); uint p; GetClassName(h, c, 128); GetWindowText(h, t, 128);
    GetWindowThreadProcessId(h, out p); return h + " pid=" + p + " " + c + " [" + t + "]";
  }
  /// マウスの下・手前の窓と、アプリの見えている窓（閉じないときの手がかり）。
  public static string State(uint pid, int x, int y) {
    var s = new StringBuilder("  under: " + Name(WindowFromPoint(new P { X = x, Y = y })) + "\n  front: " + Name(GetForegroundWindow()));
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) s.Append("\n  shown: " + Name(h)); return true; }, IntPtr.Zero);
    return s.ToString();
  }
}
'@
[W]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
$data = Join-Path ([IO.Path]::GetTempPath()) "vdoc-window-check-$PID"
$env:DESKTOP_ASR_DATA_DIR = $data
$env:DESKTOP_ASR_VOICEPRINT_STORE = "$data\voiceprints"
$script:failed = 0

function Rect { $r = New-Object W+R; [W]::GetWindowRect($script:h, [ref]$r) | Out-Null; $r }
function Title { $s = New-Object Text.StringBuilder 256; [W]::GetWindowText($script:h, $s, 256) | Out-Null; "$s" }
function Check($name, $ok, $detail) {
  if (-not $ok) { $script:failed++ }
  '{0} {1} {2}' -f $(if ($ok) { 'OK' } else { 'NG' }), $name, $detail
}
function Shot($name) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
  [Drawing.Graphics]::FromImage($bmp).CopyFromScreen(0, 0, 0, 0, $bmp.Size)
  $bmp.Save("$Out\$name.png")
}
function Click([int]$x, [int]$y, [int]$times = 1) {
  [W]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 300
  for ($i = 0; $i -lt $times; $i++) {
    [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60
    [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 90
  }
  Start-Sleep -Milliseconds 1200
}
function Drag([int]$x, [int]$y, [int]$dx, [int]$dy) {
  [W]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -Milliseconds 400
  [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 200
  for ($i = 1; $i -le 20; $i++) {
    [W]::SetCursorPos($x + [int]($dx * $i / 20), $y + [int]($dy * $i / 20)) | Out-Null
    Start-Sleep -Milliseconds 40
  }
  Start-Sleep -Milliseconds 200
  [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 800
}
function Near($a, $b, $by = 12) { [Math]::Abs($a - $b) -le $by }

# 起動して、窓が出て落ち着くまで待つ。
function Start-App {
  $script:p = Start-Process $Exe -PassThru
  for ($i = 0; $i -lt 60; $i++) {
    Start-Sleep 1; $p.Refresh()
    if ($p.HasExited) { throw "アプリが終わりました（$($p.ExitCode)）" }
    if ($p.MainWindowHandle -ne 0 -and $p.MainWindowTitle -eq 'VDoc Studio') { break }
  }
  Start-Sleep 5; $p.Refresh(); $script:h = $p.MainWindowHandle
  [W]::MoveWindow($h, 40, 40, 860, 560, $true) | Out-Null
  # 最小化から戻すと実行環境の別の窓の後ろになり、マウスがそちらへ当たるので、常に手前に置く。
  [W]::SetWindowPos($h, [IntPtr]::new(-1), 0, 0, 0, 0, 3) | Out-Null
  [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 2
}
# 窓が消えるまでと、録音や認識の片付けを済ませて終わるまでを分けて測る。
function Wait-Closed($seconds) {
  $clock = [Diagnostics.Stopwatch]::StartNew(); $script:gone = $null
  while (-not $p.HasExited -and $clock.Elapsed.TotalSeconds -lt $seconds) {
    if ($null -eq $gone -and -not [W]::IsWindowVisible($h)) { $script:gone = $clock.Elapsed.TotalSeconds }
    Start-Sleep -Milliseconds 200; $p.Refresh()
  }
  $script:ended = $clock.Elapsed.TotalSeconds
}
function Close-ByButton($when) {
  $r = Rect; $x = $r.Right - 23; $y = $r.T + 24
  Click $x $y
  Wait-Closed 12
  Check "$when、ボタンで終了" $p.HasExited ('{0:n1} 秒' -f $ended)
  if ($p.HasExited) { return }
  [W]::State($p.Id, $x, $y); Shot "closing-$($script:failed)"
  Click $x $y; Wait-Closed 8; "  もう一度押す: 終了 $($p.HasExited)"
  if (-not $p.HasExited) {
    [W]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null; Wait-Closed 12
    "  WM_CLOSE: 終了 $($p.HasExited)"; [W]::State($p.Id, $x, $y)
  }
  if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() }
}

try {
  Start-App; Close-ByButton '起動した直後'
  Start-App
  $a = Rect; Shot '1-start'

  Drag ($a.L + 400) ($a.T + 24) 60 40; $b = Rect
  Check '上の段をつかんで動かす' ((Near ($b.L - $a.L) 60) -and (Near ($b.T - $a.T) 40)) "$($b.L - $a.L),$($b.T - $a.T)"

  # 影の付く窓は、見えている縁の外側に枠があることがあるので、縁から内へ少しずつ試す。
  $c = $b
  foreach ($in in 1, 3, 5, 8) {
    Drag ($b.Right - $in) ($b.T + 300) -80 0; $c = Rect
    if ($c.Right -ne $b.Right) { break }
  }
  Check '右の端で幅を変える' ((Near ($b.Right - $c.Right) 80) -and $c.L -eq $b.L) "$($c.Right - $b.Right)（縁から $in px）"
  Drag ($c.L + $in) ($c.T + $in) 40 30; $d = Rect
  Check '左上の角で大きさを変える' ((Near ($d.L - $c.L) 40) -and (Near ($d.T - $c.T) 30) -and $d.Right -eq $c.Right) "$($d.L - $c.L),$($d.T - $c.T)"

  Click ($d.L + 400) ($d.T + 24) 2; $e = Rect; $area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea; Shot '2-maximized'
  Check '2 回押すと最大化' ([W]::IsZoomed($h)) ''
  Check '最大化でタスクバーを隠さない' ($e.B -le $area.Bottom + 9) "窓の下 $($e.B)、使える所の下 $($area.Bottom)"
  Click ($area.Right - 69) ($area.Top + 24); $f = Rect
  Check 'ボタンで元の大きさ' (-not [W]::IsZoomed($h) -and $f.L -eq $d.L -and $f.Right -eq $d.Right) ''

  Click ($f.Right - 115) ($f.T + 24)
  Check 'ボタンで最小化' ([W]::IsIconic($h)) ''
  Check '最小化中の題' ((Title) -like 'VDoc - *') (Title)
  [W]::ShowWindow($h, 9) | Out-Null; Start-Sleep 2; $g = Rect
  Check '戻したときの題と位置' ((Title) -eq 'VDoc Studio' -and $g.L -eq $f.L) (Title)

  Close-ByButton '最小化から戻した後'
} finally {
  Shot '9-end'
  if (-not $p.HasExited) { $p.Kill() }
  if ($failed) {
    Get-ChildItem $data -Recurse -Filter desktop-asr.log -ErrorAction SilentlyContinue |
      ForEach-Object { Get-Content $_.FullName -Tail 40 -Encoding utf8 }
  }
}
if ($failed) { throw "$failed 件が合いません" }
