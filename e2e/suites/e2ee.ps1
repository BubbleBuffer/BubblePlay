# Proof that sealed media (docs/architecture/relay-e2ee.md) holds against the real host, the real app and the real relay.
# A recording tap (tools/tap.mjs) sits between all of them and the relay. It records every binary message of the media
# sockets (size and the 16-byte clear prefix only) and, when armed, misbehaves toward the viewer on its media socket:
# one changed byte, a replayed record, two swapped records, an unsealed BPV4 message, records of an earlier session, a reused
# open record. The app must name the failed check in its log, close that media socket, recover on a new one and end the
# session with one plain error at the third refusal. Only meaningful in a build whose host and app announce `media-aead-v1`.

. "$PSScriptRoot/session.ps1"   # Connect-Session, Leave-Session, Get-HostLogLines and the pairing helpers

$script:RefusedText = 'failed its encryption checks'

function Get-TapStatus { Invoke-RestMethod "http://127.0.0.1:$($Relay.Tap.Control)/status" -TimeoutSec 5 }
function Set-TapArm([string]$Mode, [int]$Times = 1) { $null = Invoke-RestMethod "http://127.0.0.1:$($Relay.Tap.Control)/arm?mode=$Mode&times=$Times" -TimeoutSec 5 }
function Clear-TapArm { $null = Invoke-RestMethod "http://127.0.0.1:$($Relay.Tap.Control)/disarm" -TimeoutSec 5 }

# The lines of the viewer app's own logs that contain $Text.
function Get-ViewerLogLines([string]$Text) {
  @(Get-ChildItem $script:Apps['viewer'].Data -Recurse -File -ErrorAction SilentlyContinue |
      Select-String -Pattern $Text -SimpleMatch -ErrorAction SilentlyContinue | ForEach-Object { $_.Line })
}

# A fresh viewer process (the refusal count and the media state of one case never leak into the next; the paired PC stays).
function Restart-Viewer {
  $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
  Use-App 'viewer'
}

# Runs the recording checker over what the tap has so far.
function Invoke-RecordingCheck([int]$Min = 0, [string]$Label = '', [string[]]$Extra = @()) {
  $tool = Join-Path $PSScriptRoot '..\tools\check-recording.mjs'
  $out = & node $tool $Relay.Tap.Recording --min $Min @Extra 2>&1 | ForEach-Object { "$_" }
  $code = $LASTEXITCODE
  $name = if ($Label) { "recording-check-$Label.txt" } else { 'recording-check.txt' }
  [IO.File]::WriteAllText((Join-Path $Relay.Tap.Out $name), ($out -join "`n"))
  Write-Host (($out | Select-Object -Last 3) -join "`n")
  Assert-Equal $code 0 "the recording check ($Label): $(($out | Where-Object { $_ -match 'violation|VIOLATION|#|only' } | Select-Object -First 6) -join ' | ')"
}

# One misbehaving-tap case: arms the tap, connects, and checks that the app named the check, closed the attacked media socket and
# recovered on a new one (a clean socket that carried records after the attacked one).
function Invoke-RefusalCase([string]$Mode, [string[]]$Checks, [int]$Times = 1) {
  Restart-Viewer
  $before = @{}
  foreach ($c in $Checks) { $before[$c] = @(Get-ViewerLogLines "media refused $c").Count }
  $inj0 = @((Get-TapStatus).injections).Count
  Set-TapArm $Mode $Times
  Connect-Session
  foreach ($c in $Checks) {
    $null = Wait-Until { @(Get-ViewerLogLines "media refused $c").Count -gt $before[$c] } 30 "the app logs 'media refused $c'"
  }
  $st = Get-TapStatus
  $inj = @($st.injections | Select-Object -Skip $inj0)
  Assert-True ($inj.Count -ge 1) "the tap really changed the traffic (mode $Mode); injections: $($inj.Count)"
  $attacked = @($st.conns | Where-Object { $_.attack -and $_.injectedAt -ne $null })
  Assert-True ($attacked.Count -ge 1) 'an attacked media socket exists'
  foreach ($a in $attacked | Select-Object -Last $Checks.Count) {
    Assert-True ($a.closedBy -eq 'client') "the app closed the attacked media socket (conn $($a.conn), closed by '$($a.closedBy)')"
    Assert-True $a.closedAfterInject "the attacked media socket closed after the change (conn $($a.conn))"
  }
  $lastAttacked = ($attacked | Select-Object -Last 1).conn
  $later = @($st.conns | Where-Object { $_.conn -gt $lastAttacked -and $_.path -eq '/media-ws' -and -not $_.attack -and $_.s2cBinary -ge 3 })
  Assert-True ($later.Count -ge 1) 'the app recovered: a later media socket carried sealed records'
  Write-Info ("{0}: injected {1}; app lines: {2}" -f $Mode, (($inj | ForEach-Object { "$($_.mode)@$($_.idx)" }) -join ','), ((($Checks | ForEach-Object { Get-ViewerLogLines "media refused $_" | Select-Object -Last 1 }) | ForEach-Object { ($_ -replace '^.*(media refused[^"]*).*$', '$1') }) -join ' | '))
}

