# Real keyboard input for the app window: Windows SendInput, the same call a person's keyboard ends in.
# (bb key cannot send chords in a profile build: Flutter's key names are stripped there.)
if (-not ('E2eInput' -as [type])) {
  Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class E2eInput {
  [StructLayout(LayoutKind.Sequential)] struct KI { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] struct MI { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] struct IU { [FieldOffset(0)] public KI ki; [FieldOffset(0)] public MI mi; [FieldOffset(0)] public long pad1; [FieldOffset(8)] public long pad2; [FieldOffset(16)] public long pad3; [FieldOffset(24)] public long pad4; }
  [StructLayout(LayoutKind.Sequential)] struct INP { public uint type; public IU u; }
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] static extern uint SendInput(uint n, INP[] i, int size);
  [DllImport("user32.dll")] static extern uint MapVirtualKey(uint code, uint type);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool attach);
  [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int l, t, r, b; }
  [StructLayout(LayoutKind.Sequential)] struct POINT { public int x, y; }
  // The client area of the app's window in screen pixels: x, y, width, height.
  public static int[] ClientRect(uint pid) {
    SetProcessDPIAware();
    IntPtr h = WindowOf(pid); if (h == IntPtr.Zero) return null;
    RECT r; GetClientRect(h, out r); POINT p = new POINT(); ClientToScreen(h, ref p);
    return new int[] { p.x, p.y, r.r - r.l, r.b - r.t };
  }
  // What the app's window shows (client area only), drawn into a bitmap's device context, also while another window covers it.
  public static bool PrintClient(uint pid, IntPtr hdc) {
    IntPtr h = WindowOf(pid); if (h == IntPtr.Zero) return false;
    return PrintWindow(h, hdc, 1 | 2);
  }
  public static uint Scan(ushort vk) { return MapVirtualKey(vk, 0); }
  static void Send(INP i) { SendInput(1, new INP[] { i }, Marshal.SizeOf(typeof(INP))); }
  static void Mouse(uint flags, uint data) { INP i = new INP(); i.type = 0; i.u.mi.flags = flags; i.u.mi.data = data; Send(i); }
  public static void MoveTo(int x, int y) { SetProcessDPIAware(); SetCursorPos(x, y); }
  public static void Click(int x, int y) { MoveTo(x, y); System.Threading.Thread.Sleep(60); Mouse(2, 0); System.Threading.Thread.Sleep(40); Mouse(4, 0); }
  public static void Wheel(int notches) { Mouse(0x800, unchecked((uint)(notches * 120))); }
  // Ctrl held and one wheel event per notch (the app zooms a tenth per event): positive notches zoom in.
  public static void CtrlWheel(int notches, int gapMs) {
    keybd_event(0x11, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60);
    int n = Math.Abs(notches); int sign = notches < 0 ? -1 : 1;
    for (int i = 0; i < n; i++) { Mouse(0x800, unchecked((uint)(sign * 120))); System.Threading.Thread.Sleep(gapMs); }
    System.Threading.Thread.Sleep(60); keybd_event(0x11, 0, 2, UIntPtr.Zero);
  }
  // One key press with its scan code, as a keyboard sends it.
  public static void Key(ushort vk) {
    INP[] a = new INP[2];
    for (int i = 0; i < 2; i++) { a[i].type = 1; a[i].u.ki.vk = vk; a[i].u.ki.scan = (ushort)MapVirtualKey(vk, 0); a[i].u.ki.flags = (uint)(i == 0 ? 0 : 2); }
    SendInput(2, a, Marshal.SizeOf(typeof(INP)));
  }
  public static IntPtr WindowOf(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) { found = h; return false; } return true; }, IntPtr.Zero);
    return found;
  }
  public static bool Focus(uint pid) {
    IntPtr h = WindowOf(pid); if (h == IntPtr.Zero) return false;
    if (GetForegroundWindow() == h) return true;
    ShowWindow(h, 9);
    // First without any key: joining the input queue of the window that has the focus lets the foreground change through.
    // Only when that is refused does an Alt tap do it (the tap goes to the window that has the focus now).
    if (SetForegroundWindow(h) && GetForegroundWindow() == h) return true;
    IntPtr fg = GetForegroundWindow(); uint dummy; uint fgThread = GetWindowThreadProcessId(fg, out dummy); uint me = GetCurrentThreadId();
    if (fg != IntPtr.Zero && fgThread != me && AttachThreadInput(me, fgThread, true)) { SetForegroundWindow(h); AttachThreadInput(me, fgThread, false); if (GetForegroundWindow() == h) return true; }
    keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(0x12, 0, 2, UIntPtr.Zero);
    SetForegroundWindow(h);
    return GetForegroundWindow() == h;
  }
  public static void Chord(ushort[] vks) {
    INP[] a = new INP[vks.Length * 2];
    for (int i = 0; i < vks.Length; i++) {
      a[i].type = 1; a[i].u.ki.vk = vks[i]; a[i].u.ki.scan = (ushort)MapVirtualKey(vks[i], 0);
      int j = vks.Length * 2 - 1 - i;
      a[j].type = 1; a[j].u.ki.vk = vks[i]; a[j].u.ki.scan = a[i].u.ki.scan; a[j].u.ki.flags = 2;
    }
    SendInput((uint)a.Length, a, Marshal.SizeOf(typeof(INP)));
  }
}
'@
}

