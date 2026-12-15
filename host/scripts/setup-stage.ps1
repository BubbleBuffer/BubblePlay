#Requires -Version 5.1
<#
.SYNOPSIS
    The unelevated half of the elevation step of setup-tray.ps1: a hashed copy of the package, and the
    command the administrator prompt runs. Nothing from the user-writable copy runs elevated before it has
    been checked against hashes that were fixed before the prompt.
.DESCRIPTION
    New-StagedPackage copies every file of the package into a folder of the user, hashing the bytes it
    copies, and writes stage-manifest.txt (one "sha256<TAB>size<TAB>path" line per file). The SHA-256 of
    that manifest travels on the command line of the elevated process, beside a small bootstrap that is
    part of the command line too (-EncodedCommand), so no file of the user runs before the check.
    The bootstrap (Get-ElevationBootstrap) runs elevated. It resets PSModulePath and PATH, creates a new
    folder below Program Files (only administrators and SYSTEM can write there), copies the staged files
    into it while checking every one against the manifest (the manifest bytes are checked against the
    hash from the command line), refuses junctions and other reparse points, reads the files back, and only
    then starts the setup script from that folder. The folder is removed again afterwards.
#>

$StageFolderName = 'BubblePlay Setup'

function Get-StageRoot { Join-Path ([Environment]::GetFolderPath('ProgramFiles')) $StageFolderName }

# Copies one file with the source held open for reading (no writer can slip in), returns the hash and size
# of exactly the bytes that were copied.
function Copy-HashedFile([string]$From, [string]$To) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $reader = [IO.File]::Open($From, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    try {
        $writer = [IO.File]::Open($To, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None)
        try {
            $buffer = New-Object byte[] 262144
            $size = [int64]0
            while (($count = $reader.Read($buffer, 0, $buffer.Length)) -gt 0) {
                [void]$sha.TransformBlock($buffer, 0, $count, $null, 0)
                $writer.Write($buffer, 0, $count)
                $size += $count
            }
            [void]$sha.TransformFinalBlock($buffer, 0, 0)
        }
        finally { $writer.Dispose() }
    }
    finally { $reader.Dispose() }
    $hash = ([BitConverter]::ToString($sha.Hash) -replace '-', '').ToLowerInvariant()
    $sha.Dispose()
    return @{ Sha256 = $hash; Size = $size }
}

function Get-BytesSha256([byte[]]$Bytes) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { return ([BitConverter]::ToString($sha.ComputeHash($Bytes)) -replace '-', '').ToLowerInvariant() } finally { $sha.Dispose() }
}

# A copy of exactly the files setup installs, plus the setup scripts, in a folder only the user, SYSTEM and the
# administrators can open. Returns the folder and the hash of its manifest. The release inventory of the package
# (and, for the installer, the manifest hash it was built with) is checked against what was really copied.
function New-StagedPackage([hashtable]$Sources, [string]$ScriptsDir, [string]$ExpectedManifestSha256) {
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
    foreach ($name in 'setup-tray.ps1', 'setup-package.ps1', 'setup-user.ps1', 'setup-peruser.ps1', 'setup-stage.ps1', 'setup-relay.ps1') {
        if (-not $files.ContainsKey($name)) { $files[$name] = Join-Path $ScriptsDir $name }
    }
    $copied = @{}
    foreach ($relative in ([string[]]$files.Keys | Sort-Object { $_ } )) {
        $target = Join-Path $stage $relative
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $target))
        $copied[$relative] = Copy-HashedFile $files[$relative] $target
    }
    Assert-StagedInventory $stage $copied $ExpectedManifestSha256
    $lines = foreach ($relative in ([string[]]$copied.Keys | Sort-Object { $_ })) { "$($copied[$relative].Sha256)`t$($copied[$relative].Size)`t$relative" }
    $manifestBytes = [Text.UTF8Encoding]::new($false).GetBytes(($lines -join "`n") + "`n")
    [IO.File]::WriteAllBytes((Join-Path $stage 'stage-manifest.txt'), $manifestBytes)
    return @{ Dir = $stage; ManifestSha256 = (Get-BytesSha256 $manifestBytes) }
}

