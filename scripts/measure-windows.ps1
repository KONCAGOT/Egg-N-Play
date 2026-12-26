# Measures "Egg-N-Play" on this PC: startup time, memory and CPU while idle, size on disk.
# It only reads. It opens the app and closes nothing. Quit the app first (egg next to the clock > Quit).
param([string]$Exe = "$env:LOCALAPPDATA\Programs\Egg-N-Play\Egg-N-Play.exe", [int]$Settle = 60)
$ErrorActionPreference = 'Stop'
$name = [IO.Path]::GetFileNameWithoutExtension($Exe)
if (-not (Test-Path $Exe)) { Write-Host "Not found: $Exe"; exit 1 }
if (Get-Process -Name $name -ErrorAction SilentlyContinue) { Write-Host 'The app is open. Quit it from the egg next to the clock and run this again.'; exit 1 }
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class W {
  delegate bool E(IntPtr h, IntPtr l); [StructLayout(LayoutKind.Sequential)] struct R { public int a, b, c, d; }
  [DllImport("user32.dll")] static extern bool EnumWindows(E e, IntPtr l); [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p); [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  public static int Widest(uint pid) { int m = 0; EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); R r; if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r)) m = Math.Max(m, r.c - r.a); return true; }, IntPtr.Zero); return m; }
}
'@
function Tree([int]$root) {
  # Includes WebView2 processes, which are children of the app.
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name; $ids = @($root); $i = 0
  while ($i -lt $ids.Count) { $all | Where-Object { $_.ParentProcessId -eq $ids[$i] -and $ids -notcontains $_.ProcessId -and $_.Name -notlike 'java*' } | ForEach-Object { $ids += [int]$_.ProcessId }; $i++ }
  $ids
}
function Snap([int[]]$ids) {
  $p = Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { $ids -contains [int]$_.IDProcess }
  [pscustomobject]@{ Processes = @($p).Count; PrivateMB = [math]::Round(($p | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB); WorkingSetMB = [math]::Round(($p | Measure-Object WorkingSet -Sum).Sum / 1MB) }
}
function Cpu([int[]]$ids) { (Get-Process -Id $ids -ErrorAction SilentlyContinue | Measure-Object CPU -Sum).Sum }
$t = [Diagnostics.Stopwatch]::StartNew(); $app = Start-Process $Exe -PassThru; $first = 0; $main = 0
while ($t.Elapsed.TotalSeconds -lt 60 -and -not $main) { $w = [W]::Widest([uint32]$app.Id); if ($w -gt 0 -and -not $first) { $first = $t.Elapsed.TotalSeconds }; if ($w -ge 900) { $main = $t.Elapsed.TotalSeconds }; Start-Sleep -Milliseconds 15 }
Write-Host "Waiting $Settle seconds without touching the app..."; Start-Sleep $Settle
$ids = Tree $app.Id; $a = Cpu $ids; Start-Sleep 20; $open = Snap $ids; $cpu = ((Cpu $ids) - $a) / 20 * 100
Write-Host "Now close the window with the X, so that the app stays by the clock. Waiting $Settle seconds..."; Start-Sleep $Settle
$ids = Tree $app.Id; $a = Cpu $ids; Start-Sleep 20; $back = Snap $ids; $cpub = ((Cpu $ids) - $a) / 20 * 100
$size = [math]::Round((Get-ChildItem (Split-Path $Exe) -Recurse -File | Measure-Object Length -Sum).Sum / 1MB)
[pscustomobject]@{ FirstWindowSeconds = [math]::Round($first, 2); MainWindowSeconds = [math]::Round($main, 2)
  OpenProcesses = $open.Processes; OpenPrivateMB = $open.PrivateMB; OpenWorkingSetMB = $open.WorkingSetMB; OpenCpuPercentOfOneCore = [math]::Round($cpu, 2)
  BackgroundProcesses = $back.Processes; BackgroundPrivateMB = $back.PrivateMB; BackgroundWorkingSetMB = $back.WorkingSetMB; BackgroundCpuPercentOfOneCore = [math]::Round($cpub, 2); InstalledMB = $size } | Format-List
