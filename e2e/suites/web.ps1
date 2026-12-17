# The web viewer in headless Chrome against the real host and relay, through the recording tap. run.ps1 -Variant picks the pair:
#   sealed     this checkout's web viewer (served by the relay from the kit, as in production) and this host: the media and files are sealed
#   oldhost    this web viewer and the alpha.4 host (no sealing code): the viewer must fall back, the relay carries everything in the clear
#   oldviewer  the alpha.4 web viewer (the relay serves its worker/public) and this host: the host must send plain
# Each pair shows the picture, the sound and a file each way. The browser's Encryption row (the diagnostics report: "encryption  ...") says
# "End to end" or "Relay can read"; the recording check says what the relay itself could read. The alpha.4 viewer has no such row.
# The browser is a normal Chrome driven over DevTools (lib/web.ps1); its device key is made in the job (tools/make-key.mjs) and paired through
# the host's Devices pipe like any device (the code and the comparison number are checked, then Allow), nothing real is used.
. "$PSScriptRoot/e2ee.ps1"   # the tap helpers and the test files; session.ps1 and pairing.ps1 come with it
. "$PSScriptRoot/../lib/web.ps1"

$script:WebRowRecorder = @'
(() => {
  window.__rows = window.__rows || {};
  if (window.__rowTimer) return true;
  window.__rowTimer = setInterval(() => {
    for (const li of document.querySelectorAll('li.file-row')) {
      const name = li.querySelector('.file-row-name')?.textContent?.trim() || '';
      const row = (window.__rows[name] = window.__rows[name] || { states: [], status: '' });
      const state = li.dataset.state;
      if (state && !row.states.includes(state)) row.states.push(state);
      row.status = li.querySelector('.file-row-status')?.textContent?.trim() || '';
    }
  }, 100);
  delete window.showSaveFilePicker; delete window.showDirectoryPicker;   // headless Chrome would wait on a picker: use the blob download
  return true;
})()
'@

