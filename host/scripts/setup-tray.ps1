#Requires -Version 5.1
<#
.SYNOPSIS
    Install BubblePlay program files in Program Files with one UAC prompt.
.DESCRIPTION
    Run from a normal desktop PowerShell. The selected package is the initial
    trust root. Its elevated bootstrap copies/verifies all program files into
    Program Files\BubblePlay with inherited Program Files ACLs, then executes
    only the protected setup copy to register helpers, tasks and machine policy.
    The admin agent and secure helper run from the protected agent subdirectory.

    The unelevated parent owns HKCU, shortcuts, autostart, DPAPI host.json,
    tray.json and receipts under LOCALAPPDATA\BubblePlay. It verifies protected
    replacement files before deleting the legacy LOCALAPPDATA\Programs\BubblePlay
    program tree. Existing user data is retained. Unreadable legacy service
    credentials require explicit -WorkerUrl and -Token; elevation never reads
    or writes config, data or receipts.

    -AgentOnly repairs tasks/helpers exclusively from protected Program Files
    copies. -SkipAgent removes helper tasks/policy and the agent directory.
    -AppDir includes the optional Flutter executable, root DLLs and data assets;
    -AppOnly updates that app in an existing machine install. Source checkouts
    can keep scripts separate from build output; flat packages include all three
    setup/update/uninstall scripts. -WhatIf never elevates or writes files.
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [string]$SourceDir,
    [string]$InstallDir,
    [string]$AppDir,
    [switch]$AppOnly,
    [string]$ServiceDataDir,
    [string]$WorkerUrl,
    [Security.SecureString]$Token,
    [string]$Monitor,
    [switch]$KeepServices,
    [Alias('SkipElevatedTask')]
    [switch]$SkipAgent,
    # Explicit spelling for the default full install (also used by update-tray).
    [switch]$IncludeAgent,
    [Alias('ElevatedBinariesOnly')]
    [switch]$AgentOnly,
    # Internal: the elevated half, started by this script through one UAC prompt.
    [switch]$MachinePhase,
    # Internal: package bytes have been copied and verified; execute only protected code.
    [switch]$ProtectedPhase,
    [switch]$NoLaunch
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# Package-trust helpers (source folder checks, admin-only staging copy, install marker, rollback). In the
# elevated child this file sits in the private staging copy, next to this script.
. (Join-Path $PSScriptRoot 'setup-package.ps1')
if (-not [Environment]::Is64BitProcess) { throw 'Use 64-bit PowerShell for the Windows x64 BubblePlay package.' }
if ($IncludeAgent -and $SkipAgent) { throw '-IncludeAgent and -SkipAgent cannot be combined.' }
$SystemDirectory = [Environment]::GetFolderPath('System')
$WindowsDirectory = [Environment]::GetFolderPath('Windows')
$SystemModuleRoot = [IO.Path]::Combine($PSHOME, 'Modules')
$WindowsModuleRoot = [IO.Path]::Combine($SystemDirectory, 'WindowsPowerShell\v1.0\Modules')
$IsElevated = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($IsElevated -or $MachinePhase) {
    # Prevent inherited PSModulePath/autoload from executing a user-owned module
    # before the selected package has reached the protected install directory.
    $env:PSModulePath = $SystemModuleRoot + ';' + $WindowsModuleRoot
    $PSModuleAutoLoadingPreference = 'None'
    foreach ($name in 'Microsoft.PowerShell.Utility', 'Microsoft.PowerShell.Management', 'Microsoft.PowerShell.Security') {
        Import-Module ([IO.Path]::Combine($SystemModuleRoot, $name, "$name.psd1")) -ErrorAction Stop
    }
}
Add-Type -AssemblyName System.Security
# Load modules up front with WhatIf off so module import noise (alias creation)
# does not show up as fake plan items; queries below pass -WhatIf:$false too.
& {
    $WhatIfPreference = $false
    foreach ($module in 'CimCmdlets', 'ScheduledTasks', 'NetQos') {
        Import-Module ([IO.Path]::Combine($WindowsModuleRoot, $module, "$module.psd1")) -ErrorAction SilentlyContinue
    }
}

$ProgramFilesRoot = [Environment]::GetFolderPath('ProgramFiles')
$MachineDir = Join-Path $ProgramFilesRoot 'BubblePlay'
$AgentDir = Join-Path $MachineDir 'agent'
$AgentExeName = 'bubbleplay_admin_agent.exe'
$AgentExe = Join-Path $AgentDir $AgentExeName
$HelperExeName = 'bubbleplay_secure_helper.exe'
$HelperExe = Join-Path $AgentDir $HelperExeName
$PrivilegedBinaries = @($AgentExeName, $HelperExeName)
$LegacyElevatedDir = Join-Path $MachineDir 'elevated'
$TrustedSids = @('S-1-5-18', 'S-1-5-32-544', 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464')
$ServiceNames = @('BubblePlayLabHelper', 'BubblePlayTransport', 'BubblePlayBroker')
# Decision 25: the service-mode host is unsupported in phase 2, so setup never installs or starts
# Transport and removes one left by an older install, even with -KeepServices.
$TransportServiceName = 'BubblePlayTransport'
$ServiceProcessNames = @('bubbleplay_broker', 'bubbleplay_transport', 'bubbleplay_agent',
    'bubbleplay_input_proxy', 'bubbleplay_lab_helper', 'bubbleplay_lab_activity_guard', 'bubbleplay-host')
$UserBinaries = @('bubbleplay-host.exe', 'bubbleplay_tray.exe') + $PrivilegedBinaries
$UserScripts = @('setup-tray.ps1', 'setup-package.ps1', 'setup-user.ps1', 'update-tray.ps1', 'uninstall-tray.ps1')
$TaskPath = '\BubblePlay\'
$AgentTaskName = 'AdminAgent'
$HelperTaskName = 'SecureDesktop'
$AdminModeOffTaskName = 'AdminModeOff'
$AdminModeRegistryPath = 'SOFTWARE\BubblePlay'
$AdminModeKey = 'HKLM:\SOFTWARE\BubblePlay'
$LegacyTaskName = 'ElevatedHost'
$LaunchTaskName = 'LaunchTray'
$LogonTaskName = 'TrayAtLogon'
$RunKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$RunValue = 'BubblePlayTray'
$UninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BubblePlay'
$StartMenuShortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'BubblePlay.lnk'
# Explorer "Send to > BubblePlay": offers the selected files to the viewer.
$SendToShortcut = Join-Path ([Environment]::GetFolderPath('SendTo')) 'BubblePlay.lnk'

if (-not $SourceDir) {
    $SourceDir = if (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'bubbleplay-host.exe')) { $PSScriptRoot } else { Join-Path $PSScriptRoot '..\target\release' }
}
$SourceDir = [IO.Path]::GetFullPath($SourceDir)
if (-not $ServiceDataDir) { $ServiceDataDir = Join-Path ([Environment]::GetFolderPath('CommonApplicationData')) 'BubblePlay' }
if (-not $InstallDir) { $InstallDir = $MachineDir }
$InstallDir = [IO.Path]::GetFullPath($InstallDir)
$LegacyUserDir = $null
if (-not $MachinePhase -and -not $IsElevated) { $LegacyUserDir = Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay' }
$DataDir = $null; $HostConfigPath = $null; $TraySettingsPath = $null
if (-not $MachinePhase -and -not $IsElevated) {
    $DataDir = Join-Path $env:LOCALAPPDATA 'BubblePlay'
    $HostConfigPath = Join-Path $DataDir 'host.json'
    $TraySettingsPath = Join-Path $DataDir 'tray.json'
}
$TrayExe = Join-Path $InstallDir 'bubbleplay_tray.exe'
$PowerShellExe = Join-Path $SystemDirectory 'WindowsPowerShell\v1.0\powershell.exe'
$IsWhatIf = [bool]$WhatIfPreference
# The unelevated half (user config, HKCU, tray stop/start, receipt) lives beside this script; the elevated phase never loads it.
if (-not $MachinePhase -and -not $IsElevated) { . (Join-Path $PSScriptRoot 'setup-user.ps1') }

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$IsElevated = ([Security.Principal.WindowsPrincipal]$identity).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)
$UserSid = $identity.User.Value
$UserName = $identity.Name