# ---- Files: sealed transfers through the same tap -------------------------------------------------------------------------------
if (-not ('E2eDialog' -as [type])) {
  Add-Type -TypeDefinition @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class E2eDialog {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  // The visible common dialog (class #32770) of the process, or zero.
  public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p != pid || !IsWindowVisible(h)) return true; var c = new StringBuilder(64); GetClassName(h, c, 64); if (c.ToString() == "#32770") { found = h; return false; } return true; }, IntPtr.Zero);
    return found;
  }
  public static bool Front(uint pid) { IntPtr h = Find(pid); if (h == IntPtr.Zero) return false; if (GetForegroundWindow() != h) SetForegroundWindow(h); return GetForegroundWindow() == h; }
}
'@
}

function New-TestFile([string]$Tag) {
  $dir = Join-Path $RunDir 'e2ee-files'
  New-Item -ItemType Directory -Force $dir | Out-Null
  $name = 'bp-e2ee-{0}-{1}.bin' -f $Tag, (New-RandomHex 6)
  $path = Join-Path $dir $name
  $bytes = [byte[]]::new(400000)
  [Security.Cryptography.RandomNumberGenerator]::Fill($bytes)
  [IO.File]::WriteAllBytes($path, $bytes)
  $null = Invoke-RestMethod ("http://127.0.0.1:$($Relay.Tap.Control)/watch?id=$Tag&name=" + [Uri]::EscapeDataString($name) + '&path=' + [Uri]::EscapeDataString($path)) -TimeoutSec 5
  [pscustomobject]@{ Name = $name; Path = $path; Hash = (Get-FileHash $path -Algorithm SHA256).Hash; Size = 400000 }
}

# Where the app saves downloads: the Windows known folder, `Downloads\BubblePlay` (a runner's own, never a person's PC).
function Get-ViewerDownloadsDir {
  $dl = (New-Object -ComObject Shell.Application).NameSpace('shell:Downloads').Self.Path
  Join-Path $dl 'BubblePlay'
}
function Get-PcReceivedFiles { @(Get-ChildItem (Join-Path $RunDir 'host-downloads') -Recurse -File -ErrorAction SilentlyContinue) }

function Open-FilesPanel {
  Use-App 'viewer'
  Ensure-Strip
  Tap-Label 'Files'
  Wait-BbContains 'Choose files' 15
}

# "Choose files" opens the system dialog: the path goes in through the clipboard, as a person pastes it, and Enter.
function Send-FileThroughDialog([string]$Path) {
  $appPid = Get-ViewerPid
  Tap-Label ('Choose files' + [char]0x2026)
  $null = Wait-Until { [E2eDialog]::Find([uint32]$appPid) -ne [IntPtr]::Zero } 20 'the system file dialog opens'
  Set-Clipboard -Value $Path
  $null = Wait-Until { $script:dlgFront = $false; Invoke-Input { $script:dlgFront = [E2eDialog]::Front([uint32]$appPid) }; $script:dlgFront } 15 'the file dialog is in front'
  Start-Sleep -Milliseconds 500
  Invoke-Input { Assert-InputGoesToApp $appPid; [E2eInput]::Chord([uint16[]](0x11, 0x56)) }
  Start-Sleep -Milliseconds 400
  Invoke-Input { Assert-InputGoesToApp $appPid; [E2eInput]::Chord([uint16[]](0x0D)) }
  $null = Wait-Until { [E2eDialog]::Find([uint32]$appPid) -eq [IntPtr]::Zero } 20 'the file dialog closes'
}

