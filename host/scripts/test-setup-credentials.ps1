# Synthetic credential and filesystem boundary checks; never install or elevate.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$path = Join-Path $PSScriptRoot 'setup-tray.ps1'
# Setup is split in two files: the elevated machine half and the unelevated user half.
$asts = foreach ($file in 'setup-tray.ps1', 'setup-user.ps1', 'setup-package.ps1') {
    $tokens = $null; $errors = $null
    $parsed = [Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot $file), [ref]$tokens, [ref]$errors)
    if ($errors.Count) { throw "$file has syntax errors." }
    $parsed
}
foreach ($name in @('ConvertFrom-Secure', 'Assert-HostCredentials', 'Update-HostConfig', 'Read-SetupTokenEnvironment', 'Get-RemovableServiceNames', 'Remove-BubblePlayServices')) {
    $node = $asts | ForEach-Object { $_.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true) } | Select-Object -First 1
    if (-not $node) { throw "Missing tested function $name." }
    Invoke-Expression $node.Extent.Text
}
. (Join-Path $PSScriptRoot 'setup-relay.ps1')
function Assert-Rejected([scriptblock]$Action, [string]$Message) {
    $caught = $null
    try { & $Action | Out-Null } catch { $caught = $_.Exception.Message }
    if (-not $caught -or $caught -notlike "*$Message*") { throw "Expected rejection: $Message." }
}
function Secure([string]$Value) {
    $result = [Security.SecureString]::new()
    foreach ($character in $Value.ToCharArray()) { $result.AppendChar($character) }
    return $result
}
function Get-ExistingHostConfig { $script:fixtureExisting }
function Get-ServiceConfig { $script:fixtureService }
function Add-Step { param($Name, $Status, $Detail) $script:steps.Add([string]$Status); $script:stepDetails.Add("$Name $Status $Detail") }
function Protect-UserHex { throw 'Test must never write configuration.' }
function Invoke-ConfigPreview {
    [CmdletBinding(SupportsShouldProcess = $true)]
    param()
    Update-HostConfig
}
$steps = [Collections.Generic.List[string]]::new()
$stepDetails = [Collections.Generic.List[string]]::new()
$fixtureExisting = $null; $fixtureService = $null
$Token = $null; $WorkerUrl = $null; $Monitor = $null; $ViewerOnly = $false
$HostConfigPath = 'synthetic-host.json'; $IsWhatIf = $true
$goodToken = 'T' * 32
foreach ($bad in @($null, '', (' ' * 32), ('T' * 31))) {
    Assert-Rejected { Assert-HostCredentials $bad } 'registration token'
}
Assert-HostCredentials $goodToken
Assert-Rejected { Invoke-ConfigPreview -WhatIf } 'No existing configuration'
$WorkerUrl = 'wss://synthetic.invalid/host-ws'; $Token = Secure ('T' * 31)
Assert-Rejected { Invoke-ConfigPreview -WhatIf } 'registration token'
$Token = Secure $goodToken
if ((Invoke-ConfigPreview -WhatIf) -ne 'done' -or $steps[-1] -ne 'planned') { throw 'Valid fresh install should plan config.' }
$fixtureExisting = [pscustomobject]@{ Worker = $WorkerUrl; Token = $goodToken; Monitor = $null; Extra = $false }
$WorkerUrl = $null; $Token = $null
if ((Invoke-ConfigPreview -WhatIf) -ne 'done' -or $steps[-1] -ne 'unchanged') { throw 'Valid saved configuration should remain unchanged.' }
# A saved host.json that still carries a removed field (the old host-gate token) is rewritten without it.
$fixtureExisting.Extra = $true
if ((Invoke-ConfigPreview -WhatIf) -ne 'done' -or $steps[-1] -ne 'planned') { throw 'Saved configuration with removed fields should be rewritten.' }
$fixtureExisting.Extra = $false
$Token = Secure ('U' * 32)
if ((Invoke-ConfigPreview -WhatIf) -ne 'done' -or $steps[-1] -ne 'planned') { throw 'Token-only update must be honored.' }
$Token = Secure ''
Assert-Rejected { Invoke-ConfigPreview -WhatIf } 'registration token'
$Token = $null; $fixtureExisting = $null
$fixtureService = [pscustomobject]@{ Readable = $true; Path = 'synthetic-service.json'; Worker = 'wss://synthetic.invalid/host-ws'; Token = $null }
Assert-Rejected { Invoke-ConfigPreview -WhatIf } 'registration token'
$fixtureService.Token = $goodToken
if ((Invoke-ConfigPreview -WhatIf) -ne 'done') { throw 'Valid synthetic migration should plan config.' }
# Decision 25: an older install's Transport service is always removed, even with -KeepServices.
$ServiceNames = @('BubblePlayLabHelper', 'BubblePlayTransport', 'BubblePlayBroker')
$TransportServiceName = 'BubblePlayTransport'
$fixtureServices = @('BubblePlayTransport', 'BubblePlayBroker')
function Get-Service { param($Name, $ErrorAction) if ($script:fixtureServices -contains $Name) { [pscustomobject]@{ Name = $Name } } }
function Invoke-ServicesPreview {
    [CmdletBinding(SupportsShouldProcess = $true)]
    param()
    Remove-BubblePlayServices
}
$KeepServices = $false
if ((@(Get-RemovableServiceNames) -join ',') -ne ($ServiceNames -join ',')) { throw 'Without -KeepServices every BubblePlay service is removable.' }
$stepDetails.Clear()
$KeepServices = $true
if ((@(Get-RemovableServiceNames) -join ',') -ne 'BubblePlayTransport') { throw '-KeepServices must still remove Transport.' }
Invoke-ServicesPreview -WhatIf
if ($stepDetails[0] -ne 'services planned Stop and delete: BubblePlayTransport (ProgramData is kept).') { throw "Transport removal must be planned and recorded: $($stepDetails[0])" }
if ($stepDetails[1] -notlike 'services-kept skipped *') { throw 'The kept services must be recorded.' }
# What a person may type as the relay address, and the one form that is stored.
$relayAccepted = [ordered]@{
    'relay.example'                       = 'wss://relay.example/host-ws'
    '  Relay.Example  '                   = 'wss://relay.example/host-ws'
    'https://relay.example'               = 'wss://relay.example/host-ws'
    'https://relay.example/'              = 'wss://relay.example/host-ws'
    'wss://relay.example'                 = 'wss://relay.example/host-ws'
    'wss://relay.example/host-ws'         = 'wss://relay.example/host-ws'
    'https://relay.example/host-ws/'      = 'wss://relay.example/host-ws'
    'relay.example:8443'                  = 'wss://relay.example:8443/host-ws'
    'https://relay.example:8443/host-ws'  = 'wss://relay.example:8443/host-ws'
    'ws://localhost:8080'                 = 'ws://localhost:8080/host-ws'
    'http://127.0.0.1:8080/host-ws'       = 'ws://127.0.0.1:8080/host-ws'
    'ws://[::1]:8080'                     = 'ws://[::1]:8080/host-ws'
}
foreach ($entry in $relayAccepted.GetEnumerator()) {
    $got = ConvertTo-RelayWorkerUrl $entry.Key
    if ($got -cne $entry.Value) { throw "Relay address '$($entry.Key)' became '$got', expected '$($entry.Value)'." }
}
$relayRejected = [ordered]@{
    ''                                   = 'Enter the relay address'
    '   '                                = 'Enter the relay address'
    'relay example'                      = 'spaces'
    'ftp://relay.example'                = 'https:// or wss://'
    'ws://relay.example'                 = 'another computer'
    'http://192.168.1.5:8080'            = 'another computer'
    'https://user:pass@relay.example'    = 'user name'
    'https://relay.example/other'        = 'no path'
    'https://relay.example/host-ws?x=1'  = 'query'
    'https://relay.example/#frag'        = 'fragment'
    'https://'                           = 'valid address'
    'http://127.0.0.2:8080'              = 'another computer'
    'https://relay_x.example'            = 'valid host'
}
foreach ($entry in $relayRejected.GetEnumerator()) {
    Assert-Rejected { ConvertTo-RelayWorkerUrl $entry.Key } $entry.Value
}
# The relay address can be typed in any accepted form on the command line too.
$WorkerUrl = 'relay.example'; $Token = Secure $goodToken; $fixtureExisting = $null
$stepDetails.Clear()
if ((Invoke-ConfigPreview -WhatIf) -ne 'done' -or $stepDetails[-1] -notlike '*worker wss://relay.example/host-ws*') { throw 'A bare relay host must be normalised before it is stored.' }
# -ViewerOnly: no relay is needed and none is written; combined with credentials it is refused.
$WorkerUrl = $null; $Token = $null; $ViewerOnly = $true; $fixtureService = $null
if ((Invoke-ConfigPreview -WhatIf) -ne 'done' -or $steps[-1] -ne 'skipped') { throw '-ViewerOnly must skip the relay configuration.' }
$fixtureExisting = [pscustomobject]@{ Worker = 'wss://relay.example/host-ws'; Token = $goodToken; Monitor = $null; Extra = $false }
if ((Invoke-ConfigPreview -WhatIf) -ne 'done' -or $steps[-1] -ne 'unchanged') { throw '-ViewerOnly over a configured install must keep the configuration.' }
$fixtureExisting = $null
$Token = Secure $goodToken
Assert-Rejected { Invoke-ConfigPreview -WhatIf } 'cannot be combined'
$ViewerOnly = $false; $Token = $null
# The token handed over by the installer comes from the environment, once, and is removed from the process.
$env:BUBBLEPLAY_SETUP_TOKEN = 'E' * 32; $WorkerUrl = 'relay.example'
if ((Invoke-ConfigPreview -WhatIf) -ne 'done' -or $steps[-1] -ne 'planned') { throw 'A token from the installer environment must plan a fresh config.' }
if (-not [string]::IsNullOrEmpty([Environment]::GetEnvironmentVariable('BUBBLEPLAY_SETUP_TOKEN', 'Process'))) { throw 'The installer token must be removed from the environment once read.' }
if (($stepDetails -join "`n") -like "*$('E' * 32)*") { throw 'The token must never appear in a step detail.' }
$env:BUBBLEPLAY_SETUP_TOKEN = 'short'
Assert-Rejected { Invoke-ConfigPreview -WhatIf } 'registration token'
$WorkerUrl = $null
Write-Output 'setup credential tests passed (boundaries, fresh/saved/migrated config, removed-field rewrite, explicit empty/token-only updates, Transport removal; no writes).'