$phase = if ($MachinePhase) { 'machine' } elseif ($AgentOnly) { 'agent-only' } else { 'full' }
$refused = $false
$trayWasRunning = $false
$receipt = [ordered]@{
    schema      = 'bubbleplay.setup-tray.v2'
    phase       = $phase
    startedUtc  = [DateTimeOffset]::UtcNow.ToString('o')
    finishedUtc = $null
    whatIf      = $IsWhatIf
    elevated    = $IsElevated
    user        = $UserName
    userSid     = $UserSid
    sourceDir   = $SourceDir
    installDir  = $InstallDir
    agentDir    = $AgentDir
    dataDir     = $DataDir
    steps       = [Collections.Generic.List[object]]::new()
    result      = 'running'
    error       = $null
}

function Add-Step([string]$Name, [string]$Status, [string]$Detail = '') {
    $receipt.steps.Add([ordered]@{ step = $Name; status = $Status; detail = $Detail })
    $label = if ($IsWhatIf -and $Status -eq 'planned') { 'PLAN' } else { $Status.ToUpperInvariant() }
    Write-Host ("[{0,-9}] {1}: {2}" -f $label, $Name, $Detail)
}

# Get-FileHash honours -WhatIf in Windows PowerShell 5.1, so hash via .NET.
function Get-Sha256([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        $sha = [Security.Cryptography.SHA256]::Create()
        try { return ConvertTo-Hex $sha.ComputeHash($stream) } finally { $sha.Dispose() }
    }
    finally { $stream.Dispose() }
}

function Get-Sha256OrNull([string]$Path) {
    try { if (Test-Path -LiteralPath $Path -PathType Leaf) { return Get-Sha256 $Path } } catch { }
    return $null
}

