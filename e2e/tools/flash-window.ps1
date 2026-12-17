# A full-desktop window that changes its flat colour every IntervalMs and logs when it did (QueryPerformanceCounter ticks, the same
# clock in every process of the machine), for the delay test (suites/latency.ps1): the viewer's picture of this PC shows the colour a
# little later, and that time is read from the viewer window's own pixels. The window is always on top, opaque and lets the mouse
# through, so the host captures it. It writes the ready file when it is shown, flips Count times (the first flip 1.5 s after it is
# shown) and writes the log (one line per flip: index, colour index, ticks) and the file `<log>.done` when it ends.
param([Parameter(Mandatory)][string]$ReadyFile, [Parameter(Mandatory)][string]$LogFile, [int]$Count = 60, [int]$IntervalMs = 400)
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing, System.Drawing.Primitives, System.ComponentModel.Primitives, System.Windows.Forms.Primitives, System.Runtime, System.Collections, System.Drawing.Common, System.Runtime.InteropServices, System.Memory, System.Threading -TypeDefinition @'
using System; using System.Drawing; using System.Windows.Forms; using System.Runtime.InteropServices; using System.Diagnostics; using System.Collections.Generic;
public class FlashForm : Form {
  [DllImport("user32.dll")] static extern bool SetLayeredWindowAttributes(IntPtr h, uint key, byte alpha, uint flags);
  public string Ready, Log; public int Count = 60, Interval = 400; int n = 0; Timer t; List<string> lines = new List<string>();
  static readonly Color[] Palette = { Color.FromArgb(230, 30, 30), Color.FromArgb(30, 200, 30), Color.FromArgb(30, 30, 230), Color.FromArgb(230, 220, 30) };
  protected override CreateParams CreateParams { get { var p = base.CreateParams; p.ExStyle |= 0x80000 | 0x20 | 0x08000000 | 0x80; return p; } }
  protected override bool ShowWithoutActivation { get { return true; } }
  protected override void OnHandleCreated(EventArgs e) { base.OnHandleCreated(e); SetLayeredWindowAttributes(Handle, 0, 255, 2); }
  protected override void OnShown(EventArgs e) {
    base.OnShown(e); BackColor = Color.Black; System.IO.File.WriteAllText(Ready, "ready");
    t = new Timer(); t.Interval = 1500; t.Tick += Step; t.Start();
  }
  void Step(object s, EventArgs e) {
    t.Interval = Interval;
    if (n >= Count) { t.Stop(); System.IO.File.WriteAllLines(Log, lines); System.IO.File.WriteAllText(Log + ".done", "done"); Application.Exit(); return; }
    int c = n % Palette.Length;
    BackColor = Palette[c]; Refresh();
    lines.Add(n + " " + c + " " + Stopwatch.GetTimestamp());
    n++;
  }
}
'@
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
[Windows.Forms.Application]::EnableVisualStyles()
$b = [Windows.Forms.SystemInformation]::VirtualScreen
$f = New-Object FlashForm
$f.Ready = $ReadyFile; $f.Log = $LogFile; $f.Count = $Count; $f.Interval = $IntervalMs
$f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.TopMost = $true; $f.ShowInTaskbar = $false
$f.Bounds = New-Object Drawing.Rectangle($b.Left, $b.Top, $b.Width, $b.Height)
[Windows.Forms.Application]::Run($f)
