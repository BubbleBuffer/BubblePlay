#Requires -Version 7.0
<#
.SYNOPSIS
    Makes the CI copy of the setup scripts that the installer and update scenarios run on a GitHub-hosted runner.
.DESCRIPTION
    The scripts that ship hold no test hooks. A hosted runner's account is an elevated administrator and the scenarios
    need an unelevated parent and a staged file that is changed after staging, so this tool copies host/scripts and
    inserts those hooks. Every insertion is anchored on an exact line; if an anchor is missing or matches an unexpected
    number of times, the build fails. Nothing is replaced or removed: the tool checks that the difference to the shipped
    scripts holds added lines only, and prints it. With -ElevationRequest the per-user script also asks for
    administrator rights once (the negative control). The output is for CI packages only, never for a release:
    tools/check-release-binaries.ps1 refuses the hook names in a release package.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Out,
    [switch]$ElevationRequest
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$source = Join-Path $PSScriptRoot '..\host\scripts' | Resolve-Path | Select-Object -ExpandProperty Path
if (Test-Path -LiteralPath $Out) { Remove-Item -LiteralPath $Out -Recurse -Force }
Copy-Item -LiteralPath $source -Destination $Out -Recurse

# Reads and writes a script the way it was: with or without the byte order mark.
function Test-Bom([string]$Path) { $b = [IO.File]::ReadAllBytes($Path); $b.Length -ge 3 -and $b[0] -eq 0xEF -and $b[1] -eq 0xBB -and $b[2] -eq 0xBF }

function Add-After([string]$Name, [string]$Anchor, [string[]]$Lines, [int]$Expected = 1) {
    $file = Join-Path $Out $Name
    $bom = Test-Bom $file
    $text = [IO.File]::ReadAllText($file)
    $nl = if ($text.Contains("`r`n")) { "`r`n" } else { "`n" }
    $regex = [regex]::new($Anchor, [Text.RegularExpressions.RegexOptions]::Multiline)
    $found = $regex.Matches($text).Count
    if ($found -ne $Expected) { throw "$Name`: the anchor matched $found times, expected $Expected. The hook was not inserted." }
    $insert = ($Lines -join $nl) + $nl
    $text = $regex.Replace($text, { param($m) $m.Value + $insert })
    [IO.File]::WriteAllText($file, $text, [Text.UTF8Encoding]::new($bom))
}