# Every real input below goes through Invoke-Input (lib/guard.ps1): on a person's PC the run first checks nobody else used the
# keyboard or the mouse, and the key or click goes out only while the foreground window / the window under the point is the app's.
function Get-InFront([int]$AppPid) {
  $null = Wait-Until { $script:Fronted = $false; Invoke-Input { $script:Fronted = [E2eInput]::Focus([uint32]$AppPid) }; $script:Fronted } 15 'the app window comes to the front'
}

# Brings the app's window to the front, then sends Ctrl+V as a person would.
function Send-CtrlV([int]$AppPid) {
  Get-InFront $AppPid
  Invoke-Input { Assert-InputGoesToApp $AppPid; [E2eInput]::Chord([uint16[]](0x11, 0x56)) }
}

# A real Escape press in the app window (the same key a person presses to close a dialog).
function Send-Escape([int]$AppPid) {
  Get-InFront $AppPid
  Invoke-Input { Assert-InputGoesToApp $AppPid; [E2eInput]::Chord([uint16[]](0x1B)) }
}

# Real pointer and key input on the app's window (the caller has put it in front). Coordinates are in the client area.
function Get-AppClient([int]$AppPid) { $r = [E2eInput]::ClientRect([uint32]$AppPid); if (-not $r) { throw 'no app window' }; [pscustomobject]@{ X = $r[0]; Y = $r[1]; W = $r[2]; H = $r[3] } }
function Send-Click([int]$AppPid, [double]$Fx, [double]$Fy) {
  $c = Get-AppClient $AppPid
  Send-ClickPx $AppPid ($c.W * $Fx) ($c.H * $Fy)
}
function Send-ClickPx([int]$AppPid, [double]$X, [double]$Y) {
  Get-InFront $AppPid
  $c = Get-AppClient $AppPid
  $pt = [pscustomobject]@{ X = [int]($c.X + $X); Y = [int]($c.Y + $Y) }
  Invoke-Input { Assert-InputGoesToApp $AppPid $pt; [E2eInput]::Click($pt.X, $pt.Y) }
}
function Send-Wheel([int]$AppPid, [int]$Notches) {
  Invoke-Input { Assert-InputGoesToApp $AppPid ([pscustomobject]@{ X = [E2eGuard]::Cursor()[0]; Y = [E2eGuard]::Cursor()[1] }); [E2eInput]::Wheel($Notches) }
}
# Ctrl + wheel over the picture at the pointer's place: zoom in (positive) or out, one tenth per notch.
function Send-CtrlWheel([int]$AppPid, [int]$Notches) {
  Get-InFront $AppPid
  Invoke-Input { Assert-InputGoesToApp $AppPid ([pscustomobject]@{ X = [E2eGuard]::Cursor()[0]; Y = [E2eGuard]::Cursor()[1] }); [E2eInput]::CtrlWheel($Notches, 40) }
}
# Moves the real pointer to a client pixel of the app window (no click).
function Move-PointerPx([int]$AppPid, [double]$X, [double]$Y) {
  Get-InFront $AppPid
  $c = Get-AppClient $AppPid
  $pt = [pscustomobject]@{ X = [int]($c.X + $X); Y = [int]($c.Y + $Y) }
  Invoke-Input { Assert-InputGoesToApp $AppPid $pt; [E2eInput]::MoveTo($pt.X, $pt.Y) }
}
function Send-Keys([int]$AppPid, [uint16[]]$Vks, [int]$GapMs = 15) {
  Get-InFront $AppPid
  foreach ($vk in $Vks) { Invoke-Input { Assert-InputGoesToApp $AppPid; [E2eInput]::Key($vk) }; Start-Sleep -Milliseconds $GapMs }
}