function Test-SamePath([string]$A, [string]$B) {
    [string]::Equals([IO.Path]::GetFullPath($A).TrimEnd('\'), [IO.Path]::GetFullPath($B).TrimEnd('\'),
        [StringComparison]::OrdinalIgnoreCase)
}

function Get-RunValue {
    $props = Get-ItemProperty -Path $RunKey -ErrorAction SilentlyContinue
    if ($props -and $props.PSObject.Properties[$RunValue]) { return [string]$props.$RunValue }
    return $null
}

function ConvertTo-Hex([byte[]]$Bytes) { ($Bytes | ForEach-Object { $_.ToString('X2') }) -join '' }

function Invoke-Schtasks([string[]]$Arguments) {
    $exe = Join-Path $SystemDirectory 'schtasks.exe'
    # Native stderr ("task not found") must not become a terminating error.
    $ErrorActionPreference = 'Continue'
    $output = & $exe @Arguments 2>&1
    return [pscustomobject]@{ ExitCode = $LASTEXITCODE; Output = ($output | Out-String).Trim() }
}

function Test-Task([string]$Name) {
    [bool](Get-ScheduledTask -TaskPath $TaskPath -TaskName $Name -ErrorAction SilentlyContinue)
}

function Assert-InteractiveUserMatches {
    $owners = @(Get-CimInstance Win32_Process -Filter "Name='explorer.exe'" -ErrorAction SilentlyContinue |
            ForEach-Object { $r = Invoke-CimMethod -InputObject $_ -MethodName GetOwnerSid -WhatIf:$false -ErrorAction SilentlyContinue; if ($r -and $r.PSObject.Properties['Sid']) { $r.Sid } } |
            Where-Object { $_ } | Sort-Object -Unique)
    if ($owners.Count -eq 0) {
        Add-Step 'identity' 'warning' "No explorer.exe found; assuming $UserName is the desktop user."
        return
    }
    if ($owners -notcontains $UserSid) {
        throw "This session runs as $UserName ($UserSid) but the desktop belongs to $($owners -join ', '). " +
        'Run as the desktop user (and approve UAC with consent, not a different admin login) so CurrentUser DPAPI, HKCU, %LOCALAPPDATA% and the agent task belong to that user.'
    }
    Add-Step 'identity' 'ok' "$UserName owns the interactive desktop."
}

# --- Protected program package -------------------------------------------------------
# Reject links in every ancestor, including a dangling link. Never enumerate
# recursively through an unchecked directory (Windows PowerShell 5.1 follows junctions).
function Assert-NoReparse([string]$Path) {
    $absolute = [IO.Path]::GetFullPath($Path)
    while ($absolute) {
        $item = Get-Item -LiteralPath $absolute -Force -ErrorAction SilentlyContinue
        if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Reparse paths are not accepted: $absolute" }
        $parent = [IO.Path]::GetDirectoryName($absolute)
        if ($parent -eq $absolute) { break }
        $absolute = $parent
    }
}

function Get-SafeTreeFiles([string]$Path, [switch]$IncludeDirectories) {
    Assert-NoReparse $Path
    foreach ($item in Get-ChildItem -LiteralPath $Path -Force) {
        Assert-NoReparse $item.FullName
        if ($item.PSIsContainer) {
            if ($IncludeDirectories) { $item }
            Get-SafeTreeFiles $item.FullName -IncludeDirectories:$IncludeDirectories
        }
        else { $item }
    }
}

function Remove-SafeTree([string]$Path) {
    Assert-NoReparse $Path
    if (-not (Test-Path -LiteralPath $Path)) { return }
    # Preflight the entire tree before deleting anything, then recheck each entry.
    $null = @(Get-SafeTreeFiles $Path)
    foreach ($item in Get-ChildItem -LiteralPath $Path -Force) {
        Assert-NoReparse $item.FullName
        if ($item.PSIsContainer) { Remove-SafeTree $item.FullName }
        else { Remove-Item -LiteralPath $item.FullName -Force }
    }
    Assert-NoReparse $Path
    [IO.Directory]::Delete($Path, $false)
}

function Assert-FixedInstallPath {
    if (-not (Test-SamePath $InstallDir $MachineDir)) {
        $script:refused = $true
        throw "InstallDir must be the protected machine path $MachineDir."
    }
    Assert-NoReparse $MachineDir
}

function Assert-ProtectedFiles {
    Assert-FixedInstallPath
    foreach ($path in @($ProgramFilesRoot, $MachineDir) + @(Get-SafeTreeFiles $MachineDir -IncludeDirectories | ForEach-Object { $_.FullName })) {
        Assert-NoReparse $path
        # Check each directory too: an otherwise safe file can be replaced by
        # someone with delete-child rights on its parent.
        $current = $path
        while ($current -and ($current.Length -ge $MachineDir.Length)) {
            $findings = Get-UnsafeAclFindings $current
            if ($findings.Count) { throw "Unsafe protected install: $($findings -join '; ')" }
            $current = [IO.Path]::GetDirectoryName($current)
        }
    }
    $findings = Get-UnsafeAclFindings $ProgramFilesRoot
    if ($findings.Count) { throw "Unsafe Program Files directory: $($findings -join '; ')" }
}

function Test-AppPayloadPath([string]$Relative) {
    if ([string]::IsNullOrWhiteSpace($Relative) -or [IO.Path]::IsPathRooted($Relative) -or $Relative.Contains(':')) { return $false }
    $parts = $Relative -split '[\\/]'
    if ($parts -contains '.' -or $parts -contains '..' -or $parts -contains '') { return $false }
    if ($parts.Count -eq 1) { return $Relative -ieq 'bubbleplay_app.exe' -or $Relative -imatch '^[a-z0-9_.-]+\.dll$' }
    return $parts[0] -ieq 'data'
}

function Get-PackageSources {
    $sources = @{}
    $baseNames = if ($AppOnly) { @() } else { @($UserBinaries + $UserScripts) }
    foreach ($name in $baseNames) {
        # A flat public package owns its scripts. Source/dev builds use scripts
        # beside this setup script, never a script discovered in a data folder.
        $sources[$name] = if ($UserScripts -contains $name) { Join-Path $PSScriptRoot $name } else { Join-Path $SourceDir $name }
    }
    foreach ($name in @('QUICKSTART.md', 'THIRD-PARTY-NOTICES.md', 'LICENSE', 'release-manifest.json')) {
        if ($AppOnly) { break }
        $path = Join-Path $SourceDir $name
        if (Test-Path -LiteralPath $path -PathType Leaf) { $sources[$name] = $path }
    }
    $appRoot = $AppDir
    if (-not $appRoot -and (Test-Path -LiteralPath (Join-Path $SourceDir 'bubbleplay_app.exe') -PathType Leaf)) { $appRoot = $SourceDir }
    if ($appRoot) {
        $appRoot = [IO.Path]::GetFullPath($appRoot).TrimEnd('\')
        if (-not (Test-Path -LiteralPath (Join-Path $appRoot 'bubbleplay_app.exe') -PathType Leaf)) { throw "Missing bubbleplay_app.exe in $appRoot." }
        foreach ($file in Get-SafeTreeFiles $appRoot) {
            $relative = $file.FullName.Substring($appRoot.Length + 1)
            if (Test-AppPayloadPath $relative) { $sources[$relative] = $file.FullName }
        }
    }
    elseif ($AppOnly) { throw '-AppOnly requires -AppDir containing bubbleplay_app.exe.' }
    foreach ($path in $sources.Values) {
        Assert-NoReparse $path
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing $path (build first)." }
    }
    # Both the user's session (before the copy to the private staging folder) and the elevated child (for the
    # folder it was given) refuse files that other users could swap.
    Assert-TrustedPackageSources $sources @($SourceDir, $PSScriptRoot, $AppDir)
    # A flat release package must bring its manifest; deleting it would otherwise skip the hash check.
    if (-not $AppOnly -and (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'bubbleplay-host.exe')) -and -not $sources.ContainsKey('release-manifest.json')) {
        throw 'release-manifest.json is missing from the package folder; download and extract the package again.'
    }
    # The manifest is an inventory, not a signing authority. The package the user
    # selected is the trust root. Check its complete allowlist and hashes before
    # copying so truncation, unexpected entries and stale mixed builds fail closed.
    if ($sources.ContainsKey('release-manifest.json')) {
        $manifest = Get-Content -LiteralPath $sources['release-manifest.json'] -Raw | ConvertFrom-Json
        if ($manifest.schema -ne 'bubbleplay.public-release.v1' -or $manifest.profile -ne 'per-machine-tray') { throw 'Unsupported release manifest layout.' }
        $seen = @{}
        foreach ($file in @($manifest.files)) {
            $relative = ([string]$file.path).Replace('/', '\')
            if (-not $sources.ContainsKey($relative) -or $relative -ieq 'release-manifest.json' -or $seen.ContainsKey($relative)) { throw "Invalid release inventory entry: $relative" }
            $seen[$relative] = $true
            if ((Get-Sha256 $sources[$relative]) -ine [string]$file.sha256 -or (Get-Item -LiteralPath $sources[$relative]).Length -ne $file.size) { throw "Release inventory mismatch: $relative" }
        }
        if ($seen.Count -ne ($sources.Count - 1)) { throw 'Release inventory does not cover the complete payload.' }
    }
    return $sources
}

# Initial trusted bootstrap only: after this returns no elevated code reads a
# source package or a user directory. All registration uses protected copies.
function Install-MachineFiles([hashtable]$Sources) {
    Assert-FixedInstallPath
    if (-not $PSCmdlet.ShouldProcess($MachineDir, 'Copy and verify the selected program package with inherited Program Files permissions')) { return }
    $findings = Get-UnsafeAclFindings $ProgramFilesRoot
    if ($findings.Count) { throw "Unsafe Program Files directory: $($findings -join '; ')" }
    if (Test-Path -LiteralPath $MachineDir) { Assert-ProtectedFiles }
    else { New-Item -ItemType Directory -Path $MachineDir | Out-Null; Reset-ToInheritedAcl $MachineDir }
    $hashes = @{}
    foreach ($relative in $Sources.Keys) { $hashes[$relative] = Get-Sha256 $Sources[$relative] }
    # Replace the package as a unit. Everything is staged and verified beside its target first; only then
    # is each file swapped in, keeping the old file until all swaps worked. On any failure the old files
    # are put back, so a failed update leaves the previous installation intact, never a half-copied one.
    $staged = @{}; $swaps = [Collections.Generic.List[object]]::new()
    try {
        foreach ($relative in $Sources.Keys) {
            $target = Join-Path $MachineDir $relative
            Assert-NoReparse $target
            $directory = Split-Path -Parent $target
            if (-not (Test-Path -LiteralPath $directory)) { [void][IO.Directory]::CreateDirectory($directory) }
            $parent = $directory
            while ($parent.Length -ge $MachineDir.Length) {
                Assert-NoReparse $parent
                Reset-ToInheritedAcl $parent
                if (Test-SamePath $parent $MachineDir) { break }
                $parent = [IO.Path]::GetDirectoryName($parent)
            }
            if (Test-SamePath $Sources[$relative] $target) { continue }
            if ((Get-Sha256OrNull $target) -eq $hashes[$relative]) { Reset-ToInheritedAcl $target; continue }
            # .NET File.Copy copies bytes into a new object; it does not import permissive source ACLs.
            $temporary = Join-Path $directory ('.install-' + [Guid]::NewGuid().ToString('N') + '.tmp')
            $staged[$relative] = $temporary
            [IO.File]::Copy($Sources[$relative], $temporary, $false)
            Reset-ToInheritedAcl $temporary
            if ((Get-Sha256 $temporary) -ne $hashes[$relative]) { throw "Package changed while copying $relative." }
        }
        if ($staged.Count) { Set-InstallIncomplete 'installing' 'files are being replaced; setup did not finish' }
        foreach ($relative in @($staged.Keys)) {
            $target = Join-Path $MachineDir $relative
            $swap = [pscustomobject]@{ Target = $target; Backup = $null; Placed = $false }
            $swaps.Add($swap)
            if (Test-Path -LiteralPath $target) {
                $swap.Backup = Join-Path (Split-Path -Parent $target) ('.previous-' + [Guid]::NewGuid().ToString('N') + '.tmp')
                Move-Item -LiteralPath $target -Destination $swap.Backup
            }
            Move-Item -LiteralPath $staged[$relative] -Destination $target
            $swap.Placed = $true
            $staged.Remove($relative)
            if ((Get-Sha256 $target) -ne $hashes[$relative]) { throw "Hash mismatch after copying $relative." }
        }
    }
    catch {
        $failure = $_.Exception.Message
        $unrestored = @(Restore-Swaps $swaps)
        if ($unrestored.Count) {
            $text = "the previous installation is only partly back; these files could not be restored: $($unrestored -join '; ')"
            Set-InstallIncomplete 'restore-failed' $text
            throw "Installing the package failed ($failure) and $text. BubblePlay will not start until setup is run again."
        }
        Clear-InstallIncomplete; Set-SetupFailureNote $failure
        throw "Installing the package failed and the previous installation was restored: $failure"
    }
    finally { foreach ($temporary in $staged.Values) { Remove-Item -LiteralPath $temporary -Force -ErrorAction SilentlyContinue } }
    foreach ($swap in $swaps) { if ($swap.Backup) { Remove-Item -LiteralPath $swap.Backup -Force -ErrorAction SilentlyContinue } }
    foreach ($relative in $Sources.Keys) {
        $target = Join-Path $MachineDir $relative
        Reset-ToInheritedAcl $target
        if ((Get-Sha256 $target) -ne $hashes[$relative]) { throw "Hash mismatch after copying $relative." }
    }
    if ($Sources.ContainsKey('bubbleplay_app.exe')) {
        $appManifest = Join-Path $MachineDir 'app-files.json'
        $appFiles = @($Sources.Keys | Where-Object { Test-AppPayloadPath $_ } | Sort-Object)
        if (Test-Path -LiteralPath $appManifest -PathType Leaf) {
            # The old inventory is already protected and ACL-checked. Corrupt
            # inventories own nothing; never guess which files may be deleted.
            $old = $null
            try { $old = Get-Content -LiteralPath $appManifest -Raw | ConvertFrom-Json } catch { Write-Warning 'Ignoring unreadable protected app inventory.' }
            if ($old -and $old.PSObject.Properties['files']) {
                foreach ($file in @($old.files)) {
                    $relative = ([string]$file.path).Replace('/', '\')
                    if ((Test-AppPayloadPath $relative) -and $appFiles -notcontains $relative) {
                        $path = Join-Path $MachineDir $relative
                        Assert-NoReparse $path
                        if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path -Force }
                    }
                }
            }
        }
        $files = @($appFiles | ForEach-Object { [ordered]@{ path = $_; sha256 = $hashes[$_] } })
        [IO.File]::WriteAllText($appManifest, ([ordered]@{ version = 1; files = $files } | ConvertTo-Json -Depth 4), [Text.UTF8Encoding]::new($false))
        Reset-ToInheritedAcl $appManifest
    }
    Assert-ProtectedFiles
}

# --- Machine part: what needs the (single) elevation ---------------------------------
function Get-AgentAclFindings {
    $findings = @()
    foreach ($path in @($MachineDir, $AgentDir, $AgentExe, $HelperExe, (Join-Path $AgentDir 'logs'))) {
        try { if (Test-Path -LiteralPath $path) { $findings += Get-UnsafeAclFindings $path } }
        catch { $findings += "$path is not inspectable: $($_.Exception.Message)" }
    }
    return , $findings
}

# Everything the elevated part would change, as short descriptions.
function Get-MachineWork([bool]$ConfigNeedsMachine) {
    $work = [Collections.Generic.List[string]]::new()
    if (-not $AgentOnly) { $work.Add("copy and verify all selected program files in $MachineDir using inherited Program Files ACLs") }
    if ($AppOnly) { return , $work }
    if ($SkipAgent) {
        if ((Test-Task $AgentTaskName) -or (Test-Task $HelperTaskName) -or (Test-Task $AdminModeOffTaskName) -or (Test-AdminModeKeyExists) -or (Test-Path -LiteralPath $AgentDir)) {
            $work.Add("remove privileged helpers (tasks $TaskPath$AgentTaskName, $TaskPath$HelperTaskName and $TaskPath$AdminModeOffTaskName, $AdminModeKey, $AgentDir) because of -SkipAgent")
        }
    }
    else {
        foreach ($name in $PrivilegedBinaries) {
            $source = Join-Path $SourceDir $name
            $target = Join-Path $AgentDir $name
            $sourceHash = Get-Sha256OrNull $source
            $installedHash = Get-Sha256OrNull $target
            if (-not $sourceHash) { $work.Add("install $name (source $source is missing: build first)") }
            elseif ($installedHash -ne $sourceHash) {
                $what = if ($installedHash) { 'update' } else { 'install' }
                $work.Add("$what $name -> $target (protected ACL: SYSTEM/Administrators full, Users read+execute; verified)")
            }
        }
        if ((Get-AgentAclFindings).Count -gt 0) { $work.Add("repair the privileged helper folder ACL in $AgentDir") }
        if (-not (Test-AgentTaskCurrent)) { $work.Add("register/repair on-demand task $TaskPath$AgentTaskName (protected action; user $UserName, RunLevel Highest, user may only query/run/end it)") }
        if (-not (Test-SecureTaskCurrent)) { $work.Add("register/repair on-demand task $TaskPath$HelperTaskName (SYSTEM, --launch; protected DACL: this user read+execute, SYSTEM/Administrators full; verified)") }
        if (-not (Test-SystemHelperTaskCurrent $AdminModeOffTaskName '--set-admin-mode off')) { $work.Add("register/repair on-demand task $TaskPath$AdminModeOffTaskName (SYSTEM, --set-admin-mode off; protected DACL: this user read+execute, SYSTEM/Administrators full; verified)") }
        if (-not (Test-AdminModeKeyCurrent)) { $work.Add("create/repair $AdminModeKey (protected DACL: SYSTEM/Administrators full, Users read only; initialise AdminMode DWORD=0; no tray.json migration)") }
    }
    if (-not $AgentOnly -and -not (Test-LogonTaskCurrent)) { $work.Add("register/repair logon task $TaskPath$LogonTaskName (starts the tray for $UserName at logon, RunLevel Limited; user read+execute only)") }
    if (Test-Task $LegacyTaskName) { $work.Add("remove the old elevated-host task $TaskPath$LegacyTaskName") }
    if (Test-Task $LaunchTaskName) { $work.Add("remove the old tray launch task $TaskPath$LaunchTaskName") }
    if (Test-Path -LiteralPath $LegacyElevatedDir) { $work.Add("remove the old elevated host copy $LegacyElevatedDir") }
    if (-not $AgentOnly) {
        $services = @(Get-RemovableServiceNames | Where-Object { Get-Service -Name $_ -ErrorAction SilentlyContinue })
        if ($services.Count) { $work.Add("stop and delete services $($services -join ', ') (ProgramData is kept)") }
    }
    return , $work
}

function Stop-AgentProcesses {
    if (-not $PSCmdlet.ShouldProcess('installed privileged helper processes', 'Stop before replacing/removing protected binaries')) {
        Add-Step 'stop-helpers' 'planned' 'Stop installed admin agent and secure helper processes (SecureDesktop task is only a launcher; do not end it).'
        return
    }
    foreach ($name in @($AgentTaskName, $LegacyTaskName)) {
        if (Test-Task $name) { [void](Invoke-Schtasks @('/end', '/tn', "$TaskPath$name")) }
    }
    $roots = @($MachineDir)
    # Ask the installed tray to stop its host and agent first. The UAC prompt came before this, so a remote
    # user could still see and confirm it while the old host streamed. A tray that does not quit is stopped below.
    $trayPath = Join-Path $MachineDir 'bubbleplay_tray.exe'
    if (@(Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Test-SamePath $_.Path $trayPath) }).Count) {
        try { $quit = Start-Process -FilePath $trayPath -ArgumentList '--quit' -PassThru -WindowStyle Hidden; [void]$quit.WaitForExit(10000); Start-Sleep -Milliseconds 1500 } catch { }
    }
    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $busy = @(Get-Process bubbleplay_admin_agent, bubbleplay_secure_helper, bubbleplay_tray, bubbleplay-host, bubbleplay_app -ErrorAction SilentlyContinue |
                Where-Object { $p = $_.Path; $p -and @($roots | Where-Object { $p.StartsWith("$($_.TrimEnd('\'))\", [StringComparison]::OrdinalIgnoreCase) }).Count })
        if ($busy.Count -eq 0) { return }
        $busy | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 300
    } while ([DateTime]::UtcNow -lt $deadline)
}

function Reset-ToInheritedAcl([string]$Path) {
    $acl = Get-Acl -LiteralPath $Path
    $acl.SetOwner([Security.Principal.SecurityIdentifier]'S-1-5-32-544')
    $acl.SetAccessRuleProtection($false, $false)
    foreach ($rule in @($acl.GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]))) { [void]$acl.RemoveAccessRule($rule) }
    Set-Acl -LiteralPath $Path -AclObject $acl
}

function Assert-RemovableAgentDir {
    $expected = [IO.Path]::GetFullPath((Join-Path $MachineDir 'agent'))
    if (-not (Test-SamePath $AgentDir $expected)) { throw "Refusing unexpected privileged directory: $AgentDir" }
    foreach ($path in @($MachineDir, $AgentDir)) {
        if ((Test-Path -LiteralPath $path) -and ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "$path is a reparse point." }
    }
}

function Install-Agent {
    if ($SkipAgent) {
        foreach ($name in @($AgentTaskName, $HelperTaskName, $AdminModeOffTaskName)) {
            if ((Test-Task $name) -and $PSCmdlet.ShouldProcess("$TaskPath$name", 'Unregister (because -SkipAgent)')) {
                Unregister-ScheduledTask -TaskPath $TaskPath -TaskName $name -Confirm:$false
            }
        }
        if ((Test-Path -LiteralPath $AgentDir) -and $PSCmdlet.ShouldProcess($AgentDir, 'Remove (because -SkipAgent)')) {
            Assert-RemovableAgentDir
            Remove-SafeTree $AgentDir
        }
        Remove-AdminModeKey
        Add-Step 'agent' 'skipped' '-SkipAgent given; Admin mode and secure-desktop helper unavailable.'
        return
    }
    # Validate both sources before making any machine change.
    $hashes = [ordered]@{}
    foreach ($name in $PrivilegedBinaries) {
        $source = Join-Path $SourceDir $name
        if (-not (Test-Path -LiteralPath $source -PathType Leaf)) { throw "Missing $source." }
        $hashes[$name] = Get-Sha256 $source
    }
    if (-not $PSCmdlet.ShouldProcess($AgentDir, "Install admin input agent and secure-desktop helper ($($PrivilegedBinaries -join ', '))")) {
        Add-Step 'agent' 'planned' "Copy $($PrivilegedBinaries -join ', ') -> $AgentDir; set protected ACL and verify no user write access."
        return
    }
    foreach ($dir in @($MachineDir, $AgentDir)) {
        if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir | Out-Null }
        if ((Get-Item -LiteralPath $dir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "$dir is a reparse point." }
        Reset-ToInheritedAcl $dir
    }
    foreach ($path in @($AgentExe, $HelperExe, "$AgentExe.new", "$HelperExe.new", (Join-Path $AgentDir 'logs'))) {
        if ((Test-Path -LiteralPath $path) -and ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "$path is a reparse point." }
    }
    foreach ($name in $PrivilegedBinaries) {
        $target = Join-Path $AgentDir $name
        if ((Get-Sha256OrNull $target) -ne $hashes[$name]) {
            $temp = "$target.new"
            [IO.File]::Copy((Join-Path $SourceDir $name), $temp, $true)
            Move-Item -Force -LiteralPath $temp -Destination $target
        }
        Reset-ToInheritedAcl $target
        if ((Get-Sha256 $target) -ne $hashes[$name]) { throw "Hash mismatch after copying $name." }
    }
    $logs = Join-Path $AgentDir 'logs'
    if (-not (Test-Path -LiteralPath $logs)) { New-Item -ItemType Directory -Path $logs | Out-Null }
    Reset-ToInheritedAcl $logs
    $findings = Get-AgentAclFindings
    if ($findings.Count -gt 0) { throw "Privileged helper folder is not admin-only: $($findings -join '; ')" }
    $receipt.agentSha256 = $hashes[$AgentExeName]
    $receipt.secureHelperSha256 = $hashes[$HelperExeName]
    Add-Step 'agent' 'done' "Installed/current $($PrivilegedBinaries -join ', ') in $AgentDir; ACL verified admin-only."
}

function Get-SecureTaskSddl { "D:P(A;;FA;;;BA)(A;;FA;;;SY)(A;;FRFX;;;$UserSid)" }

function Test-SecureTaskDacl([string]$Actual) {
    # Task Scheduler normalises what SetSecurityDescriptor stores: it drops the
    # protected flag and adds (A;;FR;;;SY). So check the effect, not the text:
    # only SYSTEM and Administrators may hold more than read+execute, the user
    # holds read+execute, and nobody else is granted anything.
    $readExecute = 0x1200a9
    $admins = @('S-1-5-18', 'S-1-5-32-544')
    $userCanRun = $false
    foreach ($ace in [Security.AccessControl.RawSecurityDescriptor]::new($Actual).DiscretionaryAcl) {
        if ($ace.AceType -ne [Security.AccessControl.AceType]::AccessAllowed) { continue }
        $sid = $ace.SecurityIdentifier.Value
        if ($sid -in $admins) { continue }
        if ($sid -ne $UserSid -or ($ace.AccessMask -band -bnot $readExecute) -ne 0) { return $false }
        if (($ace.AccessMask -band $readExecute) -eq $readExecute) { $userCanRun = $true }
    }
    return $userCanRun
}

function Test-SystemHelperTaskCurrent([string]$Name, [string]$Arguments) {
    try {
        $task = Get-ScheduledTask -TaskPath $TaskPath -TaskName $Name -ErrorAction Stop
        if ($task.Principal.UserId -notin @('SYSTEM', 'S-1-5-18', 'NT AUTHORITY\SYSTEM') -or $task.Actions.Count -ne 1 -or
            -not (Test-SamePath $task.Actions[0].Execute $HelperExe) -or
            -not (Test-SamePath $task.Actions[0].WorkingDirectory $AgentDir) -or $task.Actions[0].Arguments -ne $Arguments -or $task.Triggers) { return $false }
        $scheduler = New-Object -ComObject Schedule.Service
        $scheduler.Connect()
        return Test-SecureTaskDacl ($scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($Name).GetSecurityDescriptor(4))
    }
    catch { return $false }
}

function Test-AccountMatchesSid([string]$Account, [string]$ExpectedSid) {
    if ([string]::IsNullOrWhiteSpace($Account)) { return $false }
    try {
        try { $sid = [Security.Principal.SecurityIdentifier]::new($Account) }
        catch { $sid = [Security.Principal.NTAccount]::new($Account).Translate([Security.Principal.SecurityIdentifier]) }
        return $sid.Value -eq ([Security.Principal.SecurityIdentifier]::new($ExpectedSid)).Value
    }
    catch { return $false }
}

function Test-AgentTaskCurrent {
    try {
        $task = Get-ScheduledTask -TaskPath $TaskPath -TaskName $AgentTaskName -ErrorAction Stop
        if (-not (Test-AccountMatchesSid $task.Principal.UserId $UserSid) -or $task.Principal.RunLevel -ne 'Highest' -or
            $task.Principal.LogonType -ne 'Interactive' -or $task.Actions.Count -ne 1 -or $task.Triggers -or
            -not (Test-SamePath $task.Actions[0].Execute $AgentExe) -or
            -not (Test-SamePath $task.Actions[0].WorkingDirectory $AgentDir) -or $task.Actions[0].Arguments) { return $false }
        $scheduler = New-Object -ComObject Schedule.Service
        $scheduler.Connect()
        return Test-SecureTaskDacl ($scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($AgentTaskName).GetSecurityDescriptor(4))
    }
    catch { return $false }
}

function Test-SecureTaskCurrent { Test-SystemHelperTaskCurrent $HelperTaskName '--launch' }

function Register-SecureTask {
    if ($SkipAgent) { return }
    $fullName = "$TaskPath$HelperTaskName"
    if (-not $PSCmdlet.ShouldProcess($fullName, 'Register on-demand SYSTEM secure-desktop launcher and verify its DACL')) {
        Add-Step 'secure-task' 'planned' "Register $fullName -> `"$HelperExe`" --launch (SYSTEM, on demand; only $UserSid read+execute, SYSTEM/Administrators full; verified)."
        return
    }
    $findings = Get-AgentAclFindings
    if (-not (Test-Path -LiteralPath $HelperExe) -or $findings.Count -gt 0) { throw "Secure helper missing or unsafe: $($findings -join '; ')" }
    $action = New-ScheduledTaskAction -Execute $HelperExe -Argument '--launch' -WorkingDirectory $AgentDir
    $principal = New-ScheduledTaskPrincipal -UserId 'S-1-5-18' -LogonType ServiceAccount -RunLevel Highest
    $settings = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -Priority 4
    Register-ScheduledTask -TaskPath $TaskPath -TaskName $HelperTaskName -Action $action -Principal $principal -Settings $settings -Description 'BubblePlay secure-desktop helper launcher (viewer sessions only; host owns helper lifetime).' -Force | Out-Null
    $scheduler = New-Object -ComObject Schedule.Service
    $scheduler.Connect()
    $task = $scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($HelperTaskName)
    $task.SetSecurityDescriptor((Get-SecureTaskSddl), 0)
    if (-not (Test-SecureTaskCurrent)) { throw 'SecureDesktop task principal/action/DACL verification failed.' }
    Add-Step 'secure-task' 'done' "Registered and verified $fullName (SYSTEM; user read+execute only)."
}

function Register-AdminModeOffTask {
    if ($SkipAgent) { return }
    $fullName = "$TaskPath$AdminModeOffTaskName"
    if (-not $PSCmdlet.ShouldProcess($fullName, 'Register on-demand SYSTEM Admin mode OFF task and verify its DACL')) {
        Add-Step 'admin-mode-off-task' 'planned' "Register $fullName -> `"$HelperExe`" --set-admin-mode off (SYSTEM, no triggers; only $UserSid read+execute, SYSTEM/Administrators full; verified)."
        return
    }
    $findings = Get-AgentAclFindings
    if (-not (Test-Path -LiteralPath $HelperExe) -or $findings.Count -gt 0) { throw "Secure helper missing or unsafe: $($findings -join '; ')" }
    $action = New-ScheduledTaskAction -Execute $HelperExe -Argument '--set-admin-mode off' -WorkingDirectory $AgentDir
    $principal = New-ScheduledTaskPrincipal -UserId 'S-1-5-18' -LogonType ServiceAccount -RunLevel Highest
    $settings = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -ExecutionTimeLimit ([TimeSpan]::FromMinutes(1)) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -Priority 4
    Register-ScheduledTask -TaskPath $TaskPath -TaskName $AdminModeOffTaskName -Action $action -Principal $principal -Settings $settings -Description 'BubblePlay Admin mode OFF only (on demand; never enables input).' -Force | Out-Null
    $scheduler = New-Object -ComObject Schedule.Service
    $scheduler.Connect()
    $task = $scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($AdminModeOffTaskName)
    $task.SetSecurityDescriptor((Get-SecureTaskSddl), 0)
    if (-not (Test-SystemHelperTaskCurrent $AdminModeOffTaskName '--set-admin-mode off')) { throw 'AdminModeOff task principal/action/DACL verification failed.' }
    Add-Step 'admin-mode-off-task' 'done' "Registered and verified $fullName (SYSTEM; user read+execute only)."
}

# Pure check of a scheduled-task object, so the registration contract is testable without a live task.
# Priority 4 is normal process priority (the default 7 would run the streaming host below normal); the
# host is the tray's child, so no time limit, no battery/idle stops, and a missed logon start still runs.
function Test-LogonTaskObject($Task, [string]$ExpectedSid, [string]$ExpectedExe) {
    if (-not $Task -or $Task.Actions.Count -ne 1 -or @($Task.Triggers).Count -ne 1) { return $false }
    $trigger = @($Task.Triggers)[0]
    $settings = $Task.Settings
    return ($trigger.CimClass.CimClassName -eq 'MSFT_TaskLogonTrigger' -and $trigger.Enabled -and
        (Test-AccountMatchesSid $trigger.UserId $ExpectedSid) -and
        (Test-AccountMatchesSid $Task.Principal.UserId $ExpectedSid) -and
        $Task.Principal.RunLevel -eq 'Limited' -and $Task.Principal.LogonType -eq 'Interactive' -and
        (Test-SamePath $Task.Actions[0].Execute $ExpectedExe) -and -not $Task.Actions[0].Arguments -and
        $settings.Priority -eq 4 -and $settings.ExecutionTimeLimit -eq 'PT0S' -and
        -not $settings.DisallowStartIfOnBatteries -and -not $settings.StopIfGoingOnBatteries -and
        -not $settings.StopOnIdleEnd -and $settings.StartWhenAvailable -and $settings.MultipleInstances -eq 'IgnoreNew')
}

function Test-LogonTaskCurrent {
    try {
        $task = Get-ScheduledTask -TaskPath $TaskPath -TaskName $LogonTaskName -ErrorAction Stop
        if (-not (Test-LogonTaskObject $task $UserSid $TrayExe)) { return $false }
        $scheduler = New-Object -ComObject Schedule.Service
        $scheduler.Connect()
        return Test-SecureTaskDacl ($scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($LogonTaskName).GetSecurityDescriptor(4))
    }
    catch { return $false }
}

function Register-LogonTask {
    $fullName = "$TaskPath$LogonTaskName"
    if (-not $PSCmdlet.ShouldProcess($fullName, "Register the logon task that starts the tray for $UserName")) {
        Add-Step 'logon-task' 'planned' "Register $fullName -> `"$TrayExe`" (logon of $UserName, RunLevel Limited, normal priority, no time limit; user read+execute only)."
        return
    }
    if (-not (Test-Path -LiteralPath $TrayExe)) { throw "Missing $TrayExe." }
    $action = New-ScheduledTaskAction -Execute $TrayExe -WorkingDirectory $InstallDir
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $UserName
    $principal = New-ScheduledTaskPrincipal -UserId $UserName -LogonType Interactive -RunLevel Limited
    $settings = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -ExecutionTimeLimit ([TimeSpan]::Zero) `
        -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -DontStopOnIdleEnd -StartWhenAvailable -Priority 4
    Register-ScheduledTask -TaskPath $TaskPath -TaskName $LogonTaskName -Action $action -Trigger $trigger -Principal $principal `
        -Settings $settings -Description 'Starts the BubblePlay tray at logon (the HKCU Run entry stays as a second path; the tray runs once).' -Force | Out-Null
    $scheduler = New-Object -ComObject Schedule.Service
    $scheduler.Connect()
    $scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($LogonTaskName).SetSecurityDescriptor((Get-SecureTaskSddl), 0)
    if (-not (Test-LogonTaskCurrent)) { throw 'TrayAtLogon task trigger/principal/settings/DACL verification failed.' }
    Add-Step 'logon-task' 'done' "Registered and verified $fullName for $UserName."
}

# Explicit Registry64 matches the protected helper even from 32-bit PowerShell.
function Open-AdminModeRegistry {
    [Microsoft.Win32.RegistryKey]::OpenBaseKey([Microsoft.Win32.RegistryHive]::LocalMachine, [Microsoft.Win32.RegistryView]::Registry64)
}

function Test-AdminModeKeyExists {
    $base = Open-AdminModeRegistry
    try {
        $key = $base.OpenSubKey($AdminModeRegistryPath, $false)
        if ($null -eq $key) { return $false }
        $key.Dispose()
        return $true
    }
    catch { return $true } # Access denied still needs an elevated removal/repair.
    finally { $base.Dispose() }
}

function Test-AdminModeKeyCurrent {
    $base = Open-AdminModeRegistry
    try {
        $key = $base.OpenSubKey($AdminModeRegistryPath, $false)
        if ($null -eq $key) { return $false }
        try {
            if ($key.GetValueKind('AdminMode') -ne [Microsoft.Win32.RegistryValueKind]::DWord) { return $false }
            $acl = $key.GetAccessControl()
            if (-not $acl.AreAccessRulesProtected -or $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -ne 'S-1-5-32-544') { return $false }
            $expected = @{ 'S-1-5-18' = [Security.AccessControl.RegistryRights]::FullControl; 'S-1-5-32-544' = [Security.AccessControl.RegistryRights]::FullControl; 'S-1-5-32-545' = [Security.AccessControl.RegistryRights]::ReadKey }
            $rules = @($acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]))
            if ($rules.Count -ne $expected.Count) { return $false }
            foreach ($rule in $rules) {
                $sid = $rule.IdentityReference.Value
                if (-not $expected.ContainsKey($sid) -or $rule.IsInherited -or $rule.AccessControlType -ne 'Allow' -or $rule.RegistryRights -ne $expected[$sid]) { return $false }
                $expected.Remove($sid)
            }
            return $expected.Count -eq 0
        }
        finally { $key.Dispose() }
    }
    catch { return $false }
    finally { $base.Dispose() }
}

function Install-AdminModeKey {
    if ($SkipAgent) { return }
    if (-not $PSCmdlet.ShouldProcess($AdminModeKey, 'Create/repair protected policy key; keep AdminMode if the key was already protected, else initialise DWORD=0 (no tray.json migration)')) {
        Add-Step 'admin-mode-policy' 'planned' "Create/repair $AdminModeKey; protected DACL SYSTEM/Administrators full, Users read only; AdminMode kept if the key was already protected, else DWORD=0."
        return
    }
    $acl = [Security.AccessControl.RegistrySecurity]::new()
    $acl.SetOwner([Security.Principal.SecurityIdentifier]'S-1-5-32-544')
    $acl.SetAccessRuleProtection($true, $false)
    foreach ($entry in @(@('S-1-5-18', 'FullControl'), @('S-1-5-32-544', 'FullControl'), @('S-1-5-32-545', 'ReadKey'))) {
        $acl.AddAccessRule([Security.AccessControl.RegistryAccessRule]::new(
                [Security.Principal.SecurityIdentifier]$entry[0], [Security.AccessControl.RegistryRights]$entry[1],
                [Security.AccessControl.InheritanceFlags]::None, [Security.AccessControl.PropagationFlags]::None,
                [Security.AccessControl.AccessControlType]::Allow))
    }
    # Keep the owner's choice across updates, but only when the key was already protected:
    # a value written under a broken DACL could have come from a non-admin, so reset it.
    $keepExisting = Test-AdminModeKeyCurrent
    $base = Open-AdminModeRegistry
    try {
        $key = $base.CreateSubKey($AdminModeRegistryPath, [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree,
            [Microsoft.Win32.RegistryOptions]::None, $acl)
        try {
            $key.SetAccessControl($acl)
            if (-not $keepExisting) { $key.SetValue('AdminMode', 0, [Microsoft.Win32.RegistryValueKind]::DWord) }
        }
        finally { $key.Dispose() }
    }
    finally { $base.Dispose() }
    if (-not (Test-AdminModeKeyCurrent)) { throw 'Admin mode registry type/owner/protected DACL verification failed.' }
    Add-Step 'admin-mode-policy' 'done' "$AdminModeKey $(if ($keepExisting) { 'kept the existing AdminMode value' } else { 'initialised OFF' }); protected DACL verified."
}

function Remove-AdminModeKey {
    if (-not (Test-AdminModeKeyExists)) { return }
    if (-not $PSCmdlet.ShouldProcess($AdminModeKey, 'Delete protected Admin mode policy (because -SkipAgent)')) {
        Add-Step 'admin-mode-policy' 'planned' "Remove $AdminModeKey (because -SkipAgent)."
        return
    }
    $base = Open-AdminModeRegistry
    try { $base.DeleteSubKeyTree($AdminModeRegistryPath, $false) }
    finally { $base.Dispose() }
    Add-Step 'admin-mode-policy' 'done' "Removed $AdminModeKey."
}

function Register-AgentTask {
    if ($SkipAgent) { return }
    $fullName = "$TaskPath$AgentTaskName"
    if (-not $PSCmdlet.ShouldProcess($fullName, "Register on-demand RunLevel Highest task for $UserName")) {
        Add-Step 'agent-task' 'planned' "Register $fullName -> `"$AgentExe`" (user $UserName, Highest, on demand, grant user read+run)."
        return
    }
    if (-not (Test-Path -LiteralPath $AgentExe)) { throw "Missing $AgentExe." }
    $findings = Get-AgentAclFindings
    if ($findings.Count -gt 0) { throw "Agent folder is not admin-only: $($findings -join '; ')" }
    $action = New-ScheduledTaskAction -Execute $AgentExe -WorkingDirectory $AgentDir
    $principal = New-ScheduledTaskPrincipal -UserId $UserName -LogonType Interactive -RunLevel Highest
    $settings = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -ExecutionTimeLimit ([TimeSpan]::Zero) `
        -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -Priority 4
    Register-ScheduledTask -TaskPath $TaskPath -TaskName $AgentTaskName -Action $action -Principal $principal `
        -Settings $settings -Description 'BubblePlay admin input agent (started by the tray while Admin mode is on).' -Force | Out-Null
    # Let the (non-elevated) user query, run and end it; only admins may change it.
    $scheduler = New-Object -ComObject Schedule.Service
    $scheduler.Connect()
    $task = $scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($AgentTaskName)
    $task.SetSecurityDescriptor((Get-SecureTaskSddl), 0)
    if (-not (Test-AgentTaskCurrent)) { throw 'AdminAgent task principal/action/DACL verification failed.' }
    Add-Step 'agent-task' 'done' "Registered and verified $fullName for $UserName."
}

function Remove-LegacyElevated {
    $fullName = "$TaskPath$LegacyTaskName"
    if (Test-Task $LegacyTaskName) {
        if ($PSCmdlet.ShouldProcess($fullName, 'Unregister old elevated-host task')) {
            Unregister-ScheduledTask -TaskPath $TaskPath -TaskName $LegacyTaskName -Confirm:$false
            Add-Step 'legacy-task' 'done' "Removed $fullName."
        }
        else { Add-Step 'legacy-task' 'planned' "Remove $fullName." }
    }
    if (Test-Path -LiteralPath $LegacyElevatedDir) {
        if ($PSCmdlet.ShouldProcess($LegacyElevatedDir, 'Delete old elevated host copy')) {
            $deadline = [DateTime]::UtcNow.AddSeconds(10)
            while ($true) {
                try { Remove-SafeTree $LegacyElevatedDir; break }
                catch { if ([DateTime]::UtcNow -gt $deadline) { throw }; Start-Sleep -Milliseconds 500 }
            }
            Add-Step 'legacy-dir' 'done' "Deleted $LegacyElevatedDir."
        }
        else { Add-Step 'legacy-dir' 'planned' "Delete $LegacyElevatedDir." }
    }
}

function Get-RemovableServiceNames {
    if ($KeepServices) { return @($TransportServiceName) }
    return @($ServiceNames)
}

function Remove-BubblePlayServices {
    $present = @(Get-RemovableServiceNames | Where-Object { Get-Service -Name $_ -ErrorAction SilentlyContinue })
    if ($present.Count -eq 0) {
        Add-Step 'services' 'unchanged' 'No BubblePlay services registered.'
    }
    elseif ($PSCmdlet.ShouldProcess(($present -join ', '), 'Stop and delete service registrations')) {
        $sc = Join-Path $SystemDirectory 'sc.exe'
        foreach ($name in $present) {
            $service = Get-Service -Name $name
            if ($service.Status -ne 'Stopped') {
                Stop-Service -Name $name -Force
                $service.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(30))
            }
            & $sc delete $name | Out-Null
            if ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne 1072) { throw "sc.exe delete $name failed with $LASTEXITCODE" }
        }
        Add-Step 'services' 'done' "Stopped and deleted: $($present -join ', ')."
    }
    else {
        Add-Step 'services' 'planned' "Stop and delete: $($present -join ', ') (ProgramData is kept)."
    }
    if ($KeepServices) { Add-Step 'services-kept' 'skipped' '-KeepServices given; only Transport is removed (decision 25).'; return }

    $leftovers = @(Get-Process -Name $ServiceProcessNames -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -and $_.Path.StartsWith($MachineDir.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase) })
    if ($leftovers.Count -gt 0) {
        if ($PSCmdlet.ShouldProcess(($leftovers | ForEach-Object { "$($_.Name):$($_.Id)" }) -join ', ', 'Stop leftover service processes')) {
            $leftovers | Stop-Process -Force
            Add-Step 'service-processes' 'done' "Stopped $($leftovers.Count) leftover process(es)."
        }
        else { Add-Step 'service-processes' 'planned' "Stop $($leftovers.Count) leftover process(es) under $MachineDir." }
    }

    # Old ProgramData hash receipts are user data and are never consumed by an
    # elevated install. Obsolete files remain protected until full uninstall.

    $qos = @()
    if (Get-Command Get-NetQosPolicy -ErrorAction SilentlyContinue) {
        foreach ($store in @('ActiveStore', $null)) {
            $query = @{ ErrorAction = 'SilentlyContinue' }
            if ($store) { $query.PolicyStore = $store }
            $qos += @(Get-NetQosPolicy @query | Where-Object { $_.Name -like 'BubblePlay-StreamLab-*' -or $_.Name -like 'BubblePlayLab-*' } |
                    ForEach-Object { [pscustomobject]@{ Name = $_.Name; Store = $store } })
        }
    }
    if ($qos.Count -eq 0) { Add-Step 'qos' 'unchanged' 'No Stream Lab QoS policies present.'; return }
    if ($PSCmdlet.ShouldProcess(($qos.Name -join ', '), 'Remove leftover Stream Lab QoS policies')) {
        foreach ($policy in $qos) {
            $remove = @{ Name = $policy.Name; Confirm = $false; ErrorAction = 'SilentlyContinue' }
            if ($policy.Store) { $remove.PolicyStore = $policy.Store }
            Remove-NetQosPolicy @remove
        }
        Add-Step 'qos' 'done' "Removed: $($qos.Name -join ', ')."
    }
    else { Add-Step 'qos' 'planned' "Remove: $($qos.Name -join ', ')." }
}