# The PC offers a file the way the Send To menu does: a spool request the host picks up.
function Offer-FromPc([string]$Path) {
  $dir = Join-Path $RunDir 'host-sendto'
  New-Item -ItemType Directory -Force $dir | Out-Null
  $ms = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $json = @{ protocol = 1; createdMs = $ms; paths = @($Path) } | ConvertTo-Json -Compress
  $tmp = Join-Path $dir "$ms.tmp"
  [IO.File]::WriteAllText($tmp, $json, [Text.UTF8Encoding]::new($false))
  Move-Item $tmp (Join-Path $dir "$ms.json")
}

function Start-FileCase {
  Restart-Viewer
  Connect-Session
  Open-FilesPanel
}
function Invoke-Upload($File) { Send-FileThroughDialog $File.Path }
function Invoke-Download($File) {
  Offer-FromPc $File.Path
  Wait-BbContains 'from PC' 30
  Tap-Label 'Download'
}
function Assert-NoLeftovers([string]$Name, [string]$Where) {
  $dirs = @((Join-Path $RunDir 'host-downloads'), (Get-ViewerDownloadsDir))
  $found = @($dirs | Where-Object { Test-Path $_ } | ForEach-Object { Get-ChildItem $_ -Recurse -File -ErrorAction SilentlyContinue } | Where-Object { $_.Name -like "$Name*" })
  Assert-Equal $found.Count 0 "files named like '$Name' on the receiving side after the failed transfer ($Where): $(($found | ForEach-Object { $_.FullName }) -join ', ')"
}
# One refused transfer: the app's row says "Stopped (<check>)" once, the check is the expected one, nothing is left under the name.
function Assert-RefusedTransfer($File, [string]$Mode, [string]$Check, [string]$Where) {
  $null = Wait-Until { @(Get-BbNodes | Where-Object { $_.Label -and $_.Label -like '*Stopped (e2ee-*' }).Count -ge 1 } 60 "the transfer row says it stopped ($Mode)"
  $rows = @(Get-BbNodes | Where-Object { $_.Label -and $_.Label -like '*Stopped (*' } | ForEach-Object { $_.Label })
  Write-Info "$Mode : rows: $($rows -join ' | ')"
  Assert-Equal $rows.Count 1 "error rows on screen ($Mode)"
  Assert-True ($rows[0] -like "*Stopped ($Check)*") "the row names $Check: $($rows[0])"
  $st = Get-TapStatus
  Assert-True (@($st.injections | Where-Object { $_.mode -eq $Mode }).Count -ge 1) "the tap really changed the file traffic ($Mode)"
  Assert-NoLeftovers $File.Name $Where
  $log = @(Get-HostLogLines 'sealed file transfer refused')
  $last = $log | Select-Object -Last 1
  Write-Info "host log: $($log.Count) line(s) 'sealed file transfer refused'; last: $last"
  $script:Desktop = Set-DesktopSize 1920 1080
  $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
  $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
  foreach ($a in 'host-ui', 'viewer') { Use-App $a; Run-J 'first-run' }
  $null = Pair-ByHand

  Invoke-Test 'sealed media: a picture arrives, the session says Connected and the relay carried only sealed records' {
    Connect-Session
    Assert-True (Test-RelayPresence $Relay $HostInfo.PcId) 'the relay still reports the PC online'
    # The host sends a picture continuously only while something changes; wait until enough records have crossed the relay.
    $null = Wait-Until { $s = Get-TapStatus; @($s.conns | Where-Object { $_.path -eq '/media-ws' -and $_.s2cBinary -ge 10 }).Count -ge 1 } 60 'ten sealed records reached the viewer'
    $st = Get-TapStatus
    Assert-True (@($st.conns | Where-Object { $_.path -eq '/media-ws' }).Count -ge 1) 'the session uses the WSS media socket'
    Invoke-RecordingCheck 10 'connect'
  }

  Invoke-Test '(a) one changed byte in a sealed record: e2ee-open, socket closed, recovery' { Invoke-RefusalCase 'flip' @('e2ee-open') }
  Invoke-Test '(b) a replayed record: e2ee-counter, socket closed, recovery' { Invoke-RefusalCase 'replay' @('e2ee-counter') }
  Invoke-Test '(c) two records swapped: e2ee-counter, socket closed, recovery' { Invoke-RefusalCase 'swap' @('e2ee-counter') }
  Invoke-Test '(d) a sealed record replaced by an unsealed BPV4 message: e2ee-plain, socket closed, recovery' { Invoke-RefusalCase 'plain' @('e2ee-plain') }
  Invoke-Test '(e) records of an earlier session injected into a new one: e2ee-open, socket closed, recovery' {
    Assert-True ((Get-TapStatus).storeReady) 'the tap holds records of an earlier session'
    Invoke-RefusalCase 'stale' @('e2ee-open')
  }
  Invoke-Test '(e2) the open record of the first socket reused on the next one, after a refusal: e2ee-open twice (every attempt has its own handshake keys, so e2ee-salt is not reachable on the wire)' {
    $two = @(Get-ViewerLogLines 'media refused e2ee-open (2 of 3)').Count
    $salt = @(Get-ViewerLogLines 'media refused e2ee-salt').Count
    Invoke-RefusalCase 'salt' @('e2ee-open')
    $null = Wait-Until { @(Get-ViewerLogLines 'media refused e2ee-open (2 of 3)').Count -gt $two } 30 "the app logs 'media refused e2ee-open (2 of 3)' for the reused open record"
    Write-Info ('e2ee-salt lines meanwhile: ' + (@(Get-ViewerLogLines 'media refused e2ee-salt').Count - $salt))
  }

  Invoke-Test 'a third refusal ends the session with one plain error' {
    Restart-Viewer
    $before = @(Get-ViewerLogLines 'media refused e2ee-open').Count
    $inj0 = @((Get-TapStatus).injections).Count
    Set-TapArm 'flip' 3
    Use-App 'viewer'
    $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
    Assert-True $connect 'the PC row has a Connect button'
    Tap-Id $connect.Ident
    Wait-BbContains $script:RefusedText 90
    foreach ($n in 1..3) { Assert-True (@(Get-ViewerLogLines "media refused e2ee-open ($n of 3)").Count -ge 1) "the log has 'media refused e2ee-open ($n of 3)'" }
    $st = Get-TapStatus
    Assert-Equal (@($st.injections).Count - $inj0) 3 'media sockets the tap attacked'
    Assert-True (-not (Test-BbContains 'Connected')) 'the session does not say Connected'
    Write-Info ('plain error on screen: ' + (@(Get-BbNodes | Where-Object { $_.Label -and $_.Label.Contains($script:RefusedText) } | ForEach-Object { $_.Label }) -join ' | '))
  }

  Invoke-Test '(f) the plain auth-hello with its caps removed: no downgrade, no unsealed media' {
    Restart-Viewer
    $media0 = @((Get-TapStatus).conns | Where-Object { $_.path -eq '/media-ws' }).Count
    $inj0 = @((Get-TapStatus).injections).Count
    Set-TapArm 'caps' 1
    Use-App 'viewer'
    $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
    Assert-True $connect 'the PC row has a Connect button'
    Tap-Id $connect.Ident
    $null = Wait-Until { @((Get-TapStatus).injections).Count -gt $inj0 } 60 'the tap rewrites the auth-hello'
    # A bounded look: the session must not come up, and no media socket may open, while the rewritten hello is in play.
    $up = $false
    try { $null = Wait-Until { Test-BbContains 'Connected' } 40 'the session says Connected'; $up = $true } catch { }
    Clear-TapArm
    $media1 = @((Get-TapStatus).conns | Where-Object { $_.path -eq '/media-ws' }).Count
    Write-Info ("caps rewrite: session up = $up; media sockets opened meanwhile = $($media1 - $media0)")
    Assert-True (-not $up) 'the session did not come up with the rewritten hello (the hello is bound into the handshake)'
    Assert-Equal ($media1 - $media0) 0 'media sockets opened while the hello was rewritten'
  }

  Invoke-Test 'files: an upload and a download cross the relay sealed, and arrive intact under their names' {
    Start-FileCase
    $up = New-TestFile 'up'
    Invoke-Upload $up
    Wait-BbContains 'Saved in Downloads' 90
    $got = @(Get-PcReceivedFiles | Where-Object { $_.Name -eq $up.Name })
    Assert-Equal $got.Count 1 'copies of the uploaded file under its name on the PC'
    Assert-Equal (Get-FileHash $got[0].FullName -Algorithm SHA256).Hash $up.Hash 'SHA-256 of the file on the PC'
    Assert-Equal @(Get-PcReceivedFiles | Where-Object { $_.Name -like '*.part' -or $_.Name -like '*.tmp' }).Count 0 'temporary files left on the PC'
    $down = New-TestFile 'down'
    Invoke-Download $down
    $dest = Join-Path (Get-ViewerDownloadsDir) $down.Name
    $null = Wait-Until { Test-Path $dest } 90 'the downloaded file appears under its name'
    $null = Wait-Until { Test-BbContains 'Downloaded' } 30 'the row says Downloaded'
    Assert-Equal (Get-FileHash $dest -Algorithm SHA256).Hash $down.Hash 'SHA-256 of the downloaded file'
    Assert-Equal @(Get-ChildItem (Get-ViewerDownloadsDir) -File | Where-Object { $_.Name -like "$($down.Name)*" -and $_.Name -ne $down.Name }).Count 0 'temporary files next to the download'
    Invoke-RecordingCheck 0 'files' @('--min-data', '5')
  }

  Invoke-Test 'files: one changed byte in an upload chunk stops the transfer, nothing is kept' {
    Start-FileCase
    $f = New-TestFile 'upflip'
    Set-TapArm 'fflip-up' 1
    Invoke-Upload $f
    Assert-RefusedTransfer $f 'fflip-up' 'e2ee-open' 'PC'
  }
  Invoke-Test 'files: a changed byte in a download chunk stops the transfer, nothing is kept' {
    Start-FileCase
    $f = New-TestFile 'downflip'
    Set-TapArm 'fflip-down' 1
    Invoke-Download $f
    Assert-RefusedTransfer $f 'fflip-down' 'e2ee-open' 'viewer'
  }
  Invoke-Test 'files: an upload whose last chunk is dropped before DONE stops, nothing is kept' {
    Start-FileCase
    $f = New-TestFile 'upcut'
    Set-TapArm 'fcut-up' 1
    Invoke-Upload $f
    Assert-RefusedTransfer $f 'fcut-up' 'e2ee-incomplete' 'PC'
  }
  Invoke-Test 'files: a download whose last chunk is dropped before DONE stops, nothing is kept' {
    Start-FileCase
    $f = New-TestFile 'downcut'
    Set-TapArm 'fcut-down' 1
    Invoke-Download $f
    Assert-RefusedTransfer $f 'fcut-down' 'e2ee-incomplete' 'viewer'
  }

  Invoke-Test 'the whole recording: no cleartext media on any socket, in any case' {
    Invoke-RecordingCheck 10 'all'
    Clear-TapArm
  }
}
, '$1')"
}

