# Small helpers on top of bb for the suites: taps by id or label, waits on what the screen shows, the comparison number.

function Tap-Id([string]$Id) { $null = Invoke-Bb @('tap', "#$Id") }
function Tap-Label([string]$Label) { $null = Invoke-Bb @('tap', $Label) }

# True when some node's label contains $Text (case-sensitive, a part of the label is enough).
function Test-BbContains([string]$Text) {
  [bool](Get-BbNodes | Where-Object { $_.Label -and $_.Label.Contains($Text) } | Select-Object -First 1)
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

# The text fields of the Add a PC form, in screen order. They carry no identifier, so they are told apart by position
# (a bb-ui field note: text fields publish no identifier).
$script:PairFields = @{ Link = 0; PcId = 1; Code = 2; Relay = 3 }
function Set-PairField([string]$Field, [string]$Text) {
  $fields = @(Get-BbNodes | Where-Object { $_.Role -eq 'textfield' })
  if ($fields.Count -lt 4) { throw "the pairing form shows $($fields.Count) text fields, expected 4" }
  $n = $fields[$script:PairFields[$Field]]
  $null = Invoke-Bb @('tap', "$($n.Id)")
  $null = Invoke-Bb @('type', $Text, '--replace')
  # A pasted link is read into the other fields and the form says so; the field's own value may be cut short.
  $shown = if ($Field -eq 'Link') { 'Link read' } else { $Text }
  $null = Wait-Until { Test-BbContains $shown } 10 "the $Field field shows its text"
}
