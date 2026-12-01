#Requires -Version 5.1
<#
.SYNOPSIS
    Package-trust helpers of setup-tray.ps1, dot-sourced at its start in every phase: who may change a
    package folder, the admin-only staging copy the elevated child runs from, ACL findings, the
    install-incomplete marker and the collecting rollback of a failed file swap.
#>

# Write rights for a file or folder inside the package. An ancestor only matters if someone can replace or
# redirect the child: delete-child, change-DAC, take-ownership (creating new entries in C:\, a drive root or
# the direct parent is normal, the child already exists with its own ACL), so ancestors get the smaller mask.
function Get-WriteMask([switch]$ReplaceOnly) {
    $r = [Security.AccessControl.FileSystemRights]
    $replace = [int64]($r::DeleteSubdirectoriesAndFiles -bor $r::ChangePermissions -bor $r::TakeOwnership) -bor 0x40000000 -bor 0x10000000 # GENERIC_WRITE, GENERIC_ALL
    if ($ReplaceOnly) { return $replace }
    return $replace -bor [int64]($r::Delete -bor $r::WriteData -bor $r::AppendData -bor $r::WriteExtendedAttributes -bor $r::WriteAttributes)
}

# -EffectiveOnly (package source check) skips inherit-only entries (they apply to children, not to this object)
# and AppContainer/capability SIDs (S-1-15-2-*, S-1-15-3-*: sandboxed apps, not users or groups).
function Get-AclWriteFindings([string]$Path, [int64]$Mask, [string[]]$Trusted, [switch]$EffectiveOnly) {
    $findings = @()
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { $findings += "$Path is a reparse point" }
    $acl = Get-Acl -LiteralPath $Path
    $owner = $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value
    if ($Trusted -notcontains $owner) { $findings += "$Path owner $owner is not SYSTEM/Administrators/TrustedInstaller" }
    foreach ($rule in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
        if ($rule.AccessControlType -ne 'Allow') { continue }
        if ($EffectiveOnly -and ($rule.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly)) { continue }
        $sid = $rule.IdentityReference.Value
        if ($EffectiveOnly -and $sid -match '^S-1-15-[23]-') { continue }
        # CREATOR OWNER only applies to objects owned by the (trusted) creator.
        if ($Trusted -contains $sid -or $sid -eq 'S-1-3-0') { continue }
        if (([int64]$rule.FileSystemRights -band $Mask) -ne 0) { $findings += "$Path grants $($rule.FileSystemRights) to $sid" }
    }
    return , $findings
}

function Get-UnsafeAclFindings([string]$Path) { Get-AclWriteFindings $Path (Get-WriteMask) $TrustedSids }

