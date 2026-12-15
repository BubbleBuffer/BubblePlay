# Reconnaissance: what the tree and the host say on a clean start. Temporary, while the real suites are written.
function Invoke-Suite-recon {
  Invoke-Test 'first run creates a key' {
    Save-AppState 'start' $Out
    Invoke-Journey "$here/journeys/first-run.yaml" @{} $Out
    Save-AppState 'home' $Out
    $r = Invoke-Bb @('tree', '--json'); [IO.File]::WriteAllText((Join-Path $Out 'state\home.tree.json'), $r.Text)
  }
  Invoke-Test 'this pc page' {
    $null = Invoke-Bb @('tap', 'This PC')
    $null = Invoke-Bb @('wait', '--idle')
    Save-AppState 'this-pc' $Out
    $r = Invoke-Bb @('tree', '--json'); [IO.File]::WriteAllText((Join-Path $Out 'state\this-pc.tree.json'), $r.Text)
  }
  Invoke-Test 'host starts pairing from the app' {
    $mark = $Pipe.Mark()
    $null = Invoke-Bb @('tap', 'Pair a device')
    $w = $Pipe.WaitFor('pairWaiting', $mark, 15000)
    Assert-True $w 'the host reports a pairing window'
    Write-Info "pairWaiting codeDisplay=$($w.codeDisplay) pcId=$($w.pcId) qrUri=$($w.qrUri)"
    Add-Secret $w.codeDisplay
    Save-AppState 'pairing-open' $Out
  }
}
