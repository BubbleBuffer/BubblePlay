#Requires -Version 7.0
<#
.SYNOPSIS
    Picture of the real installer's first page (the Admin mode choice), taken on a disposable CI runner.
.DESCRIPTION
    Starts the installer with its window, waits for the wizard, saves the window as a PNG and stops that one
    process. Nothing is installed: the wizard is closed before the page is left. Runs only on a GitHub-hosted runner.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Installer, [Parameter(Mandatory)][string]$OutFile)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Runs only on a GitHub-hosted runner.' }
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
}
'@
$process = Start-Process -FilePath $Installer -PassThru
try {
    $deadline = [DateTime]::UtcNow.AddSeconds(60)
    $handle = [IntPtr]::Zero
    while ([DateTime]::UtcNow -lt $deadline -and $handle -eq [IntPtr]::Zero) {
        Start-Sleep -Milliseconds 500
        # The wizard is the installer's visible window ("Setup - BubblePlay"); the process may re-launch itself.
        $window = Get-Process | Where-Object { $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -like '*BubblePlay*' } | Select-Object -First 1
        if ($window) { $handle = $window.MainWindowHandle }
    }
    if ($handle -eq [IntPtr]::Zero) { throw 'The installer window did not appear.' }
    Add-Type -AssemblyName System.Windows.Forms
    function Save-Window([string]$Path) {
        $rect = New-Object Win+RECT
        [void][Win]::GetWindowRect($handle, [ref]$rect)
        $width = $rect.R - $rect.L; $height = $rect.B - $rect.T
        $bitmap = New-Object Drawing.Bitmap($width, $height)
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        $dc = $graphics.GetHdc()
        $ok = [Win]::PrintWindow($handle, $dc, 2)
        $graphics.ReleaseHdc($dc)
        if (-not $ok) { $graphics.CopyFromScreen($rect.L, $rect.T, 0, 0, $bitmap.Size) }
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Path) | Out-Null
        $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
        Write-Host "saved $Path ($width x $height)"
    }
    Start-Sleep -Seconds 2
    Save-Window $OutFile
    # The second page (the relay address) is behind Next; nothing is installed before the page after it.
    [void][Win]::SetForegroundWindow($handle)
    Start-Sleep -Milliseconds 500
    [Windows.Forms.SendKeys]::SendWait('%n')
    Start-Sleep -Seconds 2
    Save-Window ([IO.Path]::ChangeExtension($OutFile, $null).TrimEnd('.') + '-relay.png')
}
finally {
    foreach ($candidate in @(Get-Process | Where-Object { $_.MainWindowTitle -like '*BubblePlay*' -and $_.Path -and $_.Path -like '*BubblePlay-Setup*' }) + $process) {
        if ($candidate -and -not $candidate.HasExited) { Stop-Process -Id $candidate.Id -Force -ErrorAction SilentlyContinue }
    }
}
