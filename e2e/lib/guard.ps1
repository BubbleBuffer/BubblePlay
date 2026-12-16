# Guard for a run on a PC a person may come back to (the night run, e2e/night/start.ps1). Inert unless Start-Guard was called.
# It keeps the run from ever fighting a person for the keyboard or the mouse:
#  - before the run, and before every step that takes focus or moves the pointer, the person must not have used the PC since
#    the run's own last input (GetLastInputInfo, compared with the tick the run recorded right after its own last input, and the
#    pointer where the run left it);
#  - a watcher thread repeats that check every 250 ms while the run waits, and ends the process at once when someone moved the
#    pointer or typed (the launcher then puts everything back);
#  - the run's real clicks and keys go only to the app's own window: the window under the point and the foreground window must
#    belong to the app's process.
if (-not ('E2eGuard' -as [type])) {
  Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Threading; using System.Diagnostics;
public static class E2eGuard {
  [StructLayout(LayoutKind.Sequential)] struct LII { public uint size, time; }
  [StructLayout(LayoutKind.Sequential)] struct PT { public int x, y; }
  [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LII i);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out PT p);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(PT p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsWindow(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool attach);
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  public static uint LastTick() { LII i = new LII(); i.size = 8; GetLastInputInfo(ref i); return i.time; }
  public static uint IdleMs() { return unchecked((uint)Environment.TickCount) - LastTick(); }
  public static int[] Cursor() { SetProcessDPIAware(); PT p; GetCursorPos(out p); return new int[] { p.x, p.y }; }
  public static void SetCursor(int x, int y) { SetProcessDPIAware(); SetCursorPos(x, y); }
  static uint PidOf(IntPtr h) { if (h == IntPtr.Zero) return 0; uint p; GetWindowThreadProcessId(h, out p); return p; }
  // The process that owns the top-level window under a screen point (windows that let the mouse through do not count).
  public static uint PidAt(int x, int y) { SetProcessDPIAware(); PT p = new PT(); p.x = x; p.y = y; IntPtr h = WindowFromPoint(p); if (h == IntPtr.Zero) return 0; return PidOf(GetAncestor(h, 2)); }
  public static uint ForegroundPid() { return PidOf(GetForegroundWindow()); }
  public static long Foreground() { return GetForegroundWindow().ToInt64(); }
  public static bool RestoreForeground(long h) {
    IntPtr w = new IntPtr(h); if (w == IntPtr.Zero || !IsWindow(w)) return false;
    if (GetForegroundWindow() == w) return true;
    if (SetForegroundWindow(w) && GetForegroundWindow() == w) return true;
    IntPtr fg = GetForegroundWindow(); uint dummy; uint t = GetWindowThreadProcessId(fg, out dummy); uint me = GetCurrentThreadId();
    if (fg != IntPtr.Zero && t != me && AttachThreadInput(me, t, true)) { SetForegroundWindow(w); AttachThreadInput(me, t, false); if (GetForegroundWindow() == w) return true; }
    keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(0x12, 0, 2, UIntPtr.Zero);
    return SetForegroundWindow(w) && GetForegroundWindow() == w;
  }

  // The run's own state: the tick and pointer right after its last own input, and whether it is in the middle of one.
  static readonly object L = new object();
  static uint tick; static int px, py; static int busy; static int tolerance = 2;
  static Timer watcher; static string abortFile;
  public static string Tripped;
  public static void Begin() { lock (L) { busy++; } }
  public static void End() { lock (L) { tick = LastTick(); int[] c = Cursor(); px = c[0]; py = c[1]; if (busy > 0) busy--; } }
  public static void Sync() { End(); Begin(); lock (L) { busy--; } }
  // Null when nobody but the run used the keyboard or the pointer since its last own input.
  public static string Check() {
    lock (L) {
      if (busy > 0) return null;
      if (LastTick() != tick) return "a person used the keyboard or the mouse";
      int[] c = Cursor();
      if (Math.Abs(c[0] - px) > tolerance || Math.Abs(c[1] - py) > tolerance) return "a person moved the mouse";
      return null;
    }
  }
  // The watcher ends this process when Check says someone is there, after writing why. The launcher puts everything back.
  public static void StartWatcher(string file, int periodMs) {
    abortFile = file;
    watcher = new Timer(delegate(object o) {
      string why = Check();
      if (why != null) {
        Tripped = why;
        try { System.IO.File.WriteAllText(abortFile, why); } catch { }
        Process.GetCurrentProcess().Kill();
      }
    }, null, periodMs, periodMs);
  }
  public static void StopWatcher() { if (watcher != null) { watcher.Dispose(); watcher = null; } }
}
'@
}

$script:Guard = $null

