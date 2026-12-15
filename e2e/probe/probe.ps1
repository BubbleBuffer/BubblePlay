$ErrorActionPreference = 'Continue'
function Say($t) { Write-Host "`n=== $t ===" }
Say 'os'
(Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, OSArchitecture | Format-List | Out-String).Trim()
Say 'session'
"user: $(whoami)  session id: $([Diagnostics.Process]::GetCurrentProcess().SessionId)"
query session 2>&1 | Out-String
Say 'video controllers'
Get-CimInstance Win32_VideoController | Select-Object Name, VideoProcessor, AdapterRAM, CurrentHorizontalResolution, CurrentVerticalResolution, Status | Format-List | Out-String
Say 'media foundation files'
foreach ($f in 'mfplat.dll','mfreadwrite.dll','mfh264enc.dll','msmpeg2vdec.dll','mf.dll','d3d11.dll','dxgi.dll') { "{0,-18} {1}" -f $f, (Test-Path "$env:windir\System32\$f") }
try { Get-WindowsFeature -Name Server-Media-Foundation, Desktop-Experience | Format-Table Name, InstallState | Out-String } catch { "Get-WindowsFeature: $_" }
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;
public static class P {
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern IntPtr OpenInputDesktop(uint f, bool inh, uint acc);
  [DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetThreadDesktop(uint tid);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern bool GetUserObjectInformation(IntPtr h, int idx, StringBuilder b, int len, out int need);
  [DllImport("user32.dll")] public static extern uint SendInput(uint n, INPUT[] i, int size);
  [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int x, y; }
  [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit)] public struct U { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
  [StructLayout(LayoutKind.Sequential)] public struct INPUT { public uint type; public U u; }
  public static string DesktopName(IntPtr h) { var b = new StringBuilder(256); int n; GetUserObjectInformation(h, 2, b, 512, out n); return b.ToString(); }
  public static void Key(ushort scan, bool up) {
    var i = new INPUT[1]; i[0].type = 1; i[0].u.ki.scan = scan; i[0].u.ki.flags = (uint)(0x8 | (up ? 0x2 : 0));
    uint r = SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
    if (r != 1) throw new Exception("SendInput returned " + r + " err " + Marshal.GetLastWin32Error());
  }
  public static void Wheel(int d) {
    var i = new INPUT[1]; i[0].type = 0; i[0].u.mi.flags = 0x800; i[0].u.mi.data = (uint)d;
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static void Click(bool up) {
    var i = new INPUT[1]; i[0].type = 0; i[0].u.mi.flags = (uint)(up ? 0x4 : 0x2);
    SendInput(1, i, Marshal.SizeOf(typeof(INPUT)));
  }
  public static string Run() {
    var log = new List<string>();
    var form = new Form { Width = 400, Height = 300, StartPosition = FormStartPosition.Manual, Left = 100, Top = 100, TopMost = true };
    var keys = new List<string>();
    form.KeyPreview = true;
    form.KeyDown += (s, e) => keys.Add("down:" + e.KeyCode);
    int wheel = 0, clicks = 0; var clickAt = "";
    form.MouseWheel += (s, e) => wheel += e.Delta;
    form.MouseDown += (s, e) => { clicks++; clickAt = e.X + "," + e.Y; };
    form.Shown += (s, e) => form.Activate();
    var t = new Thread(() => Application.Run(form)); t.SetApartmentState(ApartmentState.STA); t.Start();
    Thread.Sleep(1500);
    log.Add("foreground is form: " + (GetForegroundWindow() == form.Handle));
    Key(0x1E, false); Key(0x1E, true); Thread.Sleep(100);
    Key(0x30, false); Key(0x30, true); Thread.Sleep(200);
    SetCursorPos(250, 200); Thread.Sleep(100);
    POINT p; GetCursorPos(out p);
    log.Add("cursor after SetCursorPos(250,200): " + p.x + "," + p.y);
    Click(false); Click(true); Thread.Sleep(100); Wheel(120); Wheel(120); Thread.Sleep(300);
    log.Add("keys: " + string.Join(" ", keys));
    log.Add("clicks: " + clicks + " at " + clickAt + " (form client origin is at 100,100 plus chrome)");
    log.Add("wheel delta total: " + wheel);
    form.Invoke((MethodInvoker)(() => form.Close()));
    return string.Join("\n", log);
  }
}
'@ -ReferencedAssemblies System.Windows.Forms, System.Drawing
Say 'desktop and screens'
$h = [P]::GetThreadDesktop([P]::GetCurrentThreadId())
"thread desktop: $([P]::DesktopName($h))"
$in = [P]::OpenInputDesktop(0, $false, 0x1)
"OpenInputDesktop: $(if ($in -eq [IntPtr]::Zero) { 'FAILED ' + [Runtime.InteropServices.Marshal]::GetLastWin32Error() } else { 'ok, ' + [P]::DesktopName($in) })"
"metrics: primary $([P]::GetSystemMetrics(0))x$([P]::GetSystemMetrics(1)), virtual $([P]::GetSystemMetrics(78))x$([P]::GetSystemMetrics(79)), monitors $([P]::GetSystemMetrics(80))"
Add-Type -AssemblyName System.Windows.Forms
[Windows.Forms.Screen]::AllScreens | ForEach-Object { "screen $($_.DeviceName) $($_.Bounds) primary=$($_.Primary)" }
Say 'SendInput into a window of this session'
[P]::Run()
Say 'GDI screen grab'
Add-Type -AssemblyName System.Drawing
try {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
  $g = [Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
  New-Item -ItemType Directory -Force probe-out | Out-Null
  $bmp.Save("probe-out/screen.png"); "saved $($b.Width)x$($b.Height)"
} catch { "GDI grab failed: $_" }
Say 'installed BubblePlay'
Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall' -ErrorAction SilentlyContinue | Get-ItemProperty | Where-Object DisplayName -like '*Bubble*' | Select-Object DisplayName
Say 'tools'
foreach ($t in 'cargo','rustc','flutter','dart','node','git') { "{0,-8} {1}" -f $t, ((Get-Command $t -ErrorAction SilentlyContinue).Source) }