# The package files are copied and then run as administrator, so nobody but the user, SYSTEM and the
# administrators may be able to change them, their folders or the folders above them. Refuses network
# paths and volumes other than NTFS (no ACLs to trust). Names the folder in the error.
function Assert-TrustedPackageSources([hashtable]$Sources, [string[]]$Roots) {
    $folder = [IO.Path]::GetFullPath($Roots[0]).TrimEnd('\')
    $advice = 'Extract the package into your own user folder (for example under Downloads) and run setup from there.'
    $inside = @($Roots | Where-Object { $_ } | ForEach-Object { [IO.Path]::GetFullPath($_).TrimEnd('\') })
    $trusted = @($TrustedSids) + $UserSid
    $drives = @{}; $seen = @{}; $findings = @()
    foreach ($source in $Sources.Values) {
        $current = [IO.Path]::GetFullPath($source)
        if ($current.StartsWith('\\')) { throw "The package folder $folder is a network or device path, which is not accepted for an administrator install. $advice" }
        $root = [IO.Path]::GetPathRoot($current)
        if (-not $drives.ContainsKey($root)) {
            $drives[$root] = $true
            $drive = [IO.DriveInfo]::new($root)
            if ($drive.DriveType -eq 'Network' -or $drive.DriveFormat -ne 'NTFS') { throw "The package folder $folder is on a $($drive.DriveType) volume formatted $($drive.DriveFormat); only local NTFS volumes keep other users out. $advice" }
        }
        $first = $true
        while ($current) {
            if (-not $seen.ContainsKey($current)) {
                $seen[$current] = $true
                $part = $current
                $own = $first -or @($inside | Where-Object { $part.Length -ge $_.Length -and $part.StartsWith($_, [StringComparison]::OrdinalIgnoreCase) }).Count -gt 0
                $mask = if ($own) { Get-WriteMask } else { Get-WriteMask -ReplaceOnly }
                $findings += Get-AclWriteFindings $current $mask $trusted -EffectiveOnly
            }
            $first = $false
            $current = [IO.Path]::GetDirectoryName($current)
        }
    }
    if ($findings.Count) { throw "The package folder $folder can be changed by other users ($($findings[0])). $advice" }
}

# A private, admin-only copy of exactly the files setup installs (plus the setup scripts themselves). The
# elevated child runs from it, so nothing it executes or copies can be swapped by a standard user.
function New-StagedPackage([hashtable]$Sources, [string]$ScriptsDir) {
    $base = Join-Path $env:LOCALAPPDATA 'BubblePlay'
    [void][IO.Directory]::CreateDirectory($base)
    foreach ($old in @(Get-ChildItem -LiteralPath $base -Directory -Filter 'setup-*' -Force -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^setup-[0-9a-f]{32}$' -and $_.LastWriteTime -lt (Get-Date).AddDays(-1) })) {
        try { Remove-SafeTree $old.FullName } catch { Write-Verbose "Could not remove the old setup copy $($old.FullName)." }
    }
    $stage = Join-Path $base ('setup-' + [Guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory($stage)
    $acl = Get-Acl -LiteralPath $stage
    $acl.SetAccessRuleProtection($true, $false)
    foreach ($rule in @($acl.GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]))) { [void]$acl.RemoveAccessRule($rule) }
    foreach ($sid in @($UserSid, 'S-1-5-18', 'S-1-5-32-544')) {
        $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]$sid, 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow'))
    }
    Set-Acl -LiteralPath $stage -AclObject $acl
    $files = @{}
    foreach ($relative in $Sources.Keys) { $files[$relative] = $Sources[$relative] }
    foreach ($name in 'setup-tray.ps1', 'setup-package.ps1') { if (-not $files.ContainsKey($name)) { $files[$name] = Join-Path $ScriptsDir $name } }
    foreach ($relative in $files.Keys) {
        $target = Join-Path $stage $relative
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $target))
        [IO.File]::Copy($files[$relative], $target, $false)
    }
    return $stage
}

# Install-state marker in the install folder: written when the file swap starts and removed only after
# every step (agent included) worked. The tray, the admin agent and the secure helper refuse to start
# while it exists (host/src/install_guard.rs); running setup again to the end clears it.
function Get-InstallMarkerPath { Join-Path $MachineDir 'install-incomplete.json' }

function Set-InstallIncomplete([string]$State, [string]$Detail = '') {
    $marker = Get-InstallMarkerPath
    $json = [ordered]@{ state = $State; detail = $Detail; at = [DateTime]::UtcNow.ToString('o') } | ConvertTo-Json
    [IO.File]::WriteAllText($marker, $json, [Text.UTF8Encoding]::new($false))
    Reset-ToInheritedAcl $marker
}

function Clear-InstallIncomplete { Remove-Item -LiteralPath (Get-InstallMarkerPath) -Force -ErrorAction SilentlyContinue }

# What the marker says, for messages in the unelevated parent (the hidden elevated child cannot show text).
function Get-InstallIncompleteText {
    $marker = Get-InstallMarkerPath
    if (-not (Test-Path -LiteralPath $marker -PathType Leaf)) { return $null }
    try { $state = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json; return "$($state.state): $($state.detail)" } catch { return 'unreadable marker' }
}

# The elevated child cannot show text, and the marker is gone after a full restore. It leaves the reason in its
# private package copy, which the parent reads before it removes that copy.
function Set-SetupFailureNote([string]$Text) {
    if (-not $SourceDir -or (Test-SamePath $SourceDir $MachineDir)) { return }
    try { [IO.File]::WriteAllText((Join-Path $SourceDir 'setup-failure.txt'), $Text, [Text.UTF8Encoding]::new($false)) } catch { Write-Verbose "could not leave the failure note: $($_.Exception.Message)" }
}

function Get-SetupFailureNote([string]$Stage) {
    $note = Join-Path $Stage 'setup-failure.txt'
    if ($Stage -and (Test-Path -LiteralPath $note -PathType Leaf)) { return (Get-Content -LiteralPath $note -Raw).Trim() }
    return $null
}

# After a verified install with the marker cleared: backups and staged copies that an earlier failed run left behind.
function Remove-InstallLeftovers {
    if (-not (Test-Path -LiteralPath $MachineDir -PathType Container)) { return }
    Get-ChildItem -LiteralPath $MachineDir -Recurse -Force -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^[.](previous|install)-[0-9a-f]{32}[.]tmp$' -and -not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) } |
        ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
}

# Puts every swapped file back, newest first. Tries every file, never stops at the first error, and
# returns the failures (empty when the previous installation is fully back).
function Restore-Swaps($Swaps) {
    $failed = @()
    for ($i = $Swaps.Count - 1; $i -ge 0; $i--) {
        $swap = $Swaps[$i]
        if ($swap.Placed) {
            try { Remove-Item -LiteralPath $swap.Target -Force } catch { $failed += "$($swap.Target) ($($_.Exception.Message))" }
        }
        if ($swap.Backup -and (Test-Path -LiteralPath $swap.Backup)) {
            try { Move-Item -LiteralPath $swap.Backup -Destination $swap.Target -Force } catch { $failed += "$($swap.Target) ($($_.Exception.Message))" }
        }
    }
    return $failed
}