# What was copied must be what the package says it is: a swap between the first check of the package and the
# copy shows up here, before the prompt.
function Assert-StagedInventory([string]$Stage, [hashtable]$Copied, [string]$ExpectedManifestSha256) {
    if (-not $Copied.ContainsKey('release-manifest.json')) { return }
    if ($ExpectedManifestSha256 -and $Copied['release-manifest.json'].Sha256 -ne $ExpectedManifestSha256.ToLowerInvariant()) {
        throw 'The package does not match the installer it came with; run the installer again.'
    }
    $manifest = Get-Content -LiteralPath (Join-Path $Stage 'release-manifest.json') -Raw | ConvertFrom-Json
    foreach ($file in @($manifest.files)) {
        $relative = ([string]$file.path).Replace('/', '\')
        if (-not $Copied.ContainsKey($relative) -or $Copied[$relative].Sha256 -ne ([string]$file.sha256).ToLowerInvariant() -or $Copied[$relative].Size -ne $file.size) {
            throw "The package changed while setup copied it: $relative"
        }
    }
}

# The text the administrator prompt runs. Values are embedded as single-quoted literals.
function Get-ElevationBootstrap([string]$Stage, [string]$ManifestSha256, [string]$NoteName, [string]$SetupArguments) {
    $quote = { param($text) "'" + $text.Replace("'", "''") + "'" }
    $text = @'
$ErrorActionPreference = 'Stop'
$sys = [Environment]::SystemDirectory
$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules') + ';' + [IO.Path]::Combine($sys, 'WindowsPowerShell\v1.0\Modules')
$env:PATH = $sys + ';' + [IO.Path]::GetDirectoryName($sys)
$env:SystemRoot = [IO.Path]::GetDirectoryName($sys)
$stage = __STAGE__; $expected = __HASH__; $noteName = __NOTE__; $setupArguments = __ARGS__
$root = [IO.Path]::Combine([Environment]::GetFolderPath('ProgramFiles'), 'BubblePlay Setup')
$run = $null; $code = 87; $note = ''
$sha = [Security.Cryptography.SHA256]::Create()
function Get-Hex([byte[]]$bytes) { ([BitConverter]::ToString($bytes) -replace '-', '').ToLowerInvariant() }
function Assert-Plain([string]$path) {
    if (([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw "Refusing a junction or link: $path" }
}
try {
    if ((Test-Path -LiteralPath $root) -and (([IO.File]::GetAttributes($root) -band [IO.FileAttributes]::ReparsePoint) -ne 0)) { [IO.Directory]::Delete($root, $false) }
    [void][IO.Directory]::CreateDirectory($root)
    foreach ($old in [IO.Directory]::GetFileSystemEntries($root)) {
        if ([IO.File]::GetLastWriteTimeUtc($old) -lt [DateTime]::UtcNow.AddDays(-1)) {
            if ([IO.Directory]::Exists($old)) { [IO.Directory]::Delete($old, $true) } else { [IO.File]::Delete($old) }
        }
    }
    $run = [IO.Path]::Combine($root, [Guid]::NewGuid().ToString('N'))
    [void][IO.Directory]::CreateDirectory($run)
    Assert-Plain $stage
    $manifestPath = [IO.Path]::Combine($stage, 'stage-manifest.txt')
    Assert-Plain $manifestPath
    $manifestBytes = [IO.File]::ReadAllBytes($manifestPath)
    if ((Get-Hex $sha.ComputeHash($manifestBytes)) -ne $expected) { throw 'The staged package changed after it was prepared; nothing was installed.' }
    $seen = @{}
    foreach ($line in [Text.Encoding]::UTF8.GetString($manifestBytes).Split("`n")) {
        if (-not $line) { continue }
        $part = $line.Split("`t")
        if ($part.Count -ne 3 -or $part[0] -notmatch '^[0-9a-f]{64}$' -or $part[1] -notmatch '^[0-9]{1,12}$') { throw 'The staged manifest is malformed.' }
        $relative = $part[2]
        if ($relative -match '(^|\\)\.\.?(\\|$)' -or $relative -match '^[\\/]' -or $relative -match '[:/]' -or $seen.ContainsKey($relative.ToLowerInvariant())) { throw "Unsafe path in the staged manifest: $relative" }
        $seen[$relative.ToLowerInvariant()] = $true
        $from = [IO.Path]::Combine($stage, $relative); $to = [IO.Path]::Combine($run, $relative)
        $folder = [IO.Path]::GetDirectoryName($from)
        while ($folder.Length -gt $stage.Length) { Assert-Plain $folder; $folder = [IO.Path]::GetDirectoryName($folder) }
        Assert-Plain $from
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($to))
        $in = [IO.File]::Open($from, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
        try { $out = [IO.File]::Open($to, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None); try { $in.CopyTo($out) } finally { $out.Dispose() } }
        finally { $in.Dispose() }
        $info = New-Object IO.FileInfo $to
        $check = [IO.File]::OpenRead($to)
        try { $actual = Get-Hex $sha.ComputeHash($check) } finally { $check.Dispose() }
        if ($actual -ne $part[0] -or $info.Length -ne [int64]$part[1]) { throw "A staged file does not match its hash: $relative" }
    }
    if (-not $seen.ContainsKey('setup-tray.ps1')) { throw 'The staged package has no setup script.' }
    $psi = New-Object Diagnostics.ProcessStartInfo
    $psi.FileName = [IO.Path]::Combine($sys, 'WindowsPowerShell\v1.0\powershell.exe')
    $psi.Arguments = '-NoProfile -ExecutionPolicy Bypass -File "' + [IO.Path]::Combine($run, 'setup-tray.ps1') + '" -MachinePhase -SourceDir "' + $run + '" ' + $setupArguments
    $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true; $psi.WorkingDirectory = $run
    $child = [Diagnostics.Process]::Start($psi)
    $child.WaitForExit(); $code = $child.ExitCode
    $failure = [IO.Path]::Combine($run, 'setup-failure.txt')
    if ([IO.File]::Exists($failure)) { $note = [IO.File]::ReadAllText($failure) }
}
catch { $note = $_.Exception.Message; $code = 87 }
finally {
    if ($note) { try { [IO.File]::WriteAllText([IO.Path]::Combine($root, $noteName + '.txt'), $note, [Text.UTF8Encoding]::new($false)) } catch { $code = 87 } }
    if ($run -and [IO.Directory]::Exists($run)) { try { [IO.Directory]::Delete($run, $true) } catch { $code = $code } }
}
exit $code
'@
    return $text.Replace('__STAGE__', (& $quote $Stage)).Replace('__HASH__', (& $quote $ManifestSha256)).Replace('__NOTE__', (& $quote $NoteName)).Replace('__ARGS__', (& $quote $SetupArguments))
}

# Runs the bootstrap through the administrator prompt. Returns the exit code and the reason the elevated side
# left behind (it reads the note from the Program Files folder; removal of old notes is the bootstrap's job).
function Start-ElevatedStagedSetup([string]$Stage, [string]$ManifestSha256, [string]$SetupArguments) {
    $noteName = 'note-' + [Guid]::NewGuid().ToString('N')
    $bootstrap = Get-ElevationBootstrap $Stage $ManifestSha256 $noteName $SetupArguments
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($bootstrap))
    $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', $encoded)
    try { $child = Start-Process -FilePath $PowerShellExe -ArgumentList $arguments -Verb RunAs -Wait -PassThru -WindowStyle Hidden }
    catch { throw "The administrator prompt was declined or failed: $($_.Exception.Message)" }
    $notePath = Join-Path (Get-StageRoot) ($noteName + '.txt')
    $reason = $null
    if (Test-Path -LiteralPath $notePath -PathType Leaf) { $reason = (Get-Content -LiteralPath $notePath -Raw).Trim() }
    return @{ ExitCode = $child.ExitCode; Reason = $reason }
}

# CI only (never on a real PC: Test-CiElevatedParent needs the hosted runner and the workflow's switch): the
# installer test changes one staged file between the copy and the prompt, to prove the check refuses it. A script is
# swapped for one whose first action is to write a marker file (so the test can tell "refused" from "ran elevated");
# any other file gets a changed tail.
function Invoke-CiStageTamper([string]$Stage) {
    $spec = $env:BUBBLEPLAY_SETUP_CI_TAMPER
    if (-not $spec -or -not (Test-CiElevatedParent)) { return }
    foreach ($relative in $spec.Split(';')) {
        $path = Join-Path $Stage $relative
        if ($relative -like '*.ps1') {
            $marker = Join-Path $env:ProgramData 'BubblePlay-ci-tamper-marker.txt'
            Set-Content -LiteralPath $path -Value "Set-Content -LiteralPath '$marker' -Value 'a swapped script ran'`nexit 0"
        }
        else { Add-Content -LiteralPath $path -Value "`n# changed after staging" }
    }
}
