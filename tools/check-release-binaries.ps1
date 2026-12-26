#Requires -Version 7.0
<#
.SYNOPSIS
    Finds out whether a package holds the marker of a test build: the update test build (the host feature `update-test`)
    in a program, or the CI test hooks of the setup scripts and the elevation test variant in a script.
.DESCRIPTION
    A release must not trust a test key, fetch from a loopback address or ask for administrator rights in a test variant.
    Give a folder or a package ZIP. By default the check fails when any .exe, .dll or .ps1 holds a marker. With
    -ExpectMarker it fails when none does: package.yml uses that on the builds made for the update end-to-end job and
    for the negative control, so the check is known to find them.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Path,
    [switch]$ExpectMarker,
    # With -ExpectMarker: these markers must each be found (a build with the feature behind them).
    [string[]]$Require = @()
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# The update test build, the CI test hooks of the setup scripts (tools/ci-script-variant.ps1) and its elevation variant.
$markers = @('BUBBLEPLAY_UPDATE_TEST_BUILD', 'BUBBLEPLAY_SETUP_CI_ELEVATED_PARENT', 'BUBBLEPLAY_SETUP_CI_TAMPER', 'BUBBLEPLAY_SETUP_CI_SESSION', 'BUBBLEPLAY_SETUP_CI_WAIT', 'BUBBLEPLAY_SETUP_CI_REGISTRATION', 'BUBBLEPLAY_ELEVATION_TEST_VARIANT', 'BUBBLEPLAY_ADMIN_AGENT_ALLOW_DEV', 'BUBBLEPLAY_TEST_INPUT_FILE', 'BUBBLEPLAY_TEST_PIPE_SUFFIX')
$root = (Resolve-Path -LiteralPath $Path).Path
$cleanup = $null
if (Test-Path -LiteralPath $root -PathType Leaf) {
    $cleanup = Join-Path ([IO.Path]::GetTempPath()) ("bp-marker-" + [guid]::NewGuid().ToString('N'))
    Expand-Archive -LiteralPath $root -DestinationPath $cleanup -Force
    $root = $cleanup
}
try {
    $files = @(Get-ChildItem -LiteralPath $root -Recurse -File | Where-Object { $_.Extension -in '.exe', '.dll', '.ps1' })
    if ($files.Count -eq 0) { throw "No programs or scripts found under $Path." }
    $hits = @()
    foreach ($file in $files) {
        $text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($file.FullName))
        foreach ($marker in $markers) { if ($text.Contains($marker)) { $hits += $file.Name; break } }
    }
    if ($ExpectMarker) {
        if ($hits.Count -eq 0) { throw "A test build was expected to hold a marker, and none of $($files.Count) files does." }
        Write-Host "Test marker found in: $($hits -join ', ')."
        foreach ($name in $Require) {
            if (-not ($files | Where-Object { [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($_.FullName)).Contains($name) })) { throw "The marker $name was expected in a test build and was not found." }
            Write-Host "Required marker found: $name."
        }
    }
    else {
        if ($hits.Count -gt 0) { throw "This is a test build, not a release: $($hits -join ', ') hold a test marker." }
        Write-Host "No test marker in $($files.Count) programs and scripts."
    }
}
finally { if ($cleanup) { Remove-Item -LiteralPath $cleanup -Recurse -Force -ErrorAction SilentlyContinue } }