$unelevated = '$IsElevated = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)'
$isElevatedAnchor = '^' + [regex]::Escape($unelevated) + '\r?\n'
$parentHook = 'if ($env:BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT -eq ''1'' -and -not $MachinePhase) { $IsElevated = $false }  # CI test hook: a hosted runner has no unelevated session'
Add-After 'setup-tray.ps1' $isElevatedAnchor @($parentHook)
Add-After 'uninstall-tray.ps1' $isElevatedAnchor @($parentHook) 2
Add-After 'setup-tray.ps1' '^ +\$stage = New-StagedPackage \$Sources \$PSScriptRoot \$ExpectedManifestSha256\r?\n' @('            Invoke-CiStageTamper $stage.Dir  # CI test hook')
Add-After 'setup-peruser.ps1' '^ +\$stage = New-StagedPackage \$Sources \$PSScriptRoot \$ExpectedManifestSha256\r?\n +\$placed = \$false\r?\n +try \{\r?\n' @('        Invoke-CiStageTamper $stage.Dir  # CI test hook')
# A session that starts while the administrator prompt of the switch to the per-user layout is open.
Add-After 'setup-peruser.ps1' '^    \$sessionMessage = .*\r?\n' @('    if ($env:BUBBLEPLAY_SETUP_CI_SESSION -eq ''1'') { $script:ciSession = [Threading.Mutex]::new($false, ''Local\BubblePlay.App.ViewerSession'') }  # CI test hook: the session starts while the prompt is open')
# A shorter limit for the wait on a session. A file, because the administrator phase does not take over the caller's environment.
Add-After 'setup-package.ps1' '^    \$quietSeconds = 15; \$limitSeconds = 1800\r?\n' @('    $ciLimit = Join-Path $env:ProgramData ''BUBBLEPLAY_SETUP_CI_WAIT.txt''; if (Test-Path -LiteralPath $ciLimit) { $limitSeconds = [int](Get-Content -LiteralPath $ciLimit -Raw) }  # CI test hook')
# A registration that fails near its end, for the versions listed in a file; a file for the same reason.
Add-After 'setup-tray.ps1' '^    if \(-not \$AgentOnly\) \{ Register-LogonTask \}\r?\n' @('    $ciFail = Join-Path $env:ProgramData ''BUBBLEPLAY_SETUP_CI_REGISTRATION.txt''; if ((Test-Path -LiteralPath $ciFail) -and @(Get-Content -LiteralPath $ciFail) -contains (Get-Content -LiteralPath (Join-Path $MachineDir ''release-manifest.json'') -Raw | ConvertFrom-Json).version) { throw ''CI: the registration fails'' }  # CI test hook')
# The tamper function: the installer test changes one staged file between the copy and the prompt, to prove the check
# refuses it. A script is swapped for one that writes a marker file first (so "refused" differs from "ran elevated");
# any other file gets a changed tail.
$stagePath = Join-Path $Out 'setup-stage.ps1'
$stageBom = Test-Bom $stagePath
$stageText = [IO.File]::ReadAllText($stagePath)
if ($stageText -notmatch '(?m)^function Start-ElevatedStagedSetup' -or $stageText -notmatch '\n$') { throw 'setup-stage.ps1: the anchor (the end of the file, after Start-ElevatedStagedSetup) was not found. The hook was not inserted.' }
$nl = if ($stageText.Contains("`r`n")) { "`r`n" } else { "`n" }
$tamper = @'

# CI test hook: change a staged file after staging (BUBBLEPLAY_SETUP_CI_TAMPER).
function Invoke-CiStageTamper([string]$Stage) {
    $spec = $env:BUBBLEPLAY_SETUP_CI_TAMPER
    if (-not $spec) { return }
    foreach ($relative in $spec.Split(';')) {
        $path = Join-Path $Stage $relative
        if ($relative -like '*.ps1') {
            $marker = Join-Path $env:ProgramData 'BubblePlay-ci-tamper-marker.txt'
            Set-Content -LiteralPath $path -Value "Set-Content -LiteralPath '$marker' -Value 'a swapped script ran'`nexit 0"
        }
        else { Add-Content -LiteralPath $path -Value "`n# changed after staging" }
    }
}
'@
[IO.File]::WriteAllText($stagePath, $stageText + ($tamper -replace "`r?`n", $nl) + $nl, [Text.UTF8Encoding]::new($stageBom))

if ($ElevationRequest) {
    Add-After 'setup-peruser.ps1' '^function Invoke-UserModeSetup \{\r?\n' @(
        '    # BUBBLEPLAY_ELEVATION_TEST_VARIANT: CI negative control, asks for administrator rights.',
        '    [void](Start-ElevatedPowerShell @(''-NoProfile'', ''-Command'', ''exit 0'') ''CI control'')  # the same shared request the real setup uses')
}

# What the scenarios run against, as a difference to the shipped scripts. Added lines only.
$stat = @(& git -c core.safecrlf=false diff --no-index --numstat -- $source $Out 2>$null)
$deleted = @($stat | Where-Object { ($_ -split "`t")[1] -ne '0' })
if ($deleted.Count) { throw "The CI copy removes or changes shipped lines: $($deleted -join '; ')" }
& git -c core.safecrlf=false diff --no-index --unified=0 --ignore-cr-at-eol -- $source $Out 2>$null | Where-Object { $_ -match '^(\+|-|diff --git)' -and $_ -notmatch '^(\+\+\+|---)' }
Write-Host "CI copy of the setup scripts: $($stat.Count) files changed, added lines only."
$global:LASTEXITCODE = 0  # git diff --no-index exits 1 when the files differ, which is the point here
