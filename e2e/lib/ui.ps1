# Small helpers on top of bb for the suites: taps by id or label, waits on what the screen shows, the comparison number.

function Tap-Id([string]$Id) { $null = Invoke-Bb @('tap', "#$Id") }
function Tap-Label([string]$Label) { $null = Invoke-Bb @('tap', $Label) }

# True when some node's label contains $Text (case-sensitive, a part of the label is enough).
function Test-BbContains([string]$Text) {
  [bool](Get-BbNodes | Where-Object { ($_.Label -and $_.Label.Contains($Text)) -or ($_.Rest -and $_.Rest.Contains($Text)) } | Select-Object -First 1)
}
function Wait-BbContains([string]$Text, [int]$TimeoutSec = 20) {
  $null = Wait-Until { Test-BbContains $Text } $TimeoutSec "the app shows '$Text'"
}
function Test-BbId([string]$Id) { [bool](Find-BbNode -Ident $Id | Select-Object -First 1) }
function Wait-BbId([string]$Id, [int]$TimeoutSec = 20) {
  $null = Wait-Until { Test-BbId $Id } $TimeoutSec "the app shows the control '$Id'"
}
function Wait-BbGone([string]$Label, [int]$TimeoutSec = 20) {
  $null = Wait-Until { -not (Test-BbText $Label) } $TimeoutSec "'$Label' leaves the screen"
}

# The six-digit comparison number the app shows: a node whose label is the number, with or without a caption
# ("123 456", "Number 123 456", "Comparison number 123456").
function Get-ShownNumber {
  foreach ($n in Get-BbNodes) {
    if ($n.Label -and $n.Label -match '^(?:(?:Comparison )?[Nn]umber[:,]?\s*)?(\d{3})\s?(\d{3})$') { return "$($Matches[1])$($Matches[2])" }
  }
  $null
}
function Wait-ShownNumber([int]$TimeoutSec = 30) {
  Wait-Until { Get-ShownNumber } $TimeoutSec 'the app shows a comparison number'
}

# Digits only, for comparing the number the host reports ("123 456") with what the app shows.
function Get-Digits([string]$Text) { $Text -replace '\D', '' }

# Taps the first node whose label matches the pattern (labels with a changing part, such as "Actions for <name>").
function Tap-LabelLike([string]$Pattern) {
  $n = Get-BbNodes | Where-Object { $_.Label -like $Pattern } | Select-Object -First 1
  if (-not $n) { throw "no control labelled like '$Pattern'" }
  $null = Invoke-Bb @('tap', "$($n.Id)")
}

# The text fields of the Add a PC form: by their identifier, else by the label the screen gives them.
$script:PairFields = @{
  Link  = @{ Id = 'pair.link'; Label = 'Paste the pairing link' }
  PcId  = @{ Id = 'pair.pc-id'; Label = 'PC ID' }
  Code  = @{ Id = 'pair.code'; Label = 'One-time code' }
  Relay = @{ Id = 'pair.relay'; Label = 'relay.example' }
}
function Get-PairField([string]$Field) {
  $f = $script:PairFields[$Field]
  $nodes = @(Get-BbNodes | Where-Object { $_.Role -eq 'textfield' })
  $n = $nodes | Where-Object { $_.Ident -eq $f.Id } | Select-Object -First 1
  if (-not $n) { $n = $nodes | Where-Object { $_.Label -eq $f.Label } | Select-Object -First 1 }
  if (-not $n) { throw "the pairing form has no '$($f.Id)' field" }
  $n
}
function Set-PairField([string]$Field, [string]$Text) {
  $null = Invoke-Bb @('tap', "$((Get-PairField $Field).Id)")
  $null = Invoke-Bb @('type', $Text, '--replace')
  $null = Wait-Until { Test-BbContains $Text } 10 "the $Field field shows its text"
}

# The owner's way: the link is on the clipboard (Copy link on the PC), the link field is focused and the user pastes.
# Tries the Paste button, then Ctrl+V in the field, and says which one worked.
function Invoke-PasteLink {
  $null = Invoke-Bb @('tap', "$((Get-PairField 'Link').Id)")
  $btn = Find-BbNode -Ident 'pair.paste' | Select-Object -First 1
  if ($btn -and $btn.Rest -notmatch 'disabled') {
    $null = Invoke-Bb @('tap', '#pair.paste'); $route = 'the Paste button'
  } else {
    Send-CtrlV ($script:Apps[($script:Apps.Keys | Where-Object { $script:Apps[$_].Info -eq $script:BbInfo })].Pid); $route = 'Ctrl+V (the Paste button was disabled)'
  }
  Write-Info "pasted the link with $route"
  $null = Wait-Until { Test-BbContains 'Link read' } 10 'the form reads the pasted link'
  $route
}

# The PC ID as the screens show it (four groups of four) and a check that the tree shows an ID in either spelling.
function Format-PcId([string]$Id) { $d = $Id -replace '-', ''; if ($d.Length -eq 16) { ($d -split '(.{4})' | Where-Object { $_ }) -join '-' } else { $Id } }
function Test-ShowsId([string]$Id) { (Invoke-Bb @('tree')).Text.Replace('-', '').Contains($Id.Replace('-', '')) }
