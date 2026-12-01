# Runs in the desktop session: puts a file on the clipboard like Explorer's Copy, so the host offers it
# to a connected viewer. Usage: copy-file.ps1 -Path <file>
param([Parameter(Mandatory)][string]$Path)
Add-Type -AssemblyName System.Windows.Forms
$list = New-Object System.Collections.Specialized.StringCollection
[void]$list.Add($Path)
[Windows.Forms.Clipboard]::SetFileDropList($list)
