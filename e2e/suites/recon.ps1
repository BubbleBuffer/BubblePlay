# Reconnaissance: what the tree and the host say on a clean start. Temporary, while the real suites are written.
function Save-Tree([string]$Label) {
  $null = Invoke-Bb @('wait', '--idle') -AllowFail
  Save-AppState $Label $Out
  $r = Invoke-Bb @('tree', '--json') -AllowFail
  [IO.File]::WriteAllText((Join-Path $Out "state\$Label.tree.json"), $r.Text)
}
function Invoke-Suite-recon {
  Invoke-Test 'first run creates a key' {
    Save-Tree 'start'
    $null = Invoke-Bb @('tap', 'Create key'); $null = Invoke-Bb @('wait', '--label', 'Key created', '--timeout', '15000')
    Save-Tree 'key-created'
    $null = Invoke-Bb @('tap', 'Continue'); $null = Invoke-Bb @('wait', '--label', 'Your PCs', '--timeout', '15000')
    Save-Tree 'home'
  }
  Invoke-Test 'this pc page' {
    $null = Invoke-Bb @('tap', '#SelectThisPcIntent')
    $null = Invoke-Bb @('wait', '--label', 'Pair a device', '--timeout', '15000')
    Save-Tree 'this-pc'
  }
  Invoke-Test 'host starts pairing from the app' {
    $mark = $Pipe.Mark()
    $null = Invoke-Bb @('tap', '#StartDevicePairingIntent')
    $w = $Pipe.WaitFor('pairWaiting', $mark, 15000)
    Assert-True $w 'the host reports a pairing window'
    Write-Info "pairWaiting pcId=$($w.pcId) qrUri=$($w.qrUri) expiresAtMs=$($w.expiresAtMs)"
    Add-Secret $w.codeDisplay
    Save-Tree 'pairing-open'
    $script:Waiting = $w
  }
  Invoke-Test 'pair form' {
    $null = Invoke-Bb @('tap', 'Pair a new PC')
    $null = Invoke-Bb @('wait', '--label', 'Pair', '--timeout', '15000')
    Save-Tree 'pair-form'
  }
}