# Import the real protection and tree-deletion functions without executing setup.
# Only synthetic credentials and a uniquely named temporary fixture are used.
foreach ($name in @('ConvertTo-Hex', 'ConvertFrom-Hex', 'Protect-UserHex', 'Unprotect-Hex', 'Assert-NoReparse', 'Get-SafeTreeFiles', 'Remove-SafeTree')) {
    $node = $asts | ForEach-Object { $_.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true) } | Select-Object -First 1
    if (-not $node) { throw "Missing tested function $name." }
    Invoke-Expression $node.Extent.Text
}
Add-Type -AssemblyName System.Security
$encoded = Protect-UserHex $goodToken
if ((Unprotect-Hex $encoded) -ne $goodToken -or $script:LegacyUserProtection) { throw 'App-entropy token must decrypt without legacy fallback.' }
$bytes = [Text.Encoding]::UTF8.GetBytes($goodToken)
try {
    $legacy = ConvertTo-Hex ([Security.Cryptography.ProtectedData]::Protect($bytes, $null, [Security.Cryptography.DataProtectionScope]::CurrentUser))
}
finally { [Array]::Clear($bytes, 0, $bytes.Length) }
if ((Unprotect-Hex $legacy) -ne $goodToken -or -not $script:LegacyUserProtection) { throw 'Legacy null-entropy token must remain readable and be marked for rewrite.' }
$wrongEntropy = [Text.Encoding]::UTF8.GetBytes('synthetic.other.application')
$rejected = $false
try { $null = [Security.Cryptography.ProtectedData]::Unprotect((ConvertFrom-Hex $encoded), $wrongEntropy, [Security.Cryptography.DataProtectionScope]::CurrentUser) } catch { $rejected = $true }
if (-not $rejected) { throw 'An app-entropy blob must reject different entropy.' }

