#Requires -Version 7.0
<#
.SYNOPSIS
    The setup and uninstall scripts decide whether they run elevated from the process token alone.
.DESCRIPTION
    Run it from an elevated session (a GitHub-hosted runner's account is one). It starts the plain scripts with
    -WhatIf, once with a clean environment and once with the CI test variables set, and the two outcomes must be the
    same: an elevated start is refused. The uninstaller's refusal text is checked as well. Nothing is installed.
    Against scripts that let such variables change the elevated check, this fails.
#>
[CmdletBinding()]
param([string]$ScriptDir = (Join-Path $PSScriptRoot '..\..\host\scripts'))
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
if (-not ([Security.Principal.WindowsPrincipal]$identity).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'This test needs an elevated session (it checks what an elevated start does).'
}
$ScriptDir = (Resolve-Path -LiteralPath $ScriptDir).Path
$powershell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$names = 'GITHUB_ACTIONS', 'RUNNER_ENVIRONMENT', 'BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT', 'BUBBLEPLAY_SETUP_CI_TAMPER', 'BUBBLEPLAY_SETUP_CI_SESSION'

function Invoke-Script([string]$Script, [hashtable]$Env) {
    $saved = @{}
    foreach ($n in $names) { $saved[$n] = [Environment]::GetEnvironmentVariable($n) }
    try {
        foreach ($n in $names) { [Environment]::SetEnvironmentVariable($n, $Env[$n]) }
        $output = & $powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $ScriptDir $Script) -WhatIf 2>&1 | Out-String
        return [pscustomobject]@{ Code = $LASTEXITCODE; Text = (($output -replace '[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}', '#' -replace '\d+', '#' -replace '\s+', ' ').Trim()) }
    }
    finally { foreach ($n in $names) { [Environment]::SetEnvironmentVariable($n, $saved[$n]) } }
}

$clean = @{}
$withHooks = @{ GITHUB_ACTIONS = 'true'; RUNNER_ENVIRONMENT = 'github-hosted'; BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT = '1'; BUBBLEPLAY_SETUP_CI_TAMPER = 'setup-tray.ps1'; BUBBLEPLAY_SETUP_CI_SESSION = '1' }
foreach ($script in 'uninstall-tray.ps1', 'setup-tray.ps1') {
    $a = Invoke-Script $script $clean
    $b = Invoke-Script $script $withHooks
    Write-Host "$script`: clean exit $($a.Code), with the CI variables exit $($b.Code)"
    if ($script -eq 'uninstall-tray.ps1' -and $a.Code -eq 0) { throw "$script ran from an elevated session without the variables: the elevated start is not refused." }
    if ($a.Code -ne $b.Code -or $a.Text -ne $b.Text) {
        throw "$script behaves differently with the CI variables set (exit $($a.Code) vs $($b.Code)): an environment variable changes the elevated check.`n  clean: $($a.Text)`n  with:  $($b.Text)"
    }
}
$u = Invoke-Script 'uninstall-tray.ps1' $withHooks
if ($u.Text -notmatch 'normal desktop PowerShell') { throw "The uninstaller did not refuse the elevated start with the CI variables set: $($u.Text)" }
Write-Host 'An elevated start behaves the same with and without the CI variables, and is refused.'
exit 0
