#Requires -Version 7.0
<#
.SYNOPSIS
    Finds out whether program files hold the marker of the update test build (the host feature `update-test`).
.DESCRIPTION
    A release must not trust a test key or fetch from a loopback address. Give a folder of programs or a package
    ZIP. By default the check fails when any .exe or .dll holds the marker. With -ExpectMarker it fails when none
    does: package.yml uses that on the build made for the update end-to-end job, so the check is known to find it.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Path,
    [switch]$ExpectMarker
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$marker = 'BUBBLEPLAY_UPDATE_TEST_BUILD'
$root = (Resolve-Path -LiteralPath $Path).Path
$cleanup = $null
if (Test-Path -LiteralPath $root -PathType Leaf) {
    $cleanup = Join-Path ([IO.Path]::GetTempPath()) ("bp-marker-" + [guid]::NewGuid().ToString('N'))
    Expand-Archive -LiteralPath $root -DestinationPath $cleanup -Force
    $root = $cleanup
}
try {
    $files = @(Get-ChildItem -LiteralPath $root -Recurse -File | Where-Object { $_.Extension -in '.exe', '.dll' })
    if ($files.Count -eq 0) { throw "No programs found under $Path." }
    $hits = @()
    foreach ($file in $files) {
        $text = [Text.Encoding]::Latin1.GetString([IO.File]::ReadAllBytes($file.FullName))
        if ($text.Contains($marker)) { $hits += $file.Name }
    }
    if ($ExpectMarker) {
        if ($hits.Count -eq 0) { throw "The update test build was expected to hold the marker, and none of $($files.Count) programs does." }
        Write-Host "Test build marker found in: $($hits -join ', ')."
    }
    else {
        if ($hits.Count -gt 0) { throw "This is an update test build, not a release: $($hits -join ', ') hold the test marker." }
        Write-Host "No update test marker in $($files.Count) programs."
    }
}
finally { if ($cleanup) { Remove-Item -LiteralPath $cleanup -Recurse -Force -ErrorAction SilentlyContinue } }
