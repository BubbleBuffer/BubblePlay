# The runner's desktop size. Hosted Windows runners have one virtual monitor; its size can be changed with the same call the
# Display settings use. Read back the real size afterwards: a size the driver does not offer is refused.
if (-not ('E2eDisplay' -as [type])) {
  Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class E2eDisplay {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Ansi)]
  struct DEVMODE {
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
    public ushort dmSpecVersion, dmDriverVersion, dmSize, dmDriverExtra;
    public uint dmFields; public int dmPositionX, dmPositionY; public uint dmDisplayOrientation, dmDisplayFixedOutput;
    public short dmColor, dmDuplex, dmYResolution, dmTTOption, dmCollate;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
    public ushort dmLogPixels; public uint dmBitsPerPel, dmPelsWidth, dmPelsHeight, dmDisplayFlags, dmDisplayFrequency;
    public uint dmICMMethod, dmICMIntent, dmMediaType, dmDitherType, dmReserved1, dmReserved2, dmPanningWidth, dmPanningHeight;
  }
  [DllImport("user32.dll", CharSet = CharSet.Ansi)] static extern bool EnumDisplaySettings(string dev, int mode, ref DEVMODE dm);
  [DllImport("user32.dll", CharSet = CharSet.Ansi)] static extern int ChangeDisplaySettings(ref DEVMODE dm, uint flags);
  static DEVMODE New() { var d = new DEVMODE(); d.dmSize = (ushort)Marshal.SizeOf(typeof(DEVMODE)); return d; }
  // The sizes the display offers, "WxH".
  public static string[] Modes() {
    var seen = new List<string>(); var d = New();
    for (int i = 0; EnumDisplaySettings(null, i, ref d); i++) { string s = d.dmPelsWidth + "x" + d.dmPelsHeight; if (!seen.Contains(s)) seen.Add(s); }
    return seen.ToArray();
  }
  // 0 means the size was set (DISP_CHANGE_SUCCESSFUL).
  public static int Set(uint w, uint h) {
    var d = New(); EnumDisplaySettings(null, -1, ref d);
    d.dmPelsWidth = w; d.dmPelsHeight = h; d.dmFields = 0x80000 | 0x100000;
    return ChangeDisplaySettings(ref d, 0);
  }
}
'@
}
# Sets the desktop to $Width x $Height if the display offers it. Returns the size the desktop really has afterwards.
function Set-DesktopSize([int]$Width, [int]$Height) {
  Add-Type -AssemblyName System.Windows.Forms
  $offered = [E2eDisplay]::Modes()
  Write-Info ("display modes offered: " + ($offered -join ' '))
  if ($offered -contains "${Width}x${Height}") {
    $code = [E2eDisplay]::Set([uint32]$Width, [uint32]$Height)
    Write-Info "set the desktop to ${Width}x${Height}: code $code"
    Start-Sleep -Seconds 2
  } else { Write-Info "the display does not offer ${Width}x${Height}" }
  $b = [Windows.Forms.SystemInformation]::VirtualScreen
  Write-Info ("the desktop is {0}x{1}" -f $b.Width, $b.Height)
  [pscustomobject]@{ W = $b.Width; H = $b.Height }
}

# The desktop's size as it is, no change (the run on a person's PC never changes display settings).
function Get-DesktopSize {
  Add-Type -AssemblyName System.Windows.Forms
  $b = [Windows.Forms.SystemInformation]::VirtualScreen
  Write-Info ("the desktop is {0}x{1} (not changed)" -f $b.Width, $b.Height)
  [pscustomobject]@{ W = $b.Width; H = $b.Height }
}
