# Deliverable 1: pairing and the main screen, no video. Two instances of the real app run on the machine:
#   host-ui  sees the host's Devices pipe, so it shows the "This PC" side (Pair, Allow, Deny, Revoke);
#   viewer   cannot see the pipe (test hook), so it is the app on another PC: Add a PC, the number, the PC list.
# The Devices pipe observer ($Pipe) says what the host itself reports, as ground truth next to what the screens show.

$J = Join-Path $PSScriptRoot '..\journeys'
function Run-J([string]$Name, [hashtable]$Vars = @{}) { Invoke-Journey (Join-Path $J "$Name.yaml") $Vars }

# Host side: opens a pairing window through the screen and returns what the host reports (code, link, PC ID).
function Open-PairingWindow {
  Reset-Screens
  Use-App 'host-ui'
  $mark = $Pipe.Mark()
  Run-J 'host-start'
  $w = $Pipe.WaitFor('pairWaiting', $mark, 20000)
  Assert-True $w 'the host reports an open pairing window'
  Add-Secret $w.codeDisplay; Add-Secret $w.qrUri
  $w
}

# Closes whatever a failed test left open (the host dialog, the Add a PC form) so the next test starts from the home screen.
function Reset-Screens {
  Use-App 'host-ui'
  foreach ($id in 'this-pc.cancel-pairing', 'this-pc.close-pairing') { if (Test-BbId $id) { Tap-Id $id; Start-Sleep -Milliseconds 500 } }
  if (Test-BbId 'this-pc.deny') { Tap-Id 'this-pc.deny'; Start-Sleep -Milliseconds 500 }
  Use-App 'viewer'
  if (Test-BbId 'pair.cancel') { Tap-Id 'pair.cancel'; Start-Sleep -Milliseconds 500 }
  if (Test-BbText 'Back to PCs') { Tap-Label 'Back to PCs'; Start-Sleep -Milliseconds 500 }
}

# Viewer side: opens Add a PC and types the PC ID, code and relay.
function Enter-PairingByHand($Window, [string]$Code = $null, [string]$RelayText = $null) {
  Use-App 'viewer'
  Run-J 'open-add-pc'
  Set-PairField 'PcId' (Format-PcId $Window.pcId)
  Set-PairField 'Code' $(if ($Code) { $Code } else { $Window.codeDisplay })
  Set-PairField 'Relay' $(if ($RelayText) { $RelayText } else { $Relay.Origin })
}

# From "Pair" to "Allow" on the host: both sides show the same number, then the host allows.
function Complete-PairingAllow($Mark) {
  Use-App 'viewer'
  Run-J 'pair'
  $shown = Wait-ShownNumber
  $req = $Pipe.WaitFor('pairRequest', $Mark, 30000)
  Assert-True $req 'the host receives the pairing request'
  Assert-Equal $shown (Get-Digits $req.sasDisplay) 'the number on the viewer'
  Use-App 'host-ui'
  Wait-BbContains 'Comparison number'
  Assert-Equal (Wait-ShownNumber) (Get-Digits $req.sasDisplay) 'the comparison number on the PC'
  Run-J 'host-allow'
  Assert-True ($Pipe.WaitFor('pairDone', $Mark, 30000)) 'the host reports the pairing done'
  Use-App 'viewer'
  Run-J 'viewer-done'
}

# Host Revoke through the screen, then the viewer forgets the PC: leaves both sides unpaired for the next scenario.
function Revoke-OnHost {
  Use-App 'host-ui'
  $list = $Pipe.Last('list')
  Assert-True ($list -and @($list.devices).Count -ge 1) 'the host lists a paired device'
  $dev = @($list.devices)[0]
  $mark = $Pipe.Mark()
  Tap-Id "this-pc.revoke.$($dev.id)"
  Wait-BbContains 'Revoke '
  Tap-Id 'confirm-ok'
  $null = Wait-Until { $Pipe.Pump(300); $l = $Pipe.Last('list'); $l -and @($l.devices).Count -eq 0 } 20 'the host list is empty after Revoke'
}
function Forget-OnViewer {
  Use-App 'viewer'
  Tap-LabelLike 'Actions for *'
  Wait-BbId 'home.pc.forget'
  Tap-Id 'home.pc.forget'
  Tap-Id 'confirm-ok'
  Wait-BbContains 'No PCs yet'
}
# A scenario starts from a clean state: no dialogs, nothing paired on the host, a fresh app on the viewer side.
function Reset-State {
  Reset-Screens
  $l = $Pipe.Last('list')
  if ($l -and @($l.devices).Count -gt 0) {
    foreach ($d in @($l.devices)) { $Pipe.Send(@{ type = 'revoke'; id = $d.id }) }
    $null = Wait-Until { $Pipe.Pump(300); @($Pipe.Last('list').devices).Count -eq 0 } 20 'the host list is empty'
  }
  Stop-E2EApp 'viewer'
  Remove-Item $script:Apps['viewer'].Data -Recurse -Force
  $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
  Run-J 'first-run'
}

