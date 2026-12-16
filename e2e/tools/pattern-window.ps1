# A full-desktop window with a coded pattern, for the zoom click test: a grid of cells (the desktop's width / 16 px wide) with black lines between them,
# each cell one flat colour that says which cell it is (index = row * 16 + column, as three base-6 digits in R, G, B).
# The window is always on top, opaque and lets the mouse through, so the host captures the pattern (not the viewer) and the
# viewer window underneath still gets the clicks. It writes the ready file when it is shown and runs until it is killed.
param([Parameter(Mandatory)][string]$ReadyFile, [int]$Cell = 64)
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing, System.Drawing.Primitives, System.ComponentModel.Primitives, System.Windows.Forms.Primitives, System.Runtime, System.Collections, System.Drawing.Common, System.Runtime.InteropServices, System.Memory, System.Threading -TypeDefinition @'
using System; using System.Drawing; using System.Windows.Forms; using System.Runtime.InteropServices;
public class PatternForm : Form {
  [DllImport("user32.dll")] static extern bool SetLayeredWindowAttributes(IntPtr h, uint key, byte alpha, uint flags);
  public string Ready; public int Cell = 64;
  protected override CreateParams CreateParams { get { var p = base.CreateParams; p.ExStyle |= 0x80000 | 0x20 | 0x08000000 | 0x80; return p; } }
  protected override bool ShowWithoutActivation { get { return true; } }
  protected override void OnHandleCreated(EventArgs e) { base.OnHandleCreated(e); SetLayeredWindowAttributes(Handle, 0, 255, 2); }
  protected override void OnShown(EventArgs e) { base.OnShown(e); System.IO.File.WriteAllText(Ready, "ready"); }
  protected override void OnPaint(PaintEventArgs e) {
    var g = e.Graphics; int w = ClientSize.Width, h = ClientSize.Height;
    g.Clear(Color.Black);
    for (int cy = 0; cy * Cell < h; cy++) for (int cx = 0; cx * Cell < w; cx++) {
      int idx = cy * 16 + cx; int d0 = idx % 6, d1 = (idx / 6) % 6, d2 = idx / 36;
      using (var b = new SolidBrush(Color.FromArgb(80 + 28 * d0, 80 + 28 * d1, 80 + 28 * d2)))
        g.FillRectangle(b, cx * Cell + Cell / 24, cy * Cell + Cell / 24, Cell - 2 * (Cell / 24), Cell - 2 * (Cell / 24));
    }
  }
}
'@
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
[Windows.Forms.Application]::EnableVisualStyles()
$b = [Windows.Forms.SystemInformation]::VirtualScreen
$f = New-Object PatternForm
$f.Ready = $ReadyFile; $f.Cell = $Cell
$f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.TopMost = $true; $f.ShowInTaskbar = $false
$f.Bounds = New-Object Drawing.Rectangle($b.Left, $b.Top, $b.Width, $b.Height)
[Windows.Forms.Application]::Run($f)
