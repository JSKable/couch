# Shared by the Windows checks: opens Couch, presses keys and takes screenshots.
$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
$exe = "$root\target\release\couch.exe"
New-Item -ItemType Directory -Force shots | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class U {
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
}
'@
function Key([int[]]$codes, [int]$hold = 60) {
  foreach ($k in $codes) {
    [U]::keybd_event($k, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds $hold
    [U]::keybd_event($k, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 400
  }
}
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
  $i.Save("$root\shots\$name.png")
}
function Open($name, $arguments) {
  $p = Start-Process $exe $arguments -PassThru -RedirectStandardOutput "shots\$name.out" -RedirectStandardError "shots\$name.err"
  foreach ($n in 1..100) { $p.Refresh(); if ($p.HasExited -or $p.MainWindowHandle -ne 0) { break }; Start-Sleep -Milliseconds 200 }
  if ($p.HasExited) { Get-Content "shots\$name.out", "shots\$name.err"; throw "$name exited with code $($p.ExitCode)" }
  Start-Sleep 3
  [U]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
  Write-Host "$name in front: $([U]::GetForegroundWindow() -eq $p.MainWindowHandle)"
  $p
}
$left, $up, $right, $down, $ok, $back = 0x25, 0x26, 0x27, 0x28, 0x0D, 0x1B
