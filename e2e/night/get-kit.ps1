<#
Downloads the builds the E2E workflow made (relay, host, app of one state of the sources) into <Dest>\e2e-relay, e2e-host and
e2e-app, the layout e2e/run.ps1 and e2e/night/start.ps1 take as -Kit. Needs the GitHub CLI (gh), signed in.
  -Run <id>   a green E2E run (default: the latest green E2E run on master that says which builds it used)
Nothing is built.
#>
param(
  [Parameter(Mandatory)][string]$Dest,
  [string]$Run = '',
  [string]$Repo = 'BubbleBuffer/BubblePlay'
)
$ErrorActionPreference = 'Stop'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ('bp-kit-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Force $tmp | Out-Null
try {
  $ids = if ($Run) { @($Run) } else { @(gh run list -R $Repo --workflow e2e.yml --branch master --status success --limit 15 --json databaseId -q '.[].databaseId') }
  $hash = $null; $from = $null
  foreach ($id in $ids) {
    $d = Join-Path $tmp "run-$id"
    gh run download $id -R $Repo -n e2e-out-session -D $d 2>$null
    $f = Join-Path $d 'kit-hash.txt'
    if ($LASTEXITCODE -eq 0 -and (Test-Path $f)) { $hash = (Get-Content $f -Raw).Trim(); $from = $id; break }
  }
  if (-not $hash) { throw 'no green E2E run with a kit hash (kit-hash.txt in its e2e-out-session artifact) was found' }
  Write-Host "run $from used the builds with hash $hash"
  New-Item -ItemType Directory -Force $Dest | Out-Null
  foreach ($n in 'relay', 'host', 'app') {
    $rid = gh api "repos/$Repo/actions/artifacts?name=e2e-$n-$hash&per_page=10" --jq '[.artifacts[] | select(.expired == false)][0].workflow_run.id // empty'
    if (-not $rid) { throw "the artifact e2e-$n-$hash has expired or does not exist; run the E2E workflow again on master" }
    gh run download $rid -R $Repo -n "e2e-$n-$hash" -D (Join-Path $Dest "e2e-$n")
    if ($LASTEXITCODE -ne 0) { throw "download of e2e-$n from run $rid failed" }
  }
  Write-Host "kit ready in $Dest"
} finally { Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue }
