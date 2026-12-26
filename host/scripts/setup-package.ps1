#Requires -Version 5.1
<#
.SYNOPSIS
    Package-trust helpers of setup-tray.ps1, dot-sourced at its start in every phase: who may change a
    package folder, ACL findings, the
    install-incomplete marker, the collecting rollback of a failed file swap and the TrayAtLogon task.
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

# The write-class rights of $Mask that this account is actually granted on $Path, found by opening the object
# with each one (nothing is read or changed). Used where the DACL itself cannot be read: the access check
# answers for this account whatever the DACL says. A sharing violation (error 32) comes after a passed access
# check, so it counts as granted; access denied (5) and anything else do not.
function Get-OpenableWriteRights([string]$Path, [int64]$Mask) {
    if (-not ('BubblePlaySetup.AccessProbe' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace BubblePlaySetup {
    public static class AccessProbe {
        [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        static extern IntPtr CreateFileW(string name, uint access, uint share, IntPtr security, uint disposition, uint flags, IntPtr template);
        [DllImport("kernel32.dll")]
        static extern bool CloseHandle(IntPtr handle);
        public static bool Granted(string path, uint access) {
            // BACKUP_SEMANTICS (directories) | OPEN_REPARSE_POINT (never follow a link); share read, write and delete.
            IntPtr handle = CreateFileW(path, access, 7, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero);
            if (handle != (IntPtr)(-1)) { CloseHandle(handle); return true; }
            return Marshal.GetLastWin32Error() == 32;
        }
    }
}
'@
    }
    $rights = [ordered]@{ WriteData = 0x2; AppendData = 0x4; WriteExtendedAttributes = 0x10; DeleteSubdirectoriesAndFiles = 0x40; WriteAttributes = 0x100; Delete = 0x10000; ChangePermissions = 0x40000; TakeOwnership = 0x80000 }
    return , @($rights.Keys | Where-Object { ($Mask -band $rights[$_]) -ne 0 -and [BubblePlaySetup.AccessProbe]::Granted($Path, [uint32]$rights[$_]) })
}

# -EffectiveOnly (package source check) skips inherit-only entries (they apply to children, not to this object)
# and AppContainer/capability SIDs (S-1-15-2-*, S-1-15-3-*: sandboxed apps, not users or groups).
# -ProbeWhenUnreadable: an entry whose DACL this account may not read (no READ_CONTROL, typical of old
# SYSTEM-only files) is judged by the write rights this account can actually obtain on it, instead of
# failing. Only for the installed tree, whose full ACLs the elevated child has already checked; the package
# source check keeps failing on an unreadable ACL, since it has nobody else to vouch for it.
function Get-AclWriteFindings([string]$Path, [int64]$Mask, [string[]]$Trusted, [switch]$EffectiveOnly, [switch]$ProbeWhenUnreadable) {
    $findings = @()
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { $findings += "$Path is a reparse point" }
    try { $acl = Get-Acl -LiteralPath $Path -ErrorAction Stop }
    catch {
        $denied = $false
        for ($e = $_.Exception; $e; $e = $e.InnerException) { if ($e -is [UnauthorizedAccessException]) { $denied = $true } }
        if (-not ($denied -and $ProbeWhenUnreadable)) { throw }
        foreach ($right in (Get-OpenableWriteRights $Path $Mask)) { $findings += "$Path cannot be read by this account, which can open it with $right access" }
        return , $findings
    }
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

function Get-UnsafeAclFindings([string]$Path) { Get-AclWriteFindings $Path (Get-WriteMask) $TrustedSids -ProbeWhenUnreadable }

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

# Which layout this run installs: per-user (LOCALAPPDATA\Programs\BubblePlay, nothing elevated) or the protected
# Program Files one. Explicit -PerUser / -AdminMode win; otherwise an existing install keeps its layout (protected
# first, so an old script install is never moved by an update) and a first script install stays protected, as before.
# Only the unelevated parent decides; the elevated child always works on the protected layout.
function Test-UserMode {
    if ($MachinePhase -or $IsElevated) { return $false }
    if ($PerUser -and ($AdminMode -or $AgentOnly -or $AppOnly)) { throw '-PerUser cannot be combined with -AdminMode, -AgentOnly or -AppOnly.' }
    if ($PerUser) { return $true }
    if ($AdminMode -or $AgentOnly -or $AppOnly) { return $false }
    $machine = Test-Path -LiteralPath (Join-Path $MachineDir 'bubbleplay_tray.exe')
    return (-not $machine) -and (Test-Path -LiteralPath (Join-Path $env:LOCALAPPDATA 'Programs\BubblePlay\bubbleplay_tray.exe'))
}

# Elevated step of -AdminMode: Admin mode on, through the protected secure helper (the same command the tray runs).
# It needs the console user's own elevated session; where that is not given (a service session) it stays off with a
# warning and Settings turns it on.
function Enable-AdminMode {
    if (-not $AdminMode -or $SkipAgent) { return }
    if (-not $PSCmdlet.ShouldProcess($AdminModeKey, 'Switch Admin mode on')) { Add-Step 'admin-mode' 'planned' 'Switch Admin mode on.'; return }
    $child = Start-Process -FilePath $HelperExe -ArgumentList '--set-admin-mode on' -WorkingDirectory $AgentDir -Wait -PassThru -WindowStyle Hidden
    if ($child.ExitCode -eq 0) { Add-Step 'admin-mode' 'done' 'Admin mode is on.' }
    else { Add-Step 'admin-mode' 'warning' "Admin mode stays off (the helper returned $($child.ExitCode)); turn it on in Settings." }
}

# Whether a named mutex of this desktop session exists; one that cannot be opened counts.
function Test-NamedMutex([string]$Name) {
    $mutex = $null
    try { if ([Threading.Mutex]::TryOpenExisting($Name, [ref]$mutex)) { $mutex.Dispose(); return $true } }
    catch [UnauthorizedAccessException] { return $true }
    return $false
}

# A running session (the app as viewer, or the tray hosting) holds one of these mutexes.
function Test-SessionActive { (Test-NamedMutex 'Local\BubblePlay.App.ViewerSession') -or (Test-NamedMutex 'Local\BubblePlay.Tray.HostSession') }

# Setup stops nothing during a session, so that the administrator prompt can be approved through it: it waits until no
# session has run for a while (a short network drop ends one and brings it back). Without a session and without a
# running tray or app nothing can start one. Returns whether the tray was online while it waited.
function Wait-SessionEnd {
    if ($IsWhatIf) { return $false }
    $quietSeconds = 15; $limitSeconds = 1800
    if (-not (Test-SessionActive) -and -not (Get-Process bubbleplay_tray, bubbleplay_app -ErrorAction SilentlyContinue)) { return $false }
    $clock = [Diagnostics.Stopwatch]::StartNew(); $since = $null; $online = $false
    while ($true) {
        $now = $clock.Elapsed.TotalSeconds
        if (Test-SessionActive) { $since = $null; $online = $false }
        else {
            if ($null -eq $since) { $since = $now }
            if (Test-NamedMutex 'Local\BubblePlay.Tray.RelayOnline') { $online = $true }
            if ($now - $since -ge $quietSeconds) { return $online }
        }
        if ($now -ge $limitSeconds) { throw (Get-SetupOutcomeText 'session-timeout') }
        Start-Sleep -Seconds 1
    }
}

# Outcomes that setup reports in exactly these words.
function Get-SetupOutcomeText([string]$Outcome) {
    switch ($Outcome) {
        'session-timeout' { return 'The BubblePlay session did not end within 30 minutes. Nothing was changed; end the session and install again.' }
        'offline' { return 'The new version did not come online.' }
        'unconfirmed' { return 'The new version was installed but was not confirmed online.' }
        default { throw "Unknown setup outcome $Outcome." }
    }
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

# A marker that stays would keep BubblePlay from starting, so a file that is briefly in use is tried again.
function Clear-InstallIncomplete {
    $marker = Get-InstallMarkerPath
    for ($i = 0; Test-Path -LiteralPath $marker; $i++) {
        if ($i -eq 20) { throw "The install marker $marker could not be removed." }
        if ($i) { Start-Sleep -Milliseconds 250 }
        Remove-Item -LiteralPath $marker -Force -ErrorAction SilentlyContinue
    }
}

# What the marker says, for messages in the unelevated parent (the hidden elevated child cannot show text).
function Get-InstallIncompleteText {
    $marker = Get-InstallMarkerPath
    if (-not (Test-Path -LiteralPath $marker -PathType Leaf)) { return $null }
    try { $state = Get-Content -LiteralPath $marker -Raw | ConvertFrom-Json; return "$($state.state): $($state.detail)" } catch { return 'unreadable marker' }
}

# The elevated child cannot show text, and the marker is gone after a full restore. It leaves the reason in its
# verified copy; the elevation bootstrap (setup-stage.ps1) hands it to the parent.
function Set-SetupFailureNote([string]$Text) {
    if (-not $SourceDir -or (Test-SamePath $SourceDir $MachineDir)) { return }
    try { [IO.File]::WriteAllText((Join-Path $SourceDir 'setup-failure.txt'), $Text, [Text.UTF8Encoding]::new($false)) } catch { Write-Verbose "could not leave the failure note: $($_.Exception.Message)" }
}

function Get-SetupFailureNote([string]$Stage) {
    $note = Join-Path $Stage 'setup-failure.txt'
    if ($Stage -and (Test-Path -LiteralPath $note -PathType Leaf)) { return (Get-Content -LiteralPath $note -Raw).Trim() }
    return $null
}

# Binaries of the retired service-mode layout that older installs left directly in the install root. A fixed
# list, only files directly in $MachineDir, never anything the current package ships, never a reparse point.
# A file that cannot be deleted (running, locked) is reported and left; it never fails setup.
function Remove-ObsoleteBinaries([string[]]$Shipped) {
    foreach ($name in 'bubbleplay_agent.exe', 'bubbleplay_broker.exe', 'bubbleplay_input_proxy.exe', 'bubbleplay_lab_helper.exe', 'bubbleplay_transport.exe') {
        if ($Shipped -contains $name) { continue }
        $path = Join-Path $MachineDir $name
        try {
            $item = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
            if (-not $item -or $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { continue }
            Remove-Item -LiteralPath $path -Force -ErrorAction Stop
        }
        catch { Write-Warning "Obsolete file $path was not removed: $($_.Exception.Message)" }
    }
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

# Pure check of a scheduled-task object, so the registration contract is testable without a live task.
# Priority 4 is normal process priority (the default 7 would run the streaming host below normal); the
# host is the tray's child, so no time limit, no battery/idle stops, and a missed logon start still runs.
# Returns the first failing check with the value found ("name is 'value'"), or $null when every check holds.
# setup-tray.ps1 runs in strict mode: a property a real task object lacks throws here (and is reported by
# the caller), it does not read as $null. The idle-end switch lives in Settings.IdleSettings, not Settings.
function Get-LogonTaskObjectProblem($Task, [string]$ExpectedSid, [string]$ExpectedExe) {
    if (-not $Task) { return 'the task does not exist' }
    $actions = @($Task.Actions); $triggers = @($Task.Triggers)
    if ($actions.Count -ne 1) { return "action count is '$($actions.Count)'" }
    if ($triggers.Count -ne 1) { return "trigger count is '$($triggers.Count)'" }
    $trigger = $triggers[0]; $settings = $Task.Settings; $principal = $Task.Principal
    $checks = [ordered]@{
        'trigger type'               = @(($trigger.CimClass.CimClassName -eq 'MSFT_TaskLogonTrigger'), $trigger.CimClass.CimClassName)
        'trigger enabled'            = @([bool]$trigger.Enabled, $trigger.Enabled)
        'trigger user'               = @((Test-AccountMatchesSid $trigger.UserId $ExpectedSid), $trigger.UserId)
        'principal user'             = @((Test-AccountMatchesSid $principal.UserId $ExpectedSid), $principal.UserId)
        'run level'                  = @(($principal.RunLevel -eq 'Limited'), $principal.RunLevel)
        'logon type'                 = @(($principal.LogonType -eq 'Interactive'), $principal.LogonType)
        'action path'                = @((Test-SamePath $actions[0].Execute $ExpectedExe), $actions[0].Execute)
        'action arguments'           = @((-not $actions[0].Arguments), $actions[0].Arguments)
        'priority'                   = @(($settings.Priority -eq 4), $settings.Priority)
        'execution time limit'       = @(($settings.ExecutionTimeLimit -eq 'PT0S'), $settings.ExecutionTimeLimit)
        'disallow start on battery'  = @((-not $settings.DisallowStartIfOnBatteries), $settings.DisallowStartIfOnBatteries)
        'stop on battery'            = @((-not $settings.StopIfGoingOnBatteries), $settings.StopIfGoingOnBatteries)
        'stop at idle end'           = @((-not $settings.IdleSettings.StopOnIdleEnd), $settings.IdleSettings.StopOnIdleEnd)
        'start when available'       = @([bool]$settings.StartWhenAvailable, $settings.StartWhenAvailable)
        'multiple instances'         = @(($settings.MultipleInstances -eq 'IgnoreNew'), $settings.MultipleInstances)
    }
    foreach ($name in $checks.Keys) { if (-not $checks[$name][0]) { return "$name is '$($checks[$name][1])'" } }
    return $null
}

function Test-LogonTaskObject($Task, [string]$ExpectedSid, [string]$ExpectedExe) { -not (Get-LogonTaskObjectProblem $Task $ExpectedSid $ExpectedExe) }

# Why the registered task is not as expected ($null when it is): a failed check, a missing task, or the
# exception the check itself threw. Never a bare false.
function Get-LogonTaskCurrentProblem {
    try {
        $task = Get-ScheduledTask -TaskPath $TaskPath -TaskName $LogonTaskName -ErrorAction Stop
        $problem = Get-LogonTaskObjectProblem $task $UserSid $TrayExe
        if ($problem) { return $problem }
        $scheduler = New-Object -ComObject Schedule.Service
        $scheduler.Connect()
        $sddl = $scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($LogonTaskName).GetSecurityDescriptor(4)
        if (-not (Test-SecureTaskDacl $sddl)) { return "DACL is '$sddl' (only SYSTEM and Administrators may hold more than read+execute; the user needs read+execute)" }
        return $null
    }
    catch { return "the check threw $($_.Exception.GetType().Name): $($_.Exception.Message)" }
}

function Test-LogonTaskCurrent { -not (Get-LogonTaskCurrentProblem) }

# Text for the unelevated parent when the hidden elevated child failed: every reason it has, exit code first.
function Format-ElevatedFailure([int]$ExitCode, $MarkerState, $Reason) {
    # A timeout and a rollback already say what happened and what is installed now.
    if (-not $MarkerState -and $Reason -and ($Reason -ceq (Get-SetupOutcomeText 'session-timeout') -or $Reason.Contains('The previous version is back.'))) { return $Reason }
    $text = "The elevated install failed (exit code $ExitCode)."
    if ($Reason) { $text += " Reason: $Reason." }
    if ($MarkerState) { $text += " BubblePlay is marked incomplete and will not start until setup has run to the end ($MarkerState)." }
    else { $text += ' The previous files are in place.' }
    return "$text A failed update of a working install puts the old files back; any that cannot be restored are named in the marker. Run setup again."
}

# The pieces of the logon task, shared by registration and by the test that builds a real task object from them.
function Get-LogonTaskParts {
    @{
        Action    = New-ScheduledTaskAction -Execute $TrayExe -WorkingDirectory $InstallDir
        Trigger   = New-ScheduledTaskTrigger -AtLogOn -User $UserName
        Principal = New-ScheduledTaskPrincipal -UserId $UserName -LogonType Interactive -RunLevel Limited
        Settings  = New-ScheduledTaskSettingsSet -MultipleInstances IgnoreNew -ExecutionTimeLimit ([TimeSpan]::Zero) `
            -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -DontStopOnIdleEnd -StartWhenAvailable -Priority 4
    }
}

function Register-LogonTask {
    $fullName = "$TaskPath$LogonTaskName"
    if (-not $PSCmdlet.ShouldProcess($fullName, "Register the logon task that starts the tray for $UserName")) {
        Add-Step 'logon-task' 'planned' "Register $fullName -> `"$TrayExe`" (logon of $UserName, RunLevel Limited, normal priority, no time limit; user read+execute only)."
        return
    }
    if (-not (Test-Path -LiteralPath $TrayExe)) { throw "Missing $TrayExe." }
    $parts = Get-LogonTaskParts
    Register-ScheduledTask -TaskPath $TaskPath -TaskName $LogonTaskName @parts `
        -Description 'Starts the BubblePlay tray at logon (the HKCU Run entry stays as a second path; the tray runs once).' -Force | Out-Null
    $scheduler = New-Object -ComObject Schedule.Service
    $scheduler.Connect()
    $scheduler.GetFolder($TaskPath.TrimEnd('\')).GetTask($LogonTaskName).SetSecurityDescriptor((Get-SecureTaskSddl), 0)
    $problem = Get-LogonTaskCurrentProblem
    if ($problem) { throw "The $LogonTaskName task was registered but did not verify: $problem." }
    Add-Step 'logon-task' 'done' "Registered and verified $fullName for $UserName."
}

# Services of the retired service-mode layout: removed by setup (decision 25); the helpers live here so the
# elevated machine phase and the credential tests load them from the shared file.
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

# The log of the unelevated half, %LOCALAPPDATA%\BubblePlay\logs\setup.log.
function Write-SetupLog([string]$Text) {
    try {
        $logDir = Join-Path $env:LOCALAPPDATA 'BubblePlay\logs'
        [void](New-Item -ItemType Directory -Path $logDir -Force)
        Add-Content -LiteralPath (Join-Path $logDir 'setup.log') -Value ('{0:yyyy-MM-dd HH:mm:ss}  {1}' -f (Get-Date), $Text)
    }
    catch { Write-Verbose "could not write the setup log: $($_.Exception.Message)" }
}

# Every request for administrator rights in setup goes through here, so that setup says so in its log first,
# whatever the answer to the prompt turns out to be.
function Start-ElevatedPowerShell([string[]]$Arguments, [string]$Reason) {
    Write-SetupLog "Requesting administrator rights: $Reason"
    try { return Start-Process -FilePath $PowerShellExe -ArgumentList $Arguments -Verb RunAs -Wait -PassThru -WindowStyle Hidden }
    catch { throw "The administrator prompt was declined or failed: $($_.Exception.Message)" }
}
