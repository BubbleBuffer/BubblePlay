#Requires -Version 7.0
<#
.SYNOPSIS
    Builds BubblePlay-Setup-<version>.exe (Inno Setup 6) around a release ZIP made by tools/package-release.ps1.
.DESCRIPTION
    The installer carries the ZIP as its payload and runs the same setup scripts the ZIP holds, so there is one
    install logic. The version defaults to the repository's VERSION file.
    Authenticode hook: the project has no code-signing certificate yet. When the environment variable
    BUBBLEPLAY_AUTHENTICODE_COMMAND is set, it is run through pwsh with the installer path in $env:INSTALLER_PATH
    after the build (for example a signtool call), and the build fails if it fails. Unset, the installer is unsigned
    and Windows SmartScreen warns on first run (see docs/installing.md).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PackageZip,
    [string]$Version,
    [Parameter(Mandatory)][string]$OutputDir,
    [string]$InnoCompiler
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
if (-not $Version) { $Version = (Get-Content -LiteralPath (Join-Path $repo 'VERSION') -Raw).Trim() }
if ($Version -notmatch '^(?<core>(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*))(-[0-9A-Za-z.-]+)?$') { throw "Version is not a semantic version: $Version" }
$numeric = "$($Matches.core).0"
$zip = (Resolve-Path -LiteralPath $PackageZip).Path
$expectedName = "BubblePlay-$Version-windows-x64.zip"
if ((Split-Path -Leaf $zip) -ne $expectedName) { throw "Payload must be $expectedName (got $(Split-Path -Leaf $zip))." }
if (-not $InnoCompiler) {
    $InnoCompiler = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
        Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
}
if (-not $InnoCompiler -or -not (Test-Path -LiteralPath $InnoCompiler)) { throw 'Inno Setup 6 (ISCC.exe) was not found.' }
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
$out = (Resolve-Path -LiteralPath $OutputDir).Path
& $InnoCompiler "/DAppVersion=$Version" "/DNumericVersion=$numeric" "/DPayloadZip=$zip" `
    "/DRelayCheck=$(Join-Path $repo 'host\scripts\setup-relay.ps1')" "/DOutputDir=$out" /Qp (Join-Path $repo 'tools\installer\BubblePlay.iss')
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE." }
$installer = Join-Path $out "BubblePlay-Setup-$Version.exe"
if (-not (Test-Path -LiteralPath $installer)) { throw "Expected installer was not produced: $installer" }
if ($env:BUBBLEPLAY_AUTHENTICODE_COMMAND) {
    $env:INSTALLER_PATH = $installer
    pwsh -NoProfile -Command $env:BUBBLEPLAY_AUTHENTICODE_COMMAND
    if ($LASTEXITCODE -ne 0) { throw 'The Authenticode command failed.' }
}
Get-Item -LiteralPath $installer