# What the page says about itself (the diagnostics snapshot, its report and the body classes), kept next to the logs when a case fails.
function Save-WebState([string]$Name) {
  try {
    # The decoder support is asked in the page itself: what this Chrome says it can decode, hardware or software.
    $state = Web-Eval @'
(async () => {
  const d = window.__bubbleplayDiagnostics;
  const ask = async config => { try { return (await VideoDecoder.isConfigSupported(config)).supported; } catch (e) { return String(e); } };
  const support = {};
  for (const hw of ['prefer-hardware', 'prefer-software', 'no-preference']) support['avc1.64002A ' + hw] = await ask({ codec: 'avc1.64002A', hardwareAcceleration: hw, optimizeForLatency: true });
  support['avc1.42E01F no-preference'] = await ask({ codec: 'avc1.42E01F' });
  // The viewer's own log (the bp-logs database): the decoder lines, e.g. decoder-software-fallback.
  const logLines = [];
  try {
    const db = await new Promise(resolve => { const q = indexedDB.open('bp-logs'); q.onsuccess = () => resolve(q.result); q.onerror = () => resolve(null); });
    if (db) for (const name of db.objectStoreNames) {
      const rows = await new Promise(resolve => { const q = db.transaction(name).objectStore(name).getAll(); q.onsuccess = () => resolve(q.result); q.onerror = () => resolve([]); });
      logLines.push(...rows.map(row => JSON.stringify(row)));
    }
  } catch (e) { logLines.push(String(e)); }
  const decoderLog = logLines.filter(line => /decod|keyframe|software/i.test(line)).slice(-80);
  return JSON.stringify({ body: document.body.className, status: document.getElementById('connection-status')?.innerText, snapshot: d ? d.snapshot() : null, ua: navigator.userAgent, support, decoderLog });
})()
'@
    [IO.File]::WriteAllText((Join-Path $LogDir "web-state-$Name.json"), [string]$state)
    $rows = Web-Eval 'JSON.stringify({ rows: window.__rows ?? null, transfer: document.getElementById("file-transfer")?.outerHTML?.slice(0, 3000) ?? null })'
    [IO.File]::WriteAllText((Join-Path $LogDir "web-rows-$Name.json"), [string]$rows)
    $null = Web-Eval '(() => { const o = document.getElementById("diagnostics-output"); if (o && o.hidden) document.getElementById("open-diagnostics").click(); return true; })()'
    [IO.File]::WriteAllText((Join-Path $LogDir "web-report-$Name.txt"), [string](Web-Eval 'document.getElementById("diagnostics-output")?.innerText ?? ""'))
  } catch { Write-Host "(no web state: $_)" }
}
function Open-WebViewer([string]$Query = 'transport=wss&diag=1') {
  Web-Navigate "$($Relay.Origin)/?pc=$($script:WebPc)&$Query"
  Web-Wait 'document.getElementById("strip-files") !== null && !document.getElementById("strip-files").hidden' 60 'the viewer shows its strip (it is connecting to the PC)'
  $null = Web-Eval $script:WebRowRecorder
}
function Get-WebSnapshot { Web-Eval 'JSON.stringify(window.__bubbleplayDiagnostics.snapshot())' | ConvertFrom-Json }
# The Encryption row of the browser: the diagnostics report line "encryption  <value>". The alpha.4 viewer has none.
function Get-WebEncryption {
  $null = Web-Eval '(() => { const out = document.getElementById("diagnostics-output"); if (out && out.hidden) document.getElementById("open-diagnostics").click(); return true; })()'
  $text = Web-Eval 'document.getElementById("diagnostics-output")?.innerText ?? ""'
  if ($text -match '(?m)^\s*encryption\s+(.+?)\s*$') { return $Matches[1] }
  return $null
}
function Pair-WebViewer {
  # The device key of this browser: made here, kept in the page's own database as the viewer itself would store it.
  $keyJson = & node (Join-Path $PSScriptRoot '..\tools\make-key.mjs') 'e2e web viewer'
  Assert-True ($LASTEXITCODE -eq 0 -and $keyJson) 'a test device key was made'
  Add-Secret ($keyJson | ConvertFrom-Json).private
  $cookie = Invoke-Cdp 'Network.setCookie' @{ name = '__Host-gate'; value = $Relay.GateCookie; url = $Relay.Origin; path = '/'; secure = $true; httpOnly = $true; sameSite = 'Lax' }
  Assert-True $cookie.success 'Chrome accepted the relay gate cookie'
  Web-Navigate "$($Relay.Origin)/"
  Web-Wait 'indexedDB.databases().then(list => list.some(db => db.name === "bubbleplay-device"))' 30 'the page created its database'
  Start-Sleep -Milliseconds 800
  $seed = @"
(async () => {
  const db = await new Promise((resolve, reject) => { const r = indexedDB.open('bubbleplay-device', 2); r.onsuccess = () => resolve(r.result); r.onerror = () => reject(r.error); });
  await new Promise((resolve, reject) => { const tx = db.transaction(['keys'], 'readwrite'); tx.objectStore('keys').put($(ConvertTo-Json $keyJson -Compress), 'device'); tx.oncomplete = resolve; tx.onerror = () => reject(tx.error); });
  db.close(); return true;
})()
"@
  $null = Web-Eval $seed
  Web-Navigate "$($Relay.Origin)/"
  Web-Wait '!!document.querySelector("input[name=pc-id]")' 30 'the page offers to pair a PC'
  $mark = $Pipe.Mark()
  $Pipe.Send(@{ type = 'startPairing' })
  $w = $Pipe.WaitFor('pairWaiting', $mark, 20000)
  Assert-True $w 'the host opens a pairing window'
  Add-Secret $w.codeDisplay
  $fill = @"
(() => {
  const set = (name, value) => { const e = document.querySelector('input[name=' + name + ']'); e.value = value; e.dispatchEvent(new Event('input', { bubbles: true })); };
  set('pc-id', $(ConvertTo-Json (Format-PcId $w.pcId) -Compress)); set('pair-code', $(ConvertTo-Json $w.codeDisplay -Compress));
  document.querySelector('input[name=pc-id]').form.requestSubmit(); return true;
})()
"@
  $null = Web-Eval $fill
  $req = $Pipe.WaitFor('pairRequest', $mark, 40000)
  Assert-True $req 'the host receives the pairing request of the browser'
  Web-Wait '!!document.querySelector(".dk-gate-number")' 30 'the browser shows the comparison number'
  Assert-Equal (Get-Digits (Web-Text '.dk-gate-number')) (Get-Digits $req.sasDisplay) 'the number in the browser'
  $Pipe.Send(@{ type = 'allow'; id = $req.id })
  Assert-True ($Pipe.WaitFor('pairDone', $mark, 30000)) 'the host reports the pairing done'
  Web-Wait '!!document.querySelector("input[name=pc-name]")' 30 'the browser offers to save the PC'
  $null = Web-Eval 'document.querySelector("input[name=pc-name]").form.requestSubmit(); true'
  $script:WebPc = $w.pcId
}