# Only protected code reaches task/policy registration. No user configuration,
# service-data directory or receipt path is read or written in this phase.
function Invoke-MachineSteps([bool]$ConfigNeedsMachine) {
    Assert-ProtectedFiles
    if ($AppOnly) { return }
    Stop-AgentProcesses
    Install-Agent
    Register-AgentTask
    Register-SecureTask
    Install-AdminModeKey
    Register-AdminModeOffTask
    if (-not $AgentOnly) { Register-LogonTask }
    Remove-LegacyElevated
    if (-not $AgentOnly) { Remove-BubblePlayServices }
    # Remove every obsolete task action, including temporary legacy tray launch.
    if ((Test-Task $LaunchTaskName) -and $PSCmdlet.ShouldProcess("$TaskPath$LaunchTaskName", 'Remove old tray launch task')) {
        Unregister-ScheduledTask -TaskPath $TaskPath -TaskName $LaunchTaskName -Confirm:$false
    }
}

function Invoke-ElevatedMachinePhase([Collections.Generic.List[string]]$Work, [hashtable]$Sources) {
    $summary = 'One UAC prompt: ' + ($Work -join '; ')
    if (-not $PSCmdlet.ShouldProcess($MachineDir, $summary)) {
        Add-Step 'elevate' 'planned' $summary
        return
    }
    # Agent repair must not elevate a source/downloaded script. Full setup uses
    # the explicitly selected package as its initial trusted bootstrap only.
    # The elevated child never runs from the folder the user picked: it runs a private copy that only the user,
    # SYSTEM and the administrators can write (the copy is checked and removed again below).
    $stage = $null
    $script = Join-Path $MachineDir 'setup-tray.ps1'
    if ($AgentOnly) { Assert-ProtectedFiles }
    else { $stage = New-StagedPackage $Sources $PSScriptRoot; $script = Join-Path $stage 'setup-tray.ps1' }
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$script`"", '-MachinePhase')
    if ($AgentOnly) { $arguments += '-AgentOnly' }
    else {
        $arguments += @('-SourceDir', "`"$stage`"")
        if ($AppOnly) { $arguments += '-AppOnly' }
    }
    if ($SkipAgent) { $arguments += '-SkipAgent' }
    if ($KeepServices) { $arguments += '-KeepServices' }
    Add-Step 'elevate' 'running' $summary
    try { $child = Start-Process -FilePath $PowerShellExe -ArgumentList $arguments -Verb RunAs -Wait -PassThru -WindowStyle Hidden }
    catch { throw "The administrator prompt was declined or failed: $($_.Exception.Message)" }
    finally { if ($stage) { $reason = Get-SetupFailureNote $stage; Remove-SafeTree $stage } }
    if ($child.ExitCode -ne 0) {
        $state = Get-InstallIncompleteText
        $note = if ($state) { " BubblePlay is marked incomplete and will not start until setup has run to the end ($state)." } elseif ($reason) { " The previous files are in place; the install failed because: $reason." } else { ' The previous files are in place.' }
        throw "The elevated install failed (exit code $($child.ExitCode)).$note Files are replaced one by one; on a failure the old ones are put back and any that cannot be restored are reported in the marker. Run setup again. There is no rollback of later registration steps: to go back, run setup from the older release package."
    }
    Add-Step 'elevate' 'done' 'Protected machine install completed.'
}

