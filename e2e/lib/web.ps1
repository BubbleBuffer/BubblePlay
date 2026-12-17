# The web viewer in headless Chrome, driven over the DevTools protocol by tools/web-driver.mjs (a small HTTP front for one page).
# Chrome is the one the runner has (windows-latest ships Chrome; Edge is the fallback). It runs with a fresh profile in the run folder.
$script:Web = $null

function Find-Chrome {
  foreach ($p in @("$env:ProgramFiles\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Google\Chrome\Application\chrome.exe", "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe")) {
    if ($p -and (Test-Path $p)) { return $p }
  }
  throw 'no Chrome or Edge on this machine'
}

function Start-WebBrowser([string]$RunDir, [string]$LogDir) {
  $exe = Find-Chrome
  $cdp = Get-FreePort
  $profile = Join-Path $RunDir 'chrome-profile'
  New-Item -ItemType Directory -Force $profile | Out-Null
  # autoplay: the sound must start without a click; mDNS off: WebRTC offers its real local address, so a peer on this machine can reach it.
  $chromeArgs = @('--headless=new', "--remote-debugging-port=$cdp", '--remote-allow-origins=*', "--user-data-dir=$profile", '--no-first-run', '--no-default-browser-check',
    '--autoplay-policy=no-user-gesture-required', '--window-size=1280,720', '--disable-features=WebRtcHideLocalIpsWithMdns', '--disable-gpu', '--disable-accelerated-video-decode', 'about:blank')
  $null = Start-Tracked 'chrome' $exe $chromeArgs @{} $LogDir $RunDir
  $null = Wait-Until { (Invoke-RestMethod "http://127.0.0.1:$cdp/json/version" -TimeoutSec 2) -ne $null } 60 'Chrome answers on its debugging port'
  $listen = Get-FreePort
  $webLog = Join-Path $LogDir 'web-page.jsonl'
  $node = (Get-Command node).Source
  $null = Start-Tracked 'web-driver' $node @((Join-Path $PSScriptRoot '..\tools\web-driver.mjs'), '--chrome', "$cdp", '--listen', "$listen", '--log', $webLog) @{} $LogDir $RunDir
  $null = Wait-Until { (Invoke-RestMethod "http://127.0.0.1:$listen/ready" -TimeoutSec 2) -eq 'ok' } 30 'the web driver is attached to the page'
  $script:Web = [pscustomobject]@{ Cdp = $cdp; Driver = $listen; Log = $webLog; Exe = $exe }
  Write-Info "browser up: $exe (debugging port $cdp, driver $listen)"
}

function Invoke-WebDriver([string]$Path, $Body) {
  $json = $Body | ConvertTo-Json -Depth 8 -Compress
  try { Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:$($script:Web.Driver)/$Path" -Body ([Text.Encoding]::UTF8.GetBytes($json)) -ContentType 'application/json; charset=utf-8' -TimeoutSec 60 }
  catch { throw "web driver /$Path failed: $($_.ErrorDetails.Message) $_" }
}
function Invoke-Cdp([string]$Method, $Params = @{}) { (Invoke-WebDriver 'cdp' @{ method = $Method; params = $Params }).result }
# Runs JavaScript in the page and returns its value (a promise is awaited).
function Web-Eval([string]$Expression) { (Invoke-WebDriver 'eval' @{ expression = $Expression }).value }
function Web-Wait([string]$Expression, [int]$Seconds = 30, [string]$What = $Expression) {
  $null = Wait-Until { try { [bool](Web-Eval $Expression) } catch { $false } } $Seconds $What
}
function Web-Navigate([string]$Url) {
  $null = Invoke-Cdp 'Page.navigate' @{ url = $Url }
  Web-Wait 'document.readyState === "complete"' 60 "the page $Url finished loading"
}
function Web-Click([string]$Selector) {
  $found = Web-Eval "(() => { const e = document.querySelector($(ConvertTo-Json $Selector -Compress)); if (!e) return false; e.click(); return true; })()"
  Assert-True $found "the page has $Selector to click"
}
function Web-Text([string]$Selector) { Web-Eval "document.querySelector($(ConvertTo-Json $Selector -Compress))?.innerText ?? ''" }
# A call to a page-level logger's text for the lines that match (the driver wrote every console line of the page to its log).
function Get-WebLogLines([string]$Pattern) {
  if (-not (Test-Path $script:Web.Log)) { return @() }
  @(Get-Content $script:Web.Log | Where-Object { $_ -match $Pattern })
}
