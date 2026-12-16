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
function Invoke-RecordingCheck([int]$Min = 0, [string]$Label = '') {
  $tool = Join-Path $PSScriptRoot '..\tools\check-recording.mjs'
  $out = & node $tool $Relay.Tap.Recording --min $Min 2>&1 | ForEach-Object { "$_" }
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