function Invoke-Suite-web {
  $variant = $script:Variant
  # oldboth (diagnostic): the alpha.4 viewer against the alpha.4 host, one upload attempt, to show that the viewer's trouble comes from the runner
  $both = $variant -eq 'oldboth'
  if ($both) { $variant = 'oldviewer' }
  Assert-True ($variant -in 'sealed', 'oldhost', 'oldviewer') "a variant (sealed, oldhost or oldviewer), got '$variant'"
  $sealed = $variant -eq 'sealed'
  $hasRow = $variant -ne 'oldviewer'   # the alpha.4 viewer has no Encryption row
  Start-WebBrowser $RunDir $LogDir
  $null = Invoke-Cdp 'Page.setDownloadBehavior' @{ behavior = 'allow'; downloadPath = (New-Item -ItemType Directory -Force (Join-Path $RunDir 'web-downloads')).FullName }

  Invoke-Test "$variant : the browser pairs with the host (key made here, number compared, Allow) and connects" {
    Pair-WebViewer
    Open-WebViewer
    if ($variant -eq 'oldviewer') {
      # The alpha.4 viewer asks for a hardware H.264 decoder and has no software fallback (that came later), so on a runner without a GPU it cannot
      # show a picture: Chrome answers "Unsupported configuration". What can be shown is that the video reached the browser through the relay.
      $null = Wait-Until { (Get-WebSnapshot).wssMedia.receivedPackets -ge 10 } 90 'the browser received 10 video packets from the relay'
      Save-WebState 'oldviewer-no-fallback'
      Write-Info 'alpha.4 viewer: video packets arrived; the picture is not decoded on this runner (no hardware decoder, no software fallback in that viewer)'
    }
    else {
      try { Web-Wait 'document.body.classList.contains("has-presented-frame")' 90 'the browser presented a picture' }
      catch { Save-WebState 'no-picture'; throw }
    }
    Assert-Equal (Get-WebSnapshot).route 'wss' 'the route of the browser (over the relay)'
    Assert-True (Test-RelayPresence $Relay $HostInfo.PcId) 'the relay still reports the PC online'
  }

  Invoke-Test "$variant : sound reaches the browser's player, and the relay carried the media $(if ($sealed) { 'sealed' } else { 'in the clear' })" {
    $null = Wait-Until { $a = (Get-WebSnapshot).audio.wss; $a.packets -ge 100 -and $a.framesDecoded -ge 50 } 60 'the browser took 100 audio packets and decoded 50 frames'
    $a = (Get-WebSnapshot).audio
    Write-Info "browser audio: $($a | ConvertTo-Json -Compress -Depth 4)"
    Assert-Equal $a.wss.rejected 0 'audio packets the browser rejected'
    Assert-Equal $a.wss.failures 0 'audio decoder failures in the browser'
    $null = Wait-Until { $s = Get-TapStatus; @($s.conns | Where-Object { $_.path -eq '/host-media-ws' -and $_.c2sBinary -ge 400 }).Count -ge 1 } 90 'the PC sent 400 media messages'
    if ($sealed) { Invoke-RecordingCheck 10 'web-sealed' @('--audio-min', '100', '--audio-constant') }
    else { Invoke-RecordingCheck 10 "web-plain-$variant" @('--expect-plain', '--audio-min', '50') }
  }

  Invoke-Test "$variant : the Encryption row of the browser says $(if ($sealed) { 'End to end' } elseif ($hasRow) { 'Relay can read' } else { '(the alpha.4 viewer has no row)' })" {
    $row = Get-WebEncryption
    Write-Info "encryption row: '$row'"
    if ($sealed) { Assert-Equal $row 'End to end' 'the Encryption row' }
    elseif ($hasRow) { Assert-Equal $row 'Relay can read' 'the Encryption row' }
    else { Assert-True ($null -eq $row) "the alpha.4 viewer shows no Encryption row (it showed '$row')" }
    Assert-Equal @(Get-WebLogLines 'refus').Count 0 'console lines of the browser that mention a refusal'
  }

  Invoke-Test "$variant : a file each way, intact" {
    $up = New-TestFile 'wup'
    $null = Web-Eval '(() => { const p = document.getElementById("pop-files"); if (p && p.hidden) document.getElementById("strip-files").click(); return true; })()'
    $nameJs = ConvertTo-Json $up.Name -Compress
    # The alpha.4 viewer cannot decode video on the runner (no software fallback), so it keeps recycling its signaling connection every few seconds
    # and says "The PC is not ready for files" while it is down. For that variant a failed row is offered again (the same file) until one attempt goes
    # through; the others get one attempt.
    $attempts = if ($variant -eq 'oldviewer' -and -not $both) { 8 } else { 1 }
    for ($try = 1; $try -le $attempts; $try++) {
      $null = Invoke-WebDriver 'files' @{ selector = '#file-picker'; paths = @($up.Path) }
      try { $null = Wait-Until { [bool](Web-Eval "(window.__rows[$nameJs]?.states ?? []).some(x => x === 'done' || x === 'failed')") } 90 'the upload row of the browser says done or failed' } catch { Save-WebState 'file-up'; throw }
      if ([bool](Web-Eval "window.__rows[$nameJs].states.includes('done')")) { break }
      Write-Info "upload attempt $try failed: $(Web-Eval "window.__rows[$nameJs].status")"
      # dismiss the failed row (the page keeps it otherwise) and forget what the recorder saw of it
      $null = Web-Eval "(() => { for (const li of document.querySelectorAll('li.file-row[data-state=failed]')) li.querySelector('button')?.click(); window.__rows[$nameJs] = { states: [], status: '' }; return true; })()"
      $null = Wait-Until { -not [bool](Web-Eval "document.querySelector('li.file-row[data-state=failed]')") } 10 'the failed upload row is dismissed'
      $null = Web-Eval "window.__rows[$nameJs] = { states: [], status: '' }; true"
    }
    if (-not [bool](Web-Eval "(window.__rows[$nameJs]?.states ?? []).includes('done')")) { Save-WebState 'file-up'; throw "the upload never went through in $attempts attempts" }
    Assert-Equal (Web-Eval "window.__rows[$nameJs].status") 'Saved in Downloads\BubblePlay' 'the status of the upload'
    $got = @(Get-PcReceivedFiles | Where-Object { $_.Name -eq $up.Name })
    Assert-Equal $got.Count 1 'copies of the uploaded file under its name on the PC'
    Assert-Equal (Get-FileHash $got[0].FullName -Algorithm SHA256).Hash $up.Hash 'SHA-256 of the file on the PC'

    $down = New-TestFile 'wdown'
    Offer-FromPc $down.Path
    $chip = '1 file from PC {0} {1} KB' -f [char]0x00B7, [int][Math]::Round($down.Size / 1024, 0, [MidpointRounding]::AwayFromZero)
    $null = Wait-Until { (Web-Text '[data-file-offer-label]') -eq $chip } 60 "the offer chip of the file ('$chip')"
    Web-Click '[data-file-offer-download]'
    $dest = Join-Path $RunDir "web-downloads\$($down.Name)"
    $null = Wait-Until { Test-Path $dest } 90 'the downloaded file appears under its name'
    Start-Sleep -Milliseconds 500
    Assert-Equal (Get-FileHash $dest -Algorithm SHA256).Hash $down.Hash 'SHA-256 of the downloaded file'
  }

  if ($sealed) {
    Invoke-Test 'sealed : the relay saw nothing readable in the whole recording' {
      Invoke-RecordingCheck 10 'web-sealed-all' @('--audio-min', '100', '--min-data', '1')
    }
    Invoke-Test 'sealed : over WebRTC the Encryption row says End to end' {
      Open-WebViewer 'transport=webrtc&diag=1'
      # The browser's own report of the route and of the video it received (the status text still says Connecting while frames flow).
      try { $null = Wait-Until { $s = Get-WebSnapshot; $s.route -ne 'wss' -and $s.rtc.inbound.framesDecoded -ge 30 } 90 'the browser decoded 30 video frames over WebRTC' } catch { Save-WebState 'no-webrtc'; throw }
      Write-Info "WebRTC: $((Get-WebSnapshot).rtc | ConvertTo-Json -Compress -Depth 5)"
      $row = Get-WebEncryption
      Write-Info "encryption row over WebRTC: '$row'"
      Assert-Equal $row 'End to end' 'the Encryption row over WebRTC'
    }
  }
}