# A complete pairing by hand, as the start of the scenarios that need a paired PC.
function Pair-ByHand {
  $w = Open-PairingWindow
  $mark = $Pipe.Mark()
  Enter-PairingByHand $w
  Complete-PairingAllow $mark
  $w
}

function Invoke-Suite-pairing {
  Invoke-Test 'first run creates a key on both apps' {
    $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
    $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
    foreach ($a in 'host-ui', 'viewer') { Use-App $a; Run-J 'first-run' }
    Use-App 'host-ui'
    Wait-BbId 'this-pc.let-connect'
  }

  # A user closes BubblePlay and opens it again while the host keeps running: the app must find the host again.
  Invoke-Test 'closing and reopening the app: the running host is found again' {
    foreach ($how in 'closed with its window', 'ended') {
      Use-App 'host-ui'
      Wait-BbId 'this-pc.let-connect' 30
      if ($how -eq 'ended') { Stop-E2EApp 'host-ui' } else { Close-E2EApp 'host-ui' }
      $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
      try { Wait-BbId 'this-pc.let-connect' 30 }
      catch {
        $down = @(Get-ChildItem $script:Apps['host-ui'].Data -Recurse -File -ErrorAction SilentlyContinue | Select-String -Pattern 'the host link is down' | ForEach-Object { $_.Line })
        throw "after the app was $how and reopened it does not find the host (host process alive: $(Test-Tracked 'host'); test process env suffix: '$([Environment]::GetEnvironmentVariable('BUBBLEPLAY_TEST_PIPE_SUFFIX', 'Process'))'; app log: $($down -join ' | ')): $_"
      }
    }
  }

  Invoke-Test 'pair with the quick-connect link (Copy link, paste), Allow, and the PC is listed' {
    Reset-State
    $w = Open-PairingWindow
    Assert-True $w.qrUri.StartsWith('bubbleplay://pair?') 'the link is a bubbleplay://pair link'
    Use-App 'host-ui'
    Tap-Id 'this-pc.copy-link'
    $null = Wait-Until { (Get-Clipboard -Raw).Trim() -eq $w.qrUri } 10 'Copy link puts the quick-connect link on the clipboard'
    $mark = $Pipe.Mark()
    Use-App 'viewer'
    Run-J 'open-add-pc'
    $null = Invoke-PasteLink
    Assert-True (Test-ShowsId $w.pcId) 'reading the link fills in the PC ID'
    Assert-True (Test-BbContains $Relay.Origin) 'reading the link fills in the relay'
    Complete-PairingAllow $mark
    Use-App 'viewer'
    Assert-True (Test-ShowsId $w.pcId) 'the new PC is listed by its ID'
    Assert-True (Test-RelayPresence $Relay $w.pcId) 'the relay reports the PC online'
    Assert-True (@($Pipe.Last('list').devices).Count -eq 1) 'the host lists the paired device'
  }

  Invoke-Test 'the Paste button reads a link copied after Add a PC was opened' {
    Reset-State
    $w = Open-PairingWindow
    Use-App 'viewer'
    Run-J 'open-add-pc'
    Use-App 'host-ui'
    Tap-Id 'this-pc.copy-link'
    $null = Wait-Until { (Get-Clipboard -Raw).Trim() -eq $w.qrUri } 10 'Copy link puts the link on the clipboard'
    $mark = $Pipe.Mark()
    Use-App 'viewer'
    Invoke-PasteLink -Button
    Assert-True (Test-ShowsId $w.pcId) 'the Paste button fills in the PC ID'
    Complete-PairingAllow $mark
  }

  Invoke-Test 'pair by typing PC ID, code and relay' {
    Reset-State
    $w = Pair-ByHand
    Use-App 'viewer'
    Assert-True (Test-ShowsId $w.pcId) 'the new PC is listed by its ID'
  }

  Invoke-Test 'a real Escape press closes the pairing dialog on the PC and the Add a PC form' {
    Reset-State
    $null = Open-PairingWindow
    Use-App 'host-ui'
    Send-Escape $script:Apps['host-ui'].Pid
    Wait-BbId 'this-pc.let-connect'
    Use-App 'viewer'
    Run-J 'open-add-pc'
    Send-Escape $script:Apps['viewer'].Pid
    Wait-BbId 'home.add-pc'
  }

  Invoke-Test 'Deny shows as denied' {
    Reset-State
    $w = Open-PairingWindow
    $mark = $Pipe.Mark()
    Enter-PairingByHand $w
    Use-App 'viewer'; Run-J 'pair'
    $null = Wait-ShownNumber
    Use-App 'host-ui'; Wait-BbContains 'Comparison number'; Run-J 'host-deny'
    Assert-True ($Pipe.WaitFor('pairDenied', $mark, 30000)) 'the host reports the pairing denied'
    Use-App 'viewer'
    Wait-BbContains 'Pairing denied'
    Tap-Label 'Close'
    Assert-True (-not (Test-ShowsId $w.pcId)) 'a denied PC is not listed'
  }

  Invoke-Test 'a wrong code shows its error and a later correct try works' {
    Reset-State
    $w = Open-PairingWindow
    $mark = $Pipe.Mark()
    $wrong = ($w.codeDisplay.Substring(0, $w.codeDisplay.Length - 1)) + $(if ($w.codeDisplay.EndsWith('2')) { '3' } else { '2' })
    Enter-PairingByHand $w -Code $wrong
    Run-J 'submit-expect-error' @{ ERROR_TITLE = 'Pairing did not start' }
    Wait-BbContains 'The relay did not accept the code'
    Assert-True (Test-ShowsId $w.pcId) 'the form kept the PC ID'
    # The message is not enough: the wrong code must not have got as far as the owner, and nothing may be paired.
    Assert-True (-not $Pipe.WaitFor('pairRequest', $mark, 3000)) 'the owner was asked about a pairing that used the wrong code'
    Assert-True (@($Pipe.Last('list').devices).Count -eq 0) 'the host lists no paired device after the wrong code'
    Set-PairField 'Code' $w.codeDisplay
    Complete-PairingAllow $mark
    Use-App 'viewer'
    Assert-True (Test-ShowsId $w.pcId) 'the PC is listed after the correct code'
  }

  Invoke-Test 'an expired code shows its error and a new code works' {
    Reset-State
    $before = $Pipe.Mark()
    $w = Open-PairingWindow
    Use-App 'host-ui'
    Assert-True ($Pipe.WaitFor('pairExpired', $before, 90000)) 'the host reports the code expired'
    Wait-BbContains 'Code expired'
    Tap-Id 'this-pc.close-pairing'
    Enter-PairingByHand $w
    Run-J 'submit-expect-error' @{ ERROR_TITLE = 'Pairing did not start' }
    $w2 = Open-PairingWindow
    Assert-True ($w2.codeDisplay -ne $w.codeDisplay) 'a new window has a new code'
    $mark = $Pipe.Mark()
    Enter-PairingByHand $w2
    Complete-PairingAllow $mark
  }

  Invoke-Test 'an unreachable relay shows its error and the right relay works' {
    Reset-State
    $w = Open-PairingWindow
    $mark = $Pipe.Mark()
    $dead = "http://127.0.0.1:$(Get-FreePort)"
    Enter-PairingByHand $w -RelayText $dead
    Run-J 'submit-expect-error' @{ ERROR_TITLE = 'Pairing did not start' }
    Wait-BbContains 'The relay could not be reached'
    # The form keeps what was typed: only the relay needs correcting.
    Assert-True (Test-ShowsId $w.pcId) 'the form kept the PC ID'
    Set-PairField 'Relay' $Relay.Origin
    Complete-PairingAllow $mark
  }

  Invoke-Test 'the PC stays paired after the app restarts' {
    Reset-State
    $w = Pair-ByHand
    Stop-E2EApp 'viewer'
    $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
    Wait-BbId 'home.add-pc'
    Assert-True (Test-ShowsId $w.pcId) 'the PC is still in the list after the restart'
  }

  Invoke-Test 'Revoke on the PC takes effect in the app, Forget removes the PC' {
    Reset-State
    $null = Pair-ByHand
    Revoke-OnHost
    Use-App 'viewer'
    # The viewer learns it at the next connection attempt: the host refuses a device it no longer trusts.
    $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
    Assert-True $connect 'the PC row has a Connect button'
    Tap-Id $connect.Ident
    Wait-BbContains 'Not accepted' 45
    # The row behind says "no longer accepts" too, so wait for the panel's own words. The refused connect opens the "Not admitted" panel over the list; its button is the way back.
    Wait-BbContains 'If it was removed on the PC' 15
    Tap-Label 'Back to PCs'
    Forget-OnViewer
  }

  Invoke-Test 'Rename changes the name in the list' {
    Reset-State
    $null = Pair-ByHand
    Use-App 'viewer'
    Tap-LabelLike 'Actions for *'
    Wait-BbId 'home.pc.rename'
    Tap-Id 'home.pc.rename'
    Wait-BbContains 'Rename PC'
    $field = Get-BbNodes | Where-Object { $_.Role -eq 'textfield' } | Select-Object -First 1
    Assert-True ($field.Rest -match 'isFocused') 'the rename field is focused when the dialog opens'
    $null = Invoke-Bb @('type', 'Office PC')
    Tap-Label 'Rename'
    Wait-BbContains 'Actions for Office PC'
  }

  # Ask-first access: the PC asks its owner on each connect. The owner's answer comes through the Devices pipe
  # (accessDeny / accessAllow), the same one the popup's buttons send.
  Invoke-Test 'an ask-first PC makes the viewer wait, a Deny shows as denied, and a later Allow lets it in' {
    Reset-State
    $null = Pair-ByHand
    $dev = @($Pipe.Last('list').devices)[0]
    $mark = $Pipe.Mark()
    $Pipe.Send(@{ type = 'setAccess'; id = $dev.id; access = 'ask' })
    $null = Wait-Until { $Pipe.Pump(300); @($Pipe.Last('list').devices)[0].access -eq 'ask' } 20 'the host lists the device as ask first'
    Use-App 'viewer'
    $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
    Assert-True $connect 'the PC row has a Connect button'
    Tap-Id $connect.Ident
    Wait-BbContains 'Allow this device on the PC to continue' 30
    Assert-True ($Pipe.WaitFor('accessRequest', $mark, 20000)) 'the host asks its owner'
    $Pipe.Send(@{ type = 'accessDeny'; id = $dev.id })
    Wait-BbContains 'Denied at the PC' 30
    Assert-True (-not (Test-BbContains 'Allow this device on the PC to continue')) 'the waiting panel is gone after the Deny'
    # The host answers a repeat attempt with the same outcome for 15 s: wait that out, then ask again.
    Start-Sleep -Seconds 17
    $mark = $Pipe.Mark()
    Tap-Label 'Retry'
    Wait-BbContains 'Allow this device on the PC to continue' 30
    Assert-True ($Pipe.WaitFor('accessRequest', $mark, 20000)) 'the host asks its owner again'
    $Pipe.Send(@{ type = 'accessAllow'; id = $dev.id })
    $null = Wait-Until { -not (Test-BbContains 'Allow this device on the PC to continue') } 30 'the viewer is past the gate after the Allow'
    Assert-True (-not (Test-BbContains 'Denied at the PC')) 'an allowed connect does not show the denied outcome'
  }

  # Last: it stops the host. The app asks the relay every 30 s who is online.
  Invoke-Test 'the PC shows Online while the host runs and no longer shortly after it stops' {
    Reset-State
    $null = Pair-ByHand
    Use-App 'viewer'
    Wait-BbContains 'Online' 60
    Stop-Tracked 'host'
    $null = Wait-Until { -not (Test-BbContains 'Online') } 90 'the PC row no longer says Online'
    # Connecting to the stopped host says the PC is not reachable (the relay took the viewer, nobody answered), not a relay or decoder trouble.
    $connect = Get-BbNodes | Where-Object { $_.Ident -like 'home.pc.connect.*' } | Select-Object -First 1
    Assert-True $connect 'the PC row has a Connect button'
    Tap-Id $connect.Ident
    Wait-BbContains 'The PC did not answer' 40
    Assert-True (-not (Test-BbContains 'decoder')) 'the panel does not blame the decoder'
    Tap-Label 'Back to PCs'
  }
}
