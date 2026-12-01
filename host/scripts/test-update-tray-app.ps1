#Requires -Version 5.1
<#
.SYNOPSIS
    Inspect optional app payload selection and fixed machine update boundaries.
.DESCRIPTION
    Imports only source function ASTs. Uses synthetic temporary files, never
    launches an app, elevates, or writes into the real Program Files install.
#>
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$setup = Join-Path $PSScriptRoot 'setup-tray.ps1'
$tokens = $null; $errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($setup, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw 'Setup has syntax errors.' }
foreach ($name in @('Assert-NoReparse', 'Get-SafeTreeFiles', 'Remove-SafeTree', 'Test-AppPayloadPath', 'Get-PackageSources', 'Install-MachineFiles', 'Get-Sha256', 'Get-Sha256OrNull', 'ConvertTo-Hex', 'Test-SamePath')) {
    $node = $ast.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true)
    if (-not $node) { throw "Missing tested function $name." }
    Invoke-Expression $node.Extent.Text
}
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw $Message } }
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$fixture = Join-Path $tempRoot ('bubbleplay-app-test-' + [Guid]::NewGuid().ToString('N'))
$AppDir = Join-Path $fixture 'Release'
$AppOnly = $true
$SourceDir = $AppDir
# Get-PackageSources skips the base package for AppOnly; it must not require
# host binaries or source scripts to accompany an independently selected app.
$UserBinaries = @(); $UserScripts = @()
try {
    [void][IO.Directory]::CreateDirectory((Join-Path $AppDir 'data\flutter_assets'))
    $expected = @('bubbleplay_app.exe', 'flutter_windows.dll', 'bubbleplay_app_core.dll', 'data\app.so', 'data\flutter_assets\AssetManifest.bin')
    foreach ($name in $expected) { [IO.File]::WriteAllText((Join-Path $AppDir $name), 'synthetic runtime bytes; never execute') }
    foreach ($name in @('host.json', '.env', 'private.txt', 'symbols.pdb', 'probe.exe', 'setup-tray.ps1', 'bubbleplay_tray.exe')) { [IO.File]::WriteAllText((Join-Path $AppDir $name), 'not app payload') }
    $selected = Get-PackageSources
    Assert ($selected.Count -eq $expected.Count) 'App selection includes only runtime files.'
    foreach ($name in $expected) { Assert ($selected.ContainsKey($name)) "App runtime file is selected: $name" }
    foreach ($name in @('..\other.dll', 'C:\other.dll', 'data\..\host.json', 'data\file:stream', 'data\\bad', 'agent\helper.exe', 'previous\host.exe', 'host.json', 'setup-tray.ps1')) {
        Assert (-not (Test-AppPayloadPath $name)) "Unsafe/reserved app path is refused: $name"
    }
    foreach ($scriptName in @('update-tray.ps1', 'setup-tray.ps1')) {
        $rejected = $false
        try { & (Join-Path $PSScriptRoot $scriptName) -AppOnly -AppDir $AppDir -InstallDir (Join-Path $fixture 'Install') -WhatIf }
        catch { if ($_.Exception.Message -notlike '*InstallDir must*') { throw }; $rejected = $true }
        Assert $rejected 'Public updater/setup must refuse a writable install root before UAC.'
        Assert (-not (Test-Path -LiteralPath (Join-Path $fixture 'Install'))) 'A rejected install root was not created.'
    }

    # A failed update must restore the previous installation, never leave a half-copied one. The
    # permission steps are stubbed; the third move (the second file's swap) fails.
    function Assert-FixedInstallPath { }
    function Assert-ProtectedFiles { }
    function Get-UnsafeAclFindings { return , @() }
    function Reset-ToInheritedAcl { param($Path) }
    $UserBinaries = @(); $UserScripts = @(); $AppOnly = $false
    $ProgramFilesRoot = $fixture
    $MachineDir = Join-Path $fixture 'machine'
    function Invoke-Install {
        [CmdletBinding(SupportsShouldProcess = $true)]
        param([hashtable]$Sources)
        Install-MachineFiles $Sources
    }
    $names = 'one.bin', 'two.bin', 'three.bin'
    $old = @{}; $new = @{}
    foreach ($name in $names) { $old[$name] = Join-Path $fixture "old-$name"; $new[$name] = Join-Path $fixture "new-$name" }
    foreach ($name in $names) { [IO.File]::WriteAllText($old[$name], "old $name"); [IO.File]::WriteAllText($new[$name], "new $name") }
    Invoke-Install $old -Confirm:$false
    $moves = 0
    function Move-Item { param($LiteralPath, $Destination, [switch]$Force) $script:moves++; if ($script:moves -eq 3) { throw 'injected failure' }; Microsoft.PowerShell.Management\Move-Item @PSBoundParameters }
    $failure = $null
    try { Invoke-Install $new -Confirm:$false } catch { $failure = $_.Exception.Message }
    Remove-Item Function:\Move-Item
    Assert ($failure -like '*previous installation was restored*') 'A failed update says it was restored.'
    foreach ($name in $names) { Assert ([IO.File]::ReadAllText((Join-Path $MachineDir $name)) -eq "old $name") "Failed update left the previous $name in place." }
    Assert (@(Get-ChildItem -LiteralPath $MachineDir -Force | Where-Object Name -like '.*.tmp').Count -eq 0) 'Failed update left no staged or backup files.'
    Invoke-Install $new -Confirm:$false
    foreach ($name in $names) { Assert ([IO.File]::ReadAllText((Join-Path $MachineDir $name)) -eq "new $name") "Retried update installed $name." }
}
finally {
    $absolute = [IO.Path]::GetFullPath($fixture)
    if (-not $absolute.StartsWith($tempRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Fixture cleanup escaped the temporary directory.' }
    if (Test-Path -LiteralPath $fixture) { Remove-SafeTree $fixture }
}
Write-Output 'App payload and protected update boundary checks passed; no apps, installer elevation or machine writes.'
