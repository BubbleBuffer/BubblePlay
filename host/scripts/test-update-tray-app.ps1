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
# The setup scripts share functions: the package-trust helpers live in setup-package.ps1.
$asts = foreach ($file in 'setup-tray.ps1', 'setup-package.ps1', 'setup-stage.ps1', 'setup-machine.ps1') {
    $tokens = $null; $errors = $null
    $parsed = [Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot $file), [ref]$tokens, [ref]$errors)
    if ($errors.Count) { throw "$file has syntax errors." }
    $parsed
}
$names = 'Assert-NoReparse', 'Get-SafeTreeFiles', 'Remove-SafeTree', 'Test-AppPayloadPath', 'Get-PackageSources', 'Install-MachineFiles', 'Add-Swap', 'Get-Sha256', 'Get-Sha256OrNull', 'ConvertTo-Hex', 'Test-SamePath',
'Get-WriteMask', 'Get-OpenableWriteRights', 'Get-AclWriteFindings', 'Assert-TrustedPackageSources', 'New-StagedPackage', 'Copy-HashedFile', 'Get-BytesSha256', 'Assert-StagedInventory', 'Get-ElevationBootstrap', 'Restore-Swaps', 'Get-InstallMarkerPath', 'Set-InstallIncomplete', 'Clear-InstallIncomplete', 'Get-InstallIncompleteText', 'Set-SetupFailureNote', 'Get-SetupFailureNote', 'Remove-InstallLeftovers', 'Remove-ObsoleteBinaries'
foreach ($name in $names) {
    $node = $asts | ForEach-Object { $_.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true) } | Select-Object -First 1
    if (-not $node) { throw "Missing tested function $name." }
    Invoke-Expression $node.Extent.Text
}
function Assert([bool]$Condition, [string]$Message) { if (-not $Condition) { throw $Message } }
$TrustedSids = @('S-1-5-18', 'S-1-5-32-544', 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464')
$UserSid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
# The temp root itself may grant other accounts access (sandbox users, for example); it is not under test, so
# whoever its ACL (and its parents') already names counts as trusted here. The fixtures below add their own entries.
for ($ancestor = $tempRoot; $ancestor; $ancestor = [IO.Path]::GetDirectoryName($ancestor)) {
    $TrustedSids += @((Get-Acl -LiteralPath $ancestor).GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) | ForEach-Object { $_.IdentityReference.Value })
}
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

    # The elevated child must not run from, or copy out of, a folder that other users can write.
    $open = Join-Path $fixture 'open'; $closed = Join-Path $fixture 'closed'
    foreach ($folder in $open, $closed) { [void][IO.Directory]::CreateDirectory($folder); [IO.File]::WriteAllText((Join-Path $folder 'tool.bin'), 'synthetic') }
    $acl = Get-Acl -LiteralPath $open
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]'S-1-5-32-546', 'Modify', 'ContainerInherit, ObjectInherit', 'None', 'Allow'))
    Set-Acl -LiteralPath $open -AclObject $acl
    Assert-TrustedPackageSources @{ 'tool.bin' = (Join-Path $closed 'tool.bin') } @($closed)
    $refused = $null
    try { Assert-TrustedPackageSources @{ 'tool.bin' = (Join-Path $open 'tool.bin') } @($open) } catch { $refused = $_.Exception.Message }
    Assert ($refused -like "*$open*can be changed by other users*") 'A package folder writable by another group is refused and named.'
    # Ancestors count only for rights that replace or redirect the child. Extra accounts on a parent (a sandbox
    # AppContainer with full control, add-subfolder) must not refuse the folder; delete-child must.
    $parent = Join-Path $fixture 'parent'; $child = Join-Path $parent 'child'
    [void][IO.Directory]::CreateDirectory($child); [IO.File]::WriteAllText((Join-Path $child 'tool.bin'), 'synthetic')
    $sources = @{ 'tool.bin' = (Join-Path $child 'tool.bin') }
    $acl = Get-Acl -LiteralPath $parent
    $sandbox = [Security.Principal.SecurityIdentifier]'S-1-15-3-1-2-3-4-5-6-7'; $guests = [Security.Principal.SecurityIdentifier]'S-1-5-32-546'
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($sandbox, 'FullControl', 'None', 'None', 'Allow'))
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($guests, 'CreateDirectories', 'None', 'None', 'Allow'))
    Set-Acl -LiteralPath $parent -AclObject $acl
    Assert-TrustedPackageSources $sources @($child)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new($guests, 'DeleteSubdirectoriesAndFiles', 'None', 'None', 'Allow'))
    Set-Acl -LiteralPath $parent -AclObject $acl
    $refused = $null
    try { Assert-TrustedPackageSources $sources @($child) } catch { $refused = $_.Exception.Message }
    Assert ($refused -like '*can be changed by other users*') 'An account that can delete children of an ancestor is refused.'
    $refused = $null
    try { Assert-TrustedPackageSources @{ 'tool.bin' = '\\server\share\tool.bin' } @('\\server\share') } catch { $refused = $_.Exception.Message }
    Assert ($refused -like '*network or device path*') 'A network path is refused.'
    # The staging copy holds only the selected files and no entry for other users, so it passes the same check.
    $savedLocal = $env:LOCALAPPDATA; $env:LOCALAPPDATA = Join-Path $fixture 'local'
    try { $staged = New-StagedPackage @{ 'tool.bin' = (Join-Path $closed 'tool.bin') } $PSScriptRoot } finally { $env:LOCALAPPDATA = $savedLocal }
    $stage = $staged.Dir
    $manifestLines = (Get-Content -LiteralPath (Join-Path $stage 'stage-manifest.txt') -Raw).Trim().Split("`n")
    Assert ((Get-BytesSha256 ([IO.File]::ReadAllBytes((Join-Path $stage 'stage-manifest.txt')))) -eq $staged.ManifestSha256) 'The manifest hash handed to the elevated side is the hash of the manifest file.'
    Assert (@($manifestLines | Where-Object { $_ -like "*`ttool.bin" }).Count -eq 1) 'The manifest lists the staged file with its hash.'
    # The bootstrap carries its values as literals: quotes in a path cannot end the literal early.
    $text = Get-ElevationBootstrap "C:\Users\O'Neil\x" ('a' * 64) 'note-1' '-AppOnly'
    Assert ($text -like "*'C:\Users\O''Neil\x'*") 'A quote in the staging path is doubled inside the literal.'
    $tokens = $null; $errors = $null; [void][Management.Automation.Language.Parser]::ParseInput($text, [ref]$tokens, [ref]$errors)
    Assert ($errors.Count -eq 0) 'The bootstrap parses.'
    $refused = $null
    try { Assert-StagedInventory $stage @{ 'release-manifest.json' = @{ Sha256 = 'a' * 64; Size = 1 } } ('b' * 64) } catch { $refused = $_.Exception.Message }
    Assert ($refused -like '*does not match the installer*') 'A package whose manifest differs from the installer one is refused.'
    Assert ((Get-Acl -LiteralPath $stage).AreAccessRulesProtected) 'The staging folder does not inherit permissions.'
    Assert ((Get-AclWriteFindings $stage (Get-WriteMask) ($TrustedSids + $UserSid)).Count -eq 0) 'Only the user, SYSTEM and administrators can write the staging folder.'
    Assert ((Test-Path -LiteralPath (Join-Path $stage 'tool.bin')) -and (Test-Path -LiteralPath (Join-Path $stage 'setup-package.ps1'))) 'The staging copy has the files and the setup scripts.'

    # A file whose DACL this account may not read (an old SYSTEM-only file in the installed tree) must neither
    # fail the check nor pass it blindly: the package source check still fails, the installed-tree check
    # judges it by the write rights this account can obtain. OWNER RIGHTS with a narrow mask drops the
    # owner's implicit READ_CONTROL/WRITE_DAC; Administrators are left out and denied so an elevated runner cannot read it either.
    $locked = Join-Path $fixture 'locked'; [void][IO.Directory]::CreateDirectory($locked)
    $sealed = Join-Path $locked 'sealed.exe'; $writable = Join-Path $locked 'writable.exe'
    foreach ($file in $sealed, $writable) {
        [IO.File]::WriteAllText($file, 'synthetic')
        $acl = [Security.AccessControl.FileSecurity]::new()
        $acl.SetAccessRuleProtection($true, $false)
        $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]'S-1-5-18', 'FullControl', 'Allow'))
        $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]'S-1-3-4', 'ReadAttributes', 'Allow'))
        # An elevated runner (owner: Administrators) would still read its own file; deny it outright.
        foreach ($sid in $UserSid, 'S-1-5-32-544') { $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]$sid, 'ReadPermissions', 'Deny')) }
        if ($file -eq $writable) { $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]$UserSid, 'WriteData', 'Allow')) }
        Set-Acl -LiteralPath $file -AclObject $acl
    }
    # Seal the folder too: inherited rights on it (Administrators' delete-child) would count as delete rights on the files.
    $acl = Get-Acl -LiteralPath $locked
    $acl.SetAccessRuleProtection($true, $false)
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]'S-1-5-18', 'FullControl', 'ContainerInherit, ObjectInherit', 'None', 'Allow'))
    $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]$UserSid, 'ReadAndExecute', 'None', 'None', 'Allow'))
    Set-Acl -LiteralPath $locked -AclObject $acl
    $unreadable = $false
    try { $null = Get-Acl -LiteralPath $sealed -ErrorAction Stop } catch { $unreadable = $true }
    # A privileged token (some CI runners) can read any DACL; there the case cannot be built, so it is skipped.
    if ($unreadable) {
        $refused = $null
        try { $null = Get-AclWriteFindings $sealed (Get-WriteMask) $TrustedSids } catch { $refused = $_.Exception }
        Assert ($null -ne $refused) 'Without the probe an unreadable ACL still fails (the package source check relies on it).'
        Assert ((Get-AclWriteFindings $sealed (Get-WriteMask) $TrustedSids -ProbeWhenUnreadable).Count -eq 0) 'An unreadable ACL that gives this account no write right is not a finding.'
        $found = Get-AclWriteFindings $writable (Get-WriteMask) $TrustedSids -ProbeWhenUnreadable
        Assert (($found -join ' ') -like '*WriteData*') 'An unreadable ACL that lets this account write is a finding.'
    }
    else { Write-Warning 'Unreadable-ACL case skipped: this account can read the sealed fixture.' }

    # A failed update must restore the previous installation, never leave a half-copied one. The
    # permission steps are stubbed; the third move (the second file's swap) fails.
    function Assert-FixedInstallPath { }
    function Assert-ProtectedFiles { }
    function Get-UnsafeAclFindings { return , @() }
    function Reset-ToInheritedAcl { param($Path) }
    $UserBinaries = @(); $UserScripts = @(); $AppOnly = $false
    $ProgramFilesRoot = $fixture
    $MachineDir = Join-Path $fixture 'machine'
    $SourceDir = Join-Path $fixture 'stage'; New-Item -ItemType Directory -Path $SourceDir | Out-Null
    function Invoke-Install {
        [CmdletBinding(SupportsShouldProcess = $true)]
        param([hashtable]$Sources)
        $script:swapsMade = Install-MachineFiles $Sources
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
    Assert ($failure -like '*previous installation was restored*') "A failed update says it was restored: $failure"
    Assert (-not (Test-Path -LiteralPath (Get-InstallMarkerPath))) 'A fully restored update leaves no incomplete marker.'
    Assert ((Get-SetupFailureNote $SourceDir) -like '*injected failure*') 'A fully restored update still carries the failure to the parent.'
    foreach ($name in $names) { Assert ([IO.File]::ReadAllText((Join-Path $MachineDir $name)) -eq "old $name") "Failed update left the previous $name in place." }
    Assert (@(Get-ChildItem -LiteralPath $MachineDir -Force | Where-Object Name -like '.*.tmp').Count -eq 0) 'Failed update left no staged or backup files.'
    # A restore that cannot put one file back still tries the others, says so, and marks the install incomplete.
    $moves = 0
    function Move-Item { param($LiteralPath, $Destination, [switch]$Force) $script:moves++; if ($script:moves -eq 3 -or $script:moves -eq 4) { throw 'injected failure' }; Microsoft.PowerShell.Management\Move-Item @PSBoundParameters }
    $failure = $null
    try { Invoke-Install $new -Confirm:$false } catch { $failure = $_.Exception.Message }
    Remove-Item Function:\Move-Item
    Assert ($failure -like '*only partly back*could not be restored*') "A partial restore is reported plainly: $failure"
    Assert ((Get-InstallIncompleteText) -like 'restore-failed:*') 'A partial restore leaves the incomplete marker with the reason.'
    $missing = @($names | Where-Object { -not (Test-Path -LiteralPath (Join-Path $MachineDir $_)) })
    Assert ($missing.Count -eq 1 -and $failure -like "*$($missing[0])*") 'Exactly the file that could not be moved back is missing, and it is named.'
    foreach ($name in $names | Where-Object { $_ -ne $missing[0] }) { Assert ([IO.File]::ReadAllText((Join-Path $MachineDir $name)) -eq "old $name") "The restore still put $name back." }
    Invoke-Install $new -Confirm:$false
    foreach ($name in $names) { Assert ([IO.File]::ReadAllText((Join-Path $MachineDir $name)) -eq "new $name") "Retried update installed $name." }
    Assert (Test-Path -LiteralPath (Get-InstallMarkerPath)) 'The marker stays until the whole setup (agent included) has finished.'
    Assert (@(Get-ChildItem -LiteralPath $MachineDir -Force | Where-Object Name -like '.previous-*.tmp').Count -eq 3) 'The unrestorable backup and those of the two replaced files are kept until the new version is confirmed.'
    Remove-InstallLeftovers
    Assert (@(Get-ChildItem -LiteralPath $MachineDir -Force | Where-Object Name -like '.*.tmp').Count -eq 0) 'A finished setup removes leftover backups and staged copies.'
    # A version that is taken back later: replaced files return, new ones go, dropped app files come back.
    $app = Join-Path $fixture 'app'; $dropped = Join-Path $MachineDir 'data\dropped.txt'
    foreach ($name in 'bubbleplay_app.exe', 'data\dropped.txt', 'data\added.txt') { [void][IO.Directory]::CreateDirectory((Split-Path -Parent (Join-Path $app $name))); [IO.File]::WriteAllText((Join-Path $app $name), $name) }
    Invoke-Install @{ 'bubbleplay_app.exe' = (Join-Path $app 'bubbleplay_app.exe'); 'data\dropped.txt' = (Join-Path $app 'data\dropped.txt') } -Confirm:$false
    Remove-InstallLeftovers; Clear-InstallIncomplete
    $before = @(Get-ChildItem -LiteralPath $MachineDir -Recurse -Force -File | Sort-Object FullName | ForEach-Object { $_.FullName + (Get-Sha256 $_.FullName) }) -join ';'
    Invoke-Install @{ 'bubbleplay_app.exe' = $old['one.bin']; 'data\added.txt' = (Join-Path $app 'data\added.txt') } -Confirm:$false
    Assert (-not (Test-Path -LiteralPath $dropped)) 'A file the new version dropped is gone.'
    Assert (@(Restore-Swaps $swapsMade).Count -eq 0) 'Every change of the new version can be undone.'
    Clear-InstallIncomplete
    Assert ((@(Get-ChildItem -LiteralPath $MachineDir -Recurse -Force -File | Sort-Object FullName | ForEach-Object { $_.FullName + (Get-Sha256 $_.FullName) }) -join ';') -ceq $before) 'Undoing a version brings back exactly the previous files.'
    # Obsolete service-mode binaries: only the fixed names, only unshipped ones, only plain files in the root.
    $obsolete = 'bubbleplay_agent.exe', 'bubbleplay_broker.exe', 'bubbleplay_input_proxy.exe', 'bubbleplay_lab_helper.exe', 'bubbleplay_transport.exe'
    foreach ($name in $obsolete + 'other.exe') { [IO.File]::WriteAllText((Join-Path $MachineDir $name), 'old') }
    [void][IO.Directory]::CreateDirectory((Join-Path $MachineDir 'sub')); [IO.File]::WriteAllText((Join-Path $MachineDir 'sub\bubbleplay_agent.exe'), 'old')
    Remove-ObsoleteBinaries @('bubbleplay_transport.exe')
    Assert (@($obsolete | Where-Object { Test-Path -LiteralPath (Join-Path $MachineDir $_) }) -join ',' -eq 'bubbleplay_transport.exe') 'Obsolete binaries go, a shipped one stays.'
    Assert ((Test-Path -LiteralPath (Join-Path $MachineDir 'other.exe')) -and (Test-Path -LiteralPath (Join-Path $MachineDir 'sub\bubbleplay_agent.exe'))) 'Other names and subfolders are not touched.'
    Clear-InstallIncomplete
    Assert (-not (Test-Path -LiteralPath (Get-InstallMarkerPath))) 'The marker is removed when setup completes.'
}
finally {
    $absolute = [IO.Path]::GetFullPath($fixture)
    if (-not $absolute.StartsWith($tempRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Fixture cleanup escaped the temporary directory.' }
    # The unreadable-ACL fixtures can only be deleted through the folder's delete-child right (granted last, so
    # it never counts in the checks above), and not by Remove-Item.
    $lockedDir = Join-Path $fixture 'locked'
    if (Test-Path -LiteralPath $lockedDir) { $null = & icacls.exe $lockedDir /grant "*${UserSid}:(DC)" }
    if (Test-Path -LiteralPath $lockedDir) { Get-ChildItem -LiteralPath $lockedDir -File | ForEach-Object { [IO.File]::Delete($_.FullName) } }
    if (Test-Path -LiteralPath $fixture) { Remove-SafeTree $fixture }
}
Write-Output 'App payload and protected update boundary checks passed; no apps, installer elevation or machine writes.'