function Invoke-Suite-e2ee {
  $script:Desktop = Set-DesktopSize 1920 1080
  $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
  $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
  foreach ($a in 'host-ui', 'viewer') { Use-App $a; Run-J 'first-run' }
  $null = Pair-ByHand

  Invoke-Test 'sealed media: a picture arrives, the session says Connected and the relay carried only sealed records' {
    Connect-Session
    Assert-True (Test-RelayPresence $Relay $HostInfo.PcId) 'the relay still reports the PC online'
    # The host sends a picture continuously only while something changes; wait until enough records have crossed the relay.
    $null = Wait-Until { $s = Get-TapStatus; @($s.conns | Where-Object { $_.path -eq '/media-ws' -and $_.s2cBinary -ge 10 }).Count -ge 1 } 60 'ten sealed records reached the viewer'
    $st = Get-TapStatus
    Assert-True (@($st.conns | Where-Object { $_.path -eq '/media-ws' }).Count -ge 1) 'the session uses the WSS media socket'
    Invoke-RecordingCheck 10 'connect'
  }

  Invoke-Test '(a) one changed byte in a sealed record: e2ee-open, socket closed, recovery' { Invoke-RefusalCase 'flip' @('e2ee-open') }
  Invoke-Test '(b) a replayed record: e2ee-counter, socket closed, recovery' { Invoke-RefusalCase 'replay' @('e2ee-counter') }
  Invoke-Test '(c) two records swapped: e2ee-counter, socket closed, recovery' { Invoke-RefusalCase 'swap' @('e2ee-counter') }
  Invoke-Test '(d) a sealed record replaced by an unsealed BPV4 message: e2ee-plain, socket closed, recovery' { Invoke-RefusalCase 'plain' @('e2ee-plain') }
  Invoke-Test '(e) records of an earlier session injected into a new one: e2ee-open, socket closed, recovery' {
    Assert-True ((Get-TapStatus).storeReady) 'the tap holds records of an earlier session'
    Invoke-RefusalCase 'stale' @('e2ee-open')
  }
  Invoke-Test '(e2) the open record of the first socket reused on the next one, after a refusal: e2ee-open twice (every attempt has its own handshake keys, so e2ee-salt is not reachable on the wire)' {
    $two = @(Get-ViewerLogLines 'media refused e2ee-open (2 of 3)').Count
    $salt = @(Get-ViewerLogLines 'media refused e2ee-salt').Count
    Invoke-RefusalCase 'salt' @('e2ee-open')
    $null = Wait-Until { @(Get-ViewerLogLines 'media refused e2ee-open (2 of 3)').Count -gt $two } 30 "the app logs 'media refused e2ee-open (2 of 3)' for the reused open record"
    Write-Info ('e2ee-salt lines meanwhile: ' + (@(Get-ViewerLogLines 'media refused e2ee-salt').Count - $salt))
  }

  Invoke-Test 'a third refusal ends the session with one plain error' {
    Restart-Viewer
    $before = @(Get-ViewerLogLines 'media refused e2ee-open').Count
    $inj0 = @((Get-TapStatus).injections).Count
    Set-TapArm 'flip' 3
    Use-App 'viewer'
    $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
    Assert-True $connect 'the PC row has a Connect button'
    Tap-Id $connect.Ident
    Wait-BbContains $script:RefusedText 90
    foreach ($n in 1..3) { Assert-True (@(Get-ViewerLogLines "media refused e2ee-open ($n of 3)").Count -ge 1) "the log has 'media refused e2ee-open ($n of 3)'" }
    $st = Get-TapStatus
    Assert-Equal (@($st.injections).Count - $inj0) 3 'media sockets the tap attacked'
    Assert-True (-not (Test-BbContains 'Connected')) 'the session does not say Connected'
    Write-Info ('plain error on screen: ' + (@(Get-BbNodes | Where-Object { $_.Label -and $_.Label.Contains($script:RefusedText) } | ForEach-Object { $_.Label }) -join ' | '))
  }

  Invoke-Test '(f) the plain auth-hello with its caps removed: no downgrade, no unsealed media' {
    Restart-Viewer
    $media0 = @((Get-TapStatus).conns | Where-Object { $_.path -eq '/media-ws' }).Count
    $inj0 = @((Get-TapStatus).injections).Count
    Set-TapArm 'caps' 1
    Use-App 'viewer'
    $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
    Assert-True $connect 'the PC row has a Connect button'
    Tap-Id $connect.Ident
    $null = Wait-Until { @((Get-TapStatus).injections).Count -gt $inj0 } 60 'the tap rewrites the auth-hello'
    # A bounded look: the session must not come up, and no media socket may open, while the rewritten hello is in play.
    $up = $false
    try { $null = Wait-Until { Test-BbContains 'Connected' } 40 'the session says Connected'; $up = $true } catch { }
    Clear-TapArm
    $media1 = @((Get-TapStatus).conns | Where-Object { $_.path -eq '/media-ws' }).Count
    Write-Info ("caps rewrite: session up = $up; media sockets opened meanwhile = $($media1 - $media0)")
    Assert-True (-not $up) 'the session did not come up with the rewritten hello (the hello is bound into the handshake)'
    Assert-Equal ($media1 - $media0) 0 'media sockets opened while the hello was rewritten'
  }

  Invoke-Test 'the whole recording: no cleartext media on any socket, in any case' {
    Invoke-RecordingCheck 10 'all'
  }
}