try {
    Assert-FixedInstallPath
    if ($MachinePhase -or ($AgentOnly -and $IsElevated)) {
        Assert-InteractiveUserMatches
        if (-not $IsElevated -and -not $IsWhatIf) {
            $refused = $true
            throw '-MachinePhase must run elevated.'
        }
        if ($ProtectedPhase -or $AgentOnly) {
            if (-not (Test-SamePath $PSCommandPath (Join-Path $MachineDir 'setup-tray.ps1'))) {
                throw 'Privileged repair/registration must run the protected Program Files setup script.'
            }
            $SourceDir = $MachineDir
            $AppDir = $null
            Assert-ProtectedFiles
            Invoke-MachineSteps $false
        }
        else {
            # Initial package trust boundary. Read/validate/copy source exactly
            # here; everything executed after the copy lives in Program Files.
            $sources = Get-PackageSources
            if ($AppOnly -and -not (Test-Path -LiteralPath (Join-Path $MachineDir 'setup-tray.ps1') -PathType Leaf)) { throw 'Run full setup before -AppOnly.' }
            Stop-AgentProcesses
            if (-not $AppOnly) { Remove-BubblePlayServices }
            Install-MachineFiles $sources
            if (-not $IsWhatIf) {
                $protected = Join-Path $MachineDir 'setup-tray.ps1'
                $parameters = @{ MachinePhase = $true; ProtectedPhase = $true; SourceDir = $MachineDir; NoLaunch = $true }
                if ($SkipAgent) { $parameters.SkipAgent = $true }
                if ($KeepServices) { $parameters.KeepServices = $true }
                if ($AppOnly) { $parameters.AppOnly = $true }
                & $protected @parameters
                Clear-InstallIncomplete; Remove-InstallLeftovers; Remove-ObsoleteBinaries @($sources.Keys)
            }
        }
    }
    else {
        if ($IsElevated) {
            $refused = $true
            throw 'Run setup from a normal desktop PowerShell. Only the machine child may run elevated.'
        }
        Assert-InteractiveUserMatches
        if ($AgentOnly) {
            $SourceDir = $MachineDir
            Assert-ProtectedFiles
            $work = Get-MachineWork $false
            if ($work.Count) { Invoke-ElevatedMachinePhase $work $null }
            else { Add-Step 'agent' 'unchanged' 'Protected helpers and their tasks are current.' }
        }
        else {
            if (-not $AppOnly) {
                # Capture before config creation or the machine copy would make
                # every fresh install look like an update.
                $existingUserInstall = Test-UserInstallExists
                $configState = Update-HostConfig
                if ($configState -eq 'machine') { throw 'The legacy service config is unreadable as this user. Supply -WorkerUrl and -Token; elevation never reads or writes user configuration.' }
            }
            $sources = $null
            try { $sources = Get-PackageSources }
            catch { if ($IsWhatIf) { Add-Step 'package' 'blocked' $_.Exception.Message } else { throw } }
            # A per-user install being migrated has its own tray, which could restart helpers while they are
            # replaced: stop it first. An existing machine install is stopped by the elevated phase after the
            # UAC prompt, so a declined prompt changes nothing and the host keeps running.
            $trayWasRunning = [bool](Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Test-InstalledTrayPath $_.Path) })
            if (@(Get-Process bubbleplay_tray -ErrorAction SilentlyContinue | Where-Object { $_.Path -and (Test-SamePath $_.Path (Join-Path $LegacyUserDir 'bubbleplay_tray.exe')) }).Count) { Stop-RunningTray }
            $work = Get-MachineWork $false
            Invoke-ElevatedMachinePhase $work $sources
            Stop-RunningTray
            if (-not $IsWhatIf) {
                Assert-ProtectedFiles
                foreach ($relative in $sources.Keys) {
                    if ((Get-Sha256 (Join-Path $MachineDir $relative)) -ne (Get-Sha256 $sources[$relative])) { throw "Protected package verification failed: $relative" }
                }
            }
            if (-not $AppOnly) {
                Set-UserRegistration $existingUserInstall
                if ($sources) { Remove-LegacyUserFiles $sources }
                # Leftovers of the old per-user layout: the elevated-host heartbeat, and the rollback probation
                # state, whose previous\ host no longer exists (updates have no automatic rollback).
                foreach ($staleName in 'elevated-runner.json', 'update-state.json') {
                    $stale = Join-Path $DataDir $staleName
                    if ((Test-Path -LiteralPath $stale) -and $PSCmdlet.ShouldProcess($stale, 'Delete stale legacy state')) { Remove-Item -LiteralPath $stale -Force }
                }
            }
            Start-Tray
        }
    }
    $receipt.result = if ($IsWhatIf) { 'planned' } else { 'success' }
}
catch {
    $receipt.result = 'failed'
    $receipt.error = $_.Exception.Message
    # A remote user must not be left without a host: bring back the tray that was running before the failure.
    if ($trayWasRunning -and -not $IsWhatIf -and -not $NoLaunch -and -not (Test-Path -LiteralPath (Get-InstallMarkerPath))) { Restore-Tray }
    throw
}
finally {
    # Machine phases never follow LOCALAPPDATA, config or receipt paths.
    if (-not $refused -and -not $MachinePhase -and -not $IsElevated) { Write-Receipt }
}
