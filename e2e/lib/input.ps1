# Real keyboard input for the app window: Windows SendInput, the same call a person's keyboard ends in.
# (bb key cannot send chords in a profile build: Flutter's key names are stripped there.)
if (-not ('E2eInput' -as [type])) {
  Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class E2eInput {
  [StructLayout(LayoutKind.Sequential)] struct KI { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] struct IU { [FieldOffset(0)] public KI ki; [FieldOffset(0)] public long pad1; [FieldOffset(8)] public long pad2; [FieldOffset(16)] public long pad3; [FieldOffset(24)] public long pad4; }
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
  public static IntPtr WindowOf(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid && IsWindowVisible(h)) { found = h; return false; } return true; }, IntPtr.Zero);
    return found;
  }
  public static bool Focus(uint pid) {
    IntPtr h = WindowOf(pid); if (h == IntPtr.Zero) return false;
    ShowWindow(h, 9);
    keybd_event(0x12, 0, 0, UIntPtr.Zero); keybd_event(0x12, 0, 2, UIntPtr.Zero); // Alt lets the foreground change through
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

# Brings the app's window to the front, then sends Ctrl+V as a person would.
function Send-CtrlV([int]$AppPid) {
  $ok = Wait-Until { [E2eInput]::Focus([uint32]$AppPid) } 15 'the app window comes to the front'
  [E2eInput]::Chord([uint16[]](0x11, 0x56))
}

# A real Escape press in the app window (the same key a person presses to close a dialog).
function Send-Escape([int]$AppPid) {
  $null = Wait-Until { [E2eInput]::Focus([uint32]$AppPid) } 15 'the app window comes to the front'
  [E2eInput]::Chord([uint16[]](0x1B))
}
