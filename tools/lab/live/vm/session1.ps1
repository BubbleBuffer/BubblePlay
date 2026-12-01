# Usage: session1.ps1 -Script <path> [-Wait]   Runs a script in the logged-on desktop session (session 1)
# through a temporary Interactive scheduled task, since an SSH logon is in session 0.
param([Parameter(Mandatory)][string]$Script, [string]$ScriptArgs = "", [string]$Name = "bp-lab-task", [switch]$Wait)
$ErrorActionPreference = 'Stop'
Unregister-ScheduledTask -TaskName $Name -Confirm:$false -ErrorAction SilentlyContinue
$action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -ExecutionPolicy Bypass -File `"$Script`" $ScriptArgs"
$principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries
Register-ScheduledTask -TaskName $Name -Action $action -Principal $principal -Settings $settings | Out-Null
Start-ScheduledTask -TaskName $Name
if ($Wait) {
    do { Start-Sleep -Seconds 1 } while ((Get-ScheduledTask -TaskName $Name).State -eq 'Running')
    Unregister-ScheduledTask -TaskName $Name -Confirm:$false
}
