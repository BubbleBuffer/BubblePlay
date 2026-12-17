# Compatibility with support announced: a pair in which one side is the alpha.4 build (no sealing code at all) and the other is this
# build, which announces media-aead-v1 and file-aead-v1. run.ps1 -Variant picks the pair:
#   oldhost  this app, the alpha.4 host        (the host does not list the capability, so the new app must fall back)
#   oldapp   the alpha.4 app, this host        (the app does not announce it, so the new host must send plain)
# Each pair must still give a picture, sound and a file each way, and the relay carries everything unsealed (the app's log says
# so: the same value feeds the stats panel's Encryption row of the native client; the Flutter app has no such row).
# The alpha.4 host build gets the same test tone as the new one (tools/add-test-tone.mjs), because the runner has no sound device.
. "$PSScriptRoot/e2ee.ps1"   # the tap helpers and the file helpers; session.ps1 and pairing.ps1 come with it

function Invoke-Suite-compat {
  $variant = $script:Variant
  Assert-True ($variant -in 'oldhost', 'oldapp') "a variant (oldhost or oldapp), got '$variant'"
  $script:Desktop = Set-DesktopSize 1920 1080
  $null = Start-E2EApp $Kit $RunDir $LogDir 'host-ui'
  $null = Start-E2EApp $Kit $RunDir $LogDir 'viewer' -NoHost
  foreach ($a in 'host-ui', 'viewer') { Use-App $a; Run-J 'first-run' }
  $null = Pair-ByHand

  Invoke-Test "$variant : picture and sound arrive, and the relay carried them unsealed" {
    Connect-Session
    Assert-True (Test-RelayPresence $Relay $HostInfo.PcId) 'the relay still reports the PC online'
    $null = Wait-Until { $s = Get-TapStatus; @($s.conns | Where-Object { $_.path -eq '/host-media-ws' -and $_.c2sBinary -ge 400 }).Count -ge 1 } 90 'the PC sent 400 media messages (picture and sound)'
    Invoke-RecordingCheck 10 "plain-$variant" @('--expect-plain', '--audio-min', '50')
  }

  if ($variant -eq 'oldhost') {
    Invoke-Test 'oldhost : the new app says the media is not sealed (the value behind the Encryption row: Relay can read)' {
      $null = Wait-Until { @(Get-ViewerLogLines 'media not sealed for this session').Count -ge 1 } 30 "the viewer logs 'media not sealed for this session'"
      Assert-Equal @(Get-ViewerLogLines 'media sealed end to end').Count 0 "viewer log lines saying the media is sealed"
      Assert-Equal @(Get-ViewerLogLines 'media refused').Count 0 'refusals of media'
    }
  }

  Invoke-Test "$variant : a file each way, intact under its name" {
    Restart-Viewer
    Connect-Session
    Open-FilesPanel
    $up = New-TestFile 'cup'
    Invoke-Upload $up
    Wait-BbContains 'Saved in Downloads' 90
    $got = @(Get-PcReceivedFiles | Where-Object { $_.Name -eq $up.Name })
    Assert-Equal $got.Count 1 'copies of the uploaded file under its name on the PC'
    Assert-Equal (Get-FileHash $got[0].FullName -Algorithm SHA256).Hash $up.Hash 'SHA-256 of the file on the PC'
    $down = New-TestFile 'cdown'
    Invoke-Download $down
    $dest = Join-Path (Get-ViewerDownloadsDir) $down.Name
    $null = Wait-Until { Test-Path $dest } 90 'the downloaded file appears under its name'
    Assert-Equal (Get-FileHash $dest -Algorithm SHA256).Hash $down.Hash 'SHA-256 of the downloaded file'
  }
}
