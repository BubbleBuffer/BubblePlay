# A tiny test harness: each test is a named script block; a failure is recorded and the next test still runs.
$script:Failures = [System.Collections.Generic.List[string]]::new()
$script:Results = [System.Collections.Generic.List[object]]::new()

function Invoke-Test([string]$Name, [scriptblock]$Body) {
  Write-Step "TEST $Name"
  $sw = [Diagnostics.Stopwatch]::StartNew()
  try {
    & $Body
    $script:Results.Add([pscustomobject]@{ name = $Name; passed = $true; seconds = [int]$sw.Elapsed.TotalSeconds; error = $null })
    Write-Host "PASS $Name ($([int]$sw.Elapsed.TotalSeconds) s)"
  } catch {
    if ("$_" -like '*E2E-ABORT:*') {
      # The run stops here (a person is back, or the time is up): the test is recorded as not run and the abort goes up to run.ps1.
      $script:Results.Add([pscustomobject]@{ name = $Name; passed = $false; aborted = $true; seconds = [int]$sw.Elapsed.TotalSeconds; error = ("$_" -replace '^.*E2E-ABORT:\s*', '') })
      Write-Host "ABORTED $Name : $_"
      throw
    }
    if ("$_" -like '*E2E-SKIP:*') {
      # A test that cannot run here says so and why. It never counts as passed.
      $reason = ("$_" -replace '^.*E2E-SKIP:\s*', '')
      $script:Results.Add([pscustomobject]@{ name = $Name; passed = $false; skipped = $true; seconds = [int]$sw.Elapsed.TotalSeconds; error = $reason })
      Write-Host "SKIPPED (not passed) $Name : $reason"
      Write-Host "::warning title=E2E test skipped::$Name : $reason"
      return
    }
    $script:Results.Add([pscustomobject]@{ name = $Name; passed = $false; seconds = [int]$sw.Elapsed.TotalSeconds; error = "$_" })
    $script:Failures.Add("$Name : $_")
    Write-Host "FAIL $Name : $_"
    try { Save-AppState ("fail-" + ($Name -replace '[^A-Za-z0-9]+', '-')) $Out } catch { Write-Host "(no app state: $_)" }
  }
}

function Assert-True($Condition, [string]$Message) { if (-not $Condition) { throw "Assertion failed: $Message" } }
function Assert-Equal($Actual, $Expected, [string]$What) { if ("$Actual" -ne "$Expected") { throw "Assertion failed: $What was '$Actual', expected '$Expected'" } }

function Write-Results([string]$OutDir) {
  $json = [ordered]@{ results = @($script:Results); failures = @($script:Failures) } | ConvertTo-Json -Depth 5
  [IO.File]::WriteAllText((Join-Path $OutDir 'results.json'), $json)
  Write-Host "`nResults:"
  foreach ($r in $script:Results) { Write-Host ("  {0,-5} {1} ({2} s)" -f $(if ($r.passed) { 'PASS' } elseif ($r.PSObject.Properties['skipped']) { 'SKIP' } elseif ($r.PSObject.Properties['aborted']) { 'ABRT' } else { 'FAIL' }), $r.name, $r.seconds) }
}