$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$fixture = Join-Path $tempRoot ('bubbleplay-install-test-' + [Guid]::NewGuid().ToString('N'))
$tree = Join-Path $fixture 'install'
$outside = Join-Path $fixture 'outside'
$link = Join-Path $tree 'data\assets\linked'
try {
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $link))
    [void][IO.Directory]::CreateDirectory($outside)
    $sentinel = Join-Path $outside 'keep.txt'
    [IO.File]::WriteAllText($sentinel, 'outside sentinel')
    $null = New-Item -ItemType Junction -Path $link -Target $outside
    Assert-Rejected { Remove-SafeTree $tree } 'Reparse'
    if ([IO.File]::ReadAllText($sentinel) -ne 'outside sentinel') { throw 'Deletion followed a nested junction.' }
    if (-not (Test-Path -LiteralPath $tree)) { throw 'Unsafe tree must remain after rejection.' }
    [IO.Directory]::Delete($link)
    Remove-SafeTree $tree
    if (Test-Path -LiteralPath $tree) { throw 'Ordinary tree removal must complete.' }
    if (-not (Test-Path -LiteralPath $sentinel)) { throw 'Ordinary removal changed the outside sentinel.' }
}
finally {
    $absolute = [IO.Path]::GetFullPath($fixture)
    if (-not $absolute.StartsWith($tempRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Fixture cleanup escaped the temporary directory.' }
    if (Test-Path -LiteralPath $link) { [IO.Directory]::Delete($link) }
    if (Test-Path -LiteralPath $fixture) { Remove-SafeTree $fixture }
}
# Public entry points must reject arbitrary machine install roots before UAC.
Assert-Rejected { & $path -InstallDir (Join-Path $tempRoot 'not-program-files') -WhatIf } 'InstallDir must'
$uninstaller = Join-Path $PSScriptRoot 'uninstall-tray.ps1'
Assert-Rejected { & $uninstaller -InstallDir (Join-Path $tempRoot 'not-program-files') -WhatIf } 'InstallDir must'
Write-Output 'Installer boundary tests passed (synthetic DPAPI entropy, nested-junction refusal, safe deletion and fixed machine paths).'

# Exercise receipt writing and autostart registration with only synthetic data
# and an in-memory registry. Never invoke the install/elevation entry point.
foreach ($name in @('Write-Receipt', 'Get-RunValue', 'Test-UserInstallExists', 'Read-AutostartRecord', 'Set-UserAutostart')) {
    $node = $asts | ForEach-Object { $_.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true) } | Select-Object -First 1
    if (-not $node) { throw "Missing tested function $name." }
    Invoke-Expression $node.Extent.Text
}
$fixture = Join-Path $tempRoot ('bubbleplay-preferences-test-' + [Guid]::NewGuid().ToString('N'))
$receiptLinks = [Collections.Generic.List[string]]::new()
try {
    $IsElevated = $false; $MachinePhase = $false; $IsWhatIf = $false
    $receipt = [ordered]@{ finishedUtc = $null; result = 'success' }
    $DataDir = Join-Path $fixture 'ordinary-data'
    Write-Receipt
    $written = @(Get-ChildItem -LiteralPath (Join-Path $DataDir 'receipts') -File)
    if ($written.Count -ne 1 -or (Get-Content -LiteralPath $written[0].FullName -Raw | ConvertFrom-Json).result -ne 'success') { throw 'Ordinary user receipts must still be written.' }

    $outside = Join-Path $fixture 'outside'
    [void][IO.Directory]::CreateDirectory($outside)
    $sentinel = Join-Path $outside 'keep.txt'
    [IO.File]::WriteAllText($sentinel, 'receipt destination must stay untouched')
    foreach ($kind in @('receipts', 'data')) {
        $DataDir = Join-Path $fixture ("linked-$kind")
        $link = if ($kind -eq 'data') { $DataDir } else { Join-Path $DataDir 'receipts' }
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $link))
        $receiptLinks.Add($link)
        $null = New-Item -ItemType Junction -Path $link -Target $outside
        $warnings = @(Write-Receipt 3>&1)
        if (@($warnings | Where-Object { $_ -is [Management.Automation.WarningRecord] -and $_.Message -like 'Skipping setup receipt:*' }).Count -ne 1) { throw "A $kind junction must skip the receipt with a warning, without throwing." }
        if (@(Get-ChildItem -LiteralPath $outside -Force).Count -ne 1 -or [IO.File]::ReadAllText($sentinel) -ne 'receipt destination must stay untouched') { throw "Receipt writing followed the $kind junction." }
        if ($receipt.result -ne 'success') { throw 'A skipped receipt must not turn a successful setup into failure.' }
        [IO.Directory]::Delete($link)
    }

    $DataDir = Join-Path $fixture 'preferences'
    $TraySettingsPath = Join-Path $DataDir 'tray.json'
    $HostConfigPath = Join-Path $DataDir 'host.json'
    $TrayExe = Join-Path $fixture 'protected\bubbleplay_tray.exe'
    $LegacyUserDir = Join-Path $fixture 'legacy'
    $UninstallKey = Join-Path $fixture 'synthetic-uninstall-key'
    $RunKey = 'synthetic-HKCU-Run'; $RunValue = 'BubblePlayTray'
    $registryWrites = [Collections.Generic.List[string]]::new()
    $fixtureRunProperties = [pscustomobject]@{}
    $realNewItem = Get-Command New-Item -CommandType Cmdlet
    function Get-ItemProperty {
        param($Path, $ErrorAction)
        if ($Path -ne $RunKey) { throw "Unexpected registry read: $Path" }
        return $script:fixtureRunProperties
    }
    function Set-ItemProperty {
        param($Path, $Name, $Value)
        if ($Path -ne $RunKey -or $Name -ne $RunValue) { throw 'Unexpected registry mutation.' }
        $script:registryWrites.Add([string]$Value)
        $script:fixtureRunProperties = [pscustomobject]@{ BubblePlayTray = $Value }
    }
    function New-Item {
        param($Path, $ItemType, [switch]$Force, $ErrorAction)
        if ($Path -eq $RunKey) { return }
        & $script:realNewItem @PSBoundParameters
    }
    function Invoke-Autostart {
        [CmdletBinding(SupportsShouldProcess = $true)]
        param([bool]$ExistingInstall)
        Set-UserAutostart $ExistingInstall
    }
    $existing = Test-UserInstallExists
    if ($existing) { throw 'Absent program/config/registration must be detected as a fresh install.' }
    Invoke-Autostart $existing -Confirm:$false
    if ((Get-RunValue) -ne "`"$TrayExe`"" -or (Get-Content -LiteralPath $TraySettingsPath -Raw | ConvertFrom-Json).startAtLogin -ne $true) { throw 'A fresh install must enable Run and startAtLogin.' }

    # A legacy binary is enough to identify an update even when user config is
    # absent. Run state and startAtLogin can disagree; preserve both choices.
    [void][IO.Directory]::CreateDirectory($LegacyUserDir)
    [IO.File]::WriteAllText((Join-Path $LegacyUserDir 'bubbleplay_tray.exe'), 'synthetic marker; never execute')
    foreach ($case in @(
        @{ Name = 'disabled'; Run = $null; Settings = '{"startAtLogin":false}' },
        @{ Name = 'enabled legacy'; Run = '"C:\legacy\bubbleplay_tray.exe"'; Settings = '{"startAtLogin":true}' },
        @{ Name = 'disabled Run with true setting'; Run = $null; Settings = '{"startAtLogin":true}' },
        @{ Name = 'enabled Run with false setting'; Run = '"C:\legacy\bubbleplay_tray.exe"'; Settings = '{"startAtLogin":false}' },
        @{ Name = 'disabled with missing settings'; Run = $null; Settings = $null }
    )) {
        $fixtureRunProperties = if ($null -eq $case.Run) { [pscustomobject]@{} } else { [pscustomobject]@{ BubblePlayTray = $case.Run } }
        if ($null -eq $case.Settings) { [IO.File]::Delete($TraySettingsPath) }
        else { [IO.File]::WriteAllText($TraySettingsPath, $case.Settings) }
        $registryWrites.Clear()
        $existing = Test-UserInstallExists
        if (-not $existing) { throw "Legacy update was treated as fresh: $($case.Name)" }
        Invoke-Autostart $existing -Confirm:$false
        if ($null -eq $case.Run) {
            if ($registryWrites.Count -ne 0 -or $null -ne (Get-RunValue)) { throw "Update re-enabled autostart: $($case.Name)" }
        }
        elseif ((Get-RunValue) -ne "`"$TrayExe`"") { throw 'Enabled legacy autostart must point at the protected replacement.' }
        if ($null -eq $case.Settings) {
            if (Test-Path -LiteralPath $TraySettingsPath) { throw 'Update created defaults over missing user settings.' }
        }
        elseif ([IO.File]::ReadAllText($TraySettingsPath) -cne $case.Settings) { throw "Update overwrote startAtLogin: $($case.Name)" }
    }

    # Kept data from our own uninstaller: the recorded autostart state comes back exactly, then the record is gone.
    # Unusable records change nothing.
    $recordPath = Join-Path $DataDir 'autostart-restore.json'
    foreach ($case in @(
        @{ Name = 'was on'; Record = '{"autostart":true}'; WantRun = $true; WantCleared = $true },
        @{ Name = 'was off'; Record = '{"autostart":false}'; WantRun = $false; WantCleared = $true },
        @{ Name = 'garbage'; Record = 'not json'; WantRun = $false; WantCleared = $false },
        @{ Name = 'wrong type'; Record = '{"autostart":"yes"}'; WantRun = $false; WantCleared = $false }
    )) {
        $fixtureRunProperties = [pscustomobject]@{}
        [IO.File]::WriteAllText($TraySettingsPath, '{"startAtLogin":true}')
        [IO.File]::WriteAllText($recordPath, $case.Record)
        $registryWrites.Clear()
        Invoke-Autostart (Test-UserInstallExists) -Confirm:$false
        $isOn = $null -ne (Get-RunValue)
        if ($isOn -ne $case.WantRun) { throw "Autostart record '$($case.Name)': Run is $isOn, expected $($case.WantRun)." }
        if ((Test-Path -LiteralPath $recordPath) -eq $case.WantCleared) { throw "Autostart record '$($case.Name)': record clearing is wrong." }
        if ([IO.File]::ReadAllText($TraySettingsPath) -cne '{"startAtLogin":true}') { throw "Autostart record '$($case.Name)' rewrote the tray settings." }
        Remove-Item -LiteralPath $recordPath -Force -ErrorAction SilentlyContinue
    }
}
finally {
    $absolute = [IO.Path]::GetFullPath($fixture)
    if (-not $absolute.StartsWith($tempRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { throw 'Preference fixture cleanup escaped the temporary directory.' }
    foreach ($link in $receiptLinks) { if (Test-Path -LiteralPath $link) { [IO.Directory]::Delete($link) } }
    if (Test-Path -LiteralPath $fixture) { Remove-SafeTree $fixture }
}
Write-Output 'Receipt junction and fresh/update autostart checks passed using synthetic files and registry state.'

foreach ($name in @('Test-AccountMatchesSid', 'Test-InstalledTrayPath', 'Stop-RunningTray')) {
    $node = $asts | ForEach-Object { $_.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true) } | Select-Object -First 1
    if (-not $node) { throw "Missing tested function $name." }
    Invoke-Expression $node.Extent.Text
}
# A well-known local group supplies localized qualified/bare account spellings
# without creating an account or accessing a live scheduled task.
$testSid = 'S-1-5-32-544'
$testAccount = ([Security.Principal.SecurityIdentifier]::new($testSid)).Translate([Security.Principal.NTAccount]).Value
$testBareAccount = ($testAccount -split '\\')[-1]
foreach ($account in @($testSid, $testAccount, $testBareAccount)) {
    if (-not (Test-AccountMatchesSid $account $testSid)) { throw "Equivalent task account spelling was rejected: $account" }
    if (Test-AccountMatchesSid $account 'S-1-5-18') { throw 'Task identity must compare SIDs, not just accept a resolvable name.' }
}
$missingAccount = [Environment]::MachineName + '\__bp_missing_' + [Guid]::NewGuid().ToString('N').Substring(0, 6)
foreach ($account in @('', 'S-not-a-sid', $missingAccount)) {
    if (Test-AccountMatchesSid $account $testSid) { throw 'Empty/invalid/unresolvable task identities must be rejected.' }
}

# Synthetic processes cover an old installed --quit that never returns. Every
# process API is mocked; no executable is launched, slept on or stopped.
$MachineDir = Join-Path $tempRoot 'synthetic-machine-install'
$LegacyUserDir = Join-Path $tempRoot 'synthetic-legacy-install'
$TrayExe = Join-Path $MachineDir 'bubbleplay_tray.exe'
$fakeTrays = @(
    [pscustomobject]@{ Id = 101; Path = $TrayExe },
    [pscustomobject]@{ Id = 102; Path = (Join-Path $LegacyUserDir 'bubbleplay_tray.exe') },
    [pscustomobject]@{ Id = 103; Path = (Join-Path $MachineDir 'nested\bubbleplay_tray.exe') },
    [pscustomobject]@{ Id = 104; Path = (Join-Path ($MachineDir + '-other') 'bubbleplay_tray.exe') },
    [pscustomobject]@{ Id = 105; Path = (Join-Path $tempRoot 'unrelated\bubbleplay_tray.exe') },
    [pscustomobject]@{ Id = 106; Path = $null }
)
$fakeQuitter = [pscustomobject]@{ Id = 107; Path = $TrayExe }
$fakeQuitter | Add-Member -MemberType ScriptMethod -Name WaitForExit -Value {
    param([int]$Milliseconds)
    $script:quitWaitMilliseconds = $Milliseconds
    return $script:quitCompletes
}
$fakeQuitter | Add-Member -MemberType ScriptMethod -Name Dispose -Value { $script:quitDisposed = $true }
$fakeProcesses = @{}
foreach ($process in @($fakeTrays) + @($fakeQuitter)) { $fakeProcesses[[int]$process.Id] = $process }
$stoppedIds = [Collections.Generic.List[int]]::new()
$sleepMilliseconds = [Collections.Generic.List[int]]::new()
function Get-Process {
    param([string[]]$Name, [int]$Id, $ErrorAction)
    if ($PSBoundParameters.ContainsKey('Id')) {
        if ($script:swapTrayPid -and $Id -eq 101) { return [pscustomobject]@{ Id = 101; Path = (Join-Path $tempRoot 'unrelated\replacement.exe') } }
        if ($script:fakeProcesses.ContainsKey($Id)) { return $script:fakeProcesses[$Id] }
        return
    }
    if ($Name -contains 'bubbleplay_tray') { return $script:fakeTrays }
    # No adjacent host/app/agent processes in this fixture.
}
function Start-Process {
    param($FilePath, $ArgumentList, [switch]$Wait, [switch]$PassThru, $WindowStyle)
    if ($Wait -or -not $PassThru -or -not (Test-InstalledTrayPath $FilePath) -or $ArgumentList -ne '--quit') { throw 'Quit launch must use a verified install image and a bounded process wait.' }
    return $script:fakeQuitter
}
function Stop-Process {
    [CmdletBinding()]
    param([int[]]$Id, [Parameter(ValueFromPipeline = $true)]$InputObject, [switch]$Force)
    process {
        if ($InputObject) { throw 'Tray shutdown must stop explicit verified PIDs; adjacent process fixture is empty.' }
        foreach ($processId in @($Id)) { if ($processId -gt 0) { $script:stoppedIds.Add($processId) } }
    }
}
function Start-Sleep { param($Milliseconds) $script:sleepMilliseconds.Add([int]$Milliseconds) }
function Invoke-TrayStop {
    [CmdletBinding(SupportsShouldProcess = $true)]
    param()
    Stop-RunningTray
}
foreach ($quitCompletes in @($false, $true)) {
    foreach ($swapTrayPid in @($false, $true)) {
        $stoppedIds.Clear(); $stepDetails.Clear(); $sleepMilliseconds.Clear()
        $quitWaitMilliseconds = 0; $quitDisposed = $false
        Invoke-TrayStop -Confirm:$false
        if ($quitWaitMilliseconds -ne 10000 -or -not $quitDisposed) { throw 'Installed --quit must have a ten-second bound and release its process handle.' }
        $expected = if ($swapTrayPid) { '102,107' } else { '101,102,107' }
        if ((@($stoppedIds | Sort-Object) -join ',') -ne $expected) { throw 'Tray shutdown stopped an unrelated, nested or replaced process image.' }
        $expectedTimeouts = if ($quitCompletes) { 0 } else { 1 }
        if (@($stepDetails | Where-Object { $_ -like 'stop-tray warning *timed out*' }).Count -ne $expectedTimeouts) { throw 'Only quit timeouts must record the timeout fallback.' }
        $expectedSleep = if ($quitCompletes) { '1500' } else { '' }
        if (($sleepMilliseconds -join ',') -ne $expectedSleep) { throw 'Completed quit requests need one bounded poll grace; timed-out requests need no extra delay.' }
    }
}
Write-Output 'Task SID normalization and bounded, path-verified tray shutdown checks passed without live tasks or processes.'
# The logon task keeps the streaming host (the tray's child) at normal priority and never stops it on battery,
# idle end or a time limit. A synthetic task object covers every setting without a live task.
foreach ($name in @('Test-SamePath', 'Get-LogonTaskObjectProblem', 'Test-LogonTaskObject', 'Get-LogonTaskParts', 'Get-SetupOutcomeText', 'Format-ElevatedFailure', 'Remove-LegacyUserFiles')) {
    $node = $asts | ForEach-Object { $_.Find({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq $name }, $true) } | Select-Object -First 1
    if (-not $node) { throw "Missing tested function $name." }
    Invoke-Expression $node.Extent.Text
}
function New-FakeLogonTask {
    [pscustomobject]@{
        Actions = @([pscustomobject]@{ Execute = $TrayExe; Arguments = '' })
        Triggers = @([pscustomobject]@{ CimClass = [pscustomobject]@{ CimClassName = 'MSFT_TaskLogonTrigger' }; Enabled = $true; UserId = $testSid })
        Principal = [pscustomobject]@{ UserId = $testSid; RunLevel = 'Limited'; LogonType = 'Interactive' }
        Settings = [pscustomobject]@{ Priority = 4; ExecutionTimeLimit = 'PT0S'; DisallowStartIfOnBatteries = $false; StopIfGoingOnBatteries = $false
            IdleSettings = [pscustomobject]@{ StopOnIdleEnd = $false }; StartWhenAvailable = $true; MultipleInstances = 'IgnoreNew' }
    }
}
if (-not (Test-LogonTaskObject (New-FakeLogonTask) $testSid $TrayExe)) { throw 'The expected logon task must verify.' }
$logonBreaks = [ordered]@{
    'default priority 7'        = { param($t) $t.Settings.Priority = 7 }
    'execution time limit'      = { param($t) $t.Settings.ExecutionTimeLimit = 'PT72H' }
    'stops on battery'          = { param($t) $t.Settings.StopIfGoingOnBatteries = $true }
    'needs AC'                  = { param($t) $t.Settings.DisallowStartIfOnBatteries = $true }
    'stops at idle end'         = { param($t) $t.Settings.IdleSettings.StopOnIdleEnd = $true }
    'no start when available'   = { param($t) $t.Settings.StartWhenAvailable = $false }
    'parallel instances'        = { param($t) $t.Settings.MultipleInstances = 'Parallel' }
    'elevated'                  = { param($t) $t.Principal.RunLevel = 'Highest' }
    'other user'                = { param($t) $t.Principal.UserId = 'S-1-5-18' }
    'no trigger'                = { param($t) $t.Triggers = @() }
    'boot trigger'              = { param($t) $t.Triggers[0].CimClass.CimClassName = 'MSFT_TaskBootTrigger' }
    'other exe'                 = { param($t) $t.Actions[0].Execute = (Join-Path $tempRoot 'other\bubbleplay_tray.exe') }
}
foreach ($case in $logonBreaks.Keys) {
    $task = New-FakeLogonTask
    & $logonBreaks[$case] $task
    if (Test-LogonTaskObject $task $testSid $TrayExe) { throw "A logon task with '$case' must not verify." }
}

# The real shape of a task object (what Get-ScheduledTask returns), built offline from the registration's own
# parts: the check runs under strict mode and used to read a property the real object lacks (Settings.StopOnIdleEnd,
# which lives in IdleSettings), so a correct task failed verification with a bare false. A failure now names the check.
$InstallDir = Split-Path -Parent $TrayExe
$UserName = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$realSid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$parts = Get-LogonTaskParts
$realTask = New-ScheduledTask -Action $parts.Action -Trigger $parts.Trigger -Principal $parts.Principal -Settings $parts.Settings
$problem = Get-LogonTaskObjectProblem $realTask $realSid $TrayExe
if ($problem) { throw "A task built from the registration parts must verify: $problem" }
$realTask.Settings.Priority = 7
if ((Get-LogonTaskObjectProblem $realTask $realSid $TrayExe) -ne "priority is '7'") { throw 'A failed check must name itself and the value found.' }
$failureText = Format-ElevatedFailure 1 $null 'a check said no'
if ($failureText -notmatch 'exit code 1' -or $failureText -notmatch 'a check said no') { throw 'The parent message must carry the elevated child reason.' }
$rolledBack = 'The new version could not be set up (a task said no). The previous version is back.'
if ((Format-ElevatedFailure 1 $null $rolledBack) -cne $rolledBack) { throw 'A rollback is reported in exactly its own words.' }
if ((Format-ElevatedFailure 1 'restore-failed: x' $rolledBack) -notmatch 'marked incomplete') { throw 'An incomplete install is always named.' }

# A package without the app must not delete the legacy folder that holds the user's only copy.
$legacyApp = Join-Path $tempRoot 'synthetic-legacy-with-app'
[void][IO.Directory]::CreateDirectory($legacyApp)
[IO.File]::WriteAllText((Join-Path $legacyApp 'bubbleplay_app.exe'), 'x')
$LegacyUserDir = $legacyApp
$stepDetails.Clear()
try {
    function Remove-SafeTree { throw 'The legacy folder must be kept when the package brings no app.' }
    Remove-LegacyUserFiles @{ 'bubbleplay_tray.exe' = 'x' }
    if (-not (Test-Path -LiteralPath (Join-Path $legacyApp 'bubbleplay_app.exe'))) { throw 'The legacy app was removed.' }
    if (@($stepDetails | Where-Object { $_ -like 'legacy-files warning *bubbleplay_app.exe*' }).Count -ne 1) { throw 'Keeping the legacy app must be reported as a warning.' }
}
finally {
    if ([IO.Path]::GetFullPath($legacyApp).StartsWith($tempRoot + '\', [StringComparison]::OrdinalIgnoreCase)) { Remove-Item -LiteralPath $legacyApp -Recurse -Force }
}
Write-Output 'Logon task settings and legacy-app retention checks passed with synthetic objects.'