# Turns the guard on. Refuses to start (E2E-ABORT) unless the PC has been idle for $IdleMinutes and $SessionCheck (a script
# block that returns a reason text while somebody uses the PC remotely, or $null) finds nobody.
function Start-Guard([double]$IdleMinutes, [scriptblock]$SessionCheck, [string]$AbortFile) {
  $idle = [E2eGuard]::IdleMs() / 60000.0
  if ($idle -lt $IdleMinutes) { throw ("E2E-ABORT: the PC was used {0:N1} minutes ago; the run starts only after {1} minutes without input" -f $idle, $IdleMinutes) }
  $why = if ($SessionCheck) { & $SessionCheck } else { $null }
  if ($why) { throw "E2E-ABORT: $why" }
  $script:Guard = @{ SessionCheck = $SessionCheck; LastSession = [DateTime]::UtcNow }
  [E2eGuard]::Sync()
  if ($AbortFile) { [E2eGuard]::StartWatcher($AbortFile, 250) }
  Write-Info ("guard on: the PC was idle for {0:N1} minutes" -f $idle)
}
function Stop-Guard { [E2eGuard]::StopWatcher(); $script:Guard = $null }

# Called before every step that takes focus or moves the pointer, and while waiting.
function Assert-Alone {
  if (-not $script:Guard) { return }
  $why = [E2eGuard]::Check()
  if ($why) { throw "E2E-ABORT: $why" }
  if ($script:Guard.SessionCheck -and ([DateTime]::UtcNow - $script:Guard.LastSession).TotalSeconds -ge 2) {
    $script:Guard.LastSession = [DateTime]::UtcNow
    $why = & $script:Guard.SessionCheck
    if ($why) { throw "E2E-ABORT: $why" }
  }
}

# Runs one input step of the run (a click, a key, a focus change): checks first, records the state after it.
function Invoke-Input([scriptblock]$Step) {
  if (-not $script:Guard) { & $Step; return }
  Assert-Alone
  [E2eGuard]::Begin()
  try { & $Step } finally { [E2eGuard]::End() }
}

# The foreground window must be the app's before a key goes out, and the window under the point must be the app's before a click.
function Assert-InputGoesToApp([int]$AppPid, [object]$Point = $null) {
  if (-not $script:Guard) { return }
  if ([E2eGuard]::ForegroundPid() -ne [uint32]$AppPid) { throw "E2E-ABORT: the foreground window is not the test app's (pid $AppPid); no input is sent" }
  if ($Point) {
    $owner = [E2eGuard]::PidAt([int]$Point.X, [int]$Point.Y)
    if ($owner -ne [uint32]$AppPid) { throw "E2E-ABORT: the window under the point $($Point.X),$($Point.Y) is not the test app's (pid $owner, not $AppPid); no click is sent" }
  }
}

# Null when no remote viewer is using the host whose Devices pipe has this suffix ('' = the installed host); else the reason.
# The host lists its paired devices on that pipe, and a device is "connected" while its session is admitted.
# When the installed host runs but its pipe cannot be read, the answer is "cannot tell", which counts as in use.
function Get-RemoteSessionReason([string]$Suffix = '') {
  $sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
  $name = "bubbleplay-devices-v1-$sid" + $(if ($Suffix) { "-$Suffix" } else { '' })
  $exists = [IO.Directory]::GetFiles('\\.\pipe\') -contains "\\.\pipe\$name"
  if (-not $exists) {
    if ($Suffix) { return $null }
    $ours = @($script:Tracked | ForEach-Object { $_.Id })
    if ($script:PidList -and (Test-Path $script:PidList)) { $ours += @(Get-Content $script:PidList | ForEach-Object { $f = $_ -split ' '; if ($f.Count -ge 2) { [int]$f[1] } }) }
    $host1 = @(Get-Process -Name 'bubbleplay-host' -ErrorAction SilentlyContinue | Where-Object { $ours -notcontains $_.Id })
    if ($host1.Count) { return 'the installed host is running but its Devices pipe cannot be found, so nobody can tell whether a viewer is connected' }
    return $null
  }
  $pipe = [System.IO.Pipes.NamedPipeClientStream]::new('.', $name, [System.IO.Pipes.PipeDirection]::In, [System.IO.Pipes.PipeOptions]::Asynchronous)
  try {
    try { $pipe.Connect(1500) } catch { return 'the installed host''s Devices pipe cannot be opened, so nobody can tell whether a viewer is connected' }
    $reader = [System.IO.StreamReader]::new($pipe, [System.Text.UTF8Encoding]::new($false))
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $pending = $null
    while ($sw.ElapsedMilliseconds -lt 2500) {
      if ($null -eq $pending) { $pending = $reader.ReadLineAsync() }
      if (-not $pending.Wait(300)) { continue }
      $line = $pending.Result; $pending = $null
      if ($null -eq $line) { break }
      if (-not $line.Trim()) { continue }
      $ev = $line | ConvertFrom-Json
      if ($ev.type -eq 'list') {
        $on = @($ev.devices | Where-Object { $_.connected })
        if ($on.Count) { return "a viewer is connected to the host ($($on.Count) session(s))" }
        return $null
      }
    }
    return 'the host''s Devices pipe sent no device list, so nobody can tell whether a viewer is connected'
  } finally { $pipe.Dispose() }
}
