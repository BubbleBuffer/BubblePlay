# Shared by the installer CI scripts (dot-sourced). Watches for the folder the installer unpacks its payload into and,
# once the package files are there, lists every entry of every file and folder below it whose account is not in
# $Allowed. Start the probe before the installer, collect it after: Receive-StageProbe fails on anything unexpected.
function Start-StageProbe([string[]]$Roots, [string[]]$Allowed) {
    $jobRoots = @($Roots); $jobAllowed = @($Allowed)
    Start-Job -ScriptBlock {
        $roots = @($using:jobRoots); $allowed = @($using:jobAllowed)
        $found = $null
        for ($i = 0; $i -lt 2400 -and -not $found; $i++) {
            foreach ($r in $roots) {
                $found = @(Get-Item -Path $r -ErrorAction SilentlyContinue | Where-Object { (Test-Path (Join-Path $_.FullName 'vcruntime140_1.dll')) -and (Test-Path (Join-Path $_.FullName 'bubbleplay_tray.exe')) })[0]
                if ($found) { break }
            }
            if (-not $found) { Start-Sleep -Milliseconds 50 }
        }
        if (-not $found) { return [pscustomobject]@{ Found = $false } }
        # The unpack is finished when the number of files stops changing.
        $last = -1
        for ($i = 0; $i -lt 40; $i++) {
            $count = @(Get-ChildItem -LiteralPath $found.FullName -Recurse -File -Force -ErrorAction SilentlyContinue).Count
            if ($count -eq $last -and $count -gt 0) { break }
            $last = $count; Start-Sleep -Milliseconds 700
        }
        $items = @($found) + @(Get-ChildItem -LiteralPath $found.FullName -Recurse -Force -ErrorAction SilentlyContinue)
        $bad = @(); $n = 0; $files = 0
        foreach ($it in $items) {
            try { $acl = Get-Acl -LiteralPath $it.FullName -ErrorAction Stop } catch { continue }
            $n++; if (-not $it.PSIsContainer) { $files++ }
            foreach ($rule in $acl.GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier])) {
                if ($allowed -notcontains $rule.IdentityReference.Value) { $bad += "$($found.FullName) :: $($it.FullName.Substring($found.FullName.Length)) $($rule.IdentityReference.Value) $($rule.FileSystemRights)" }
            }
        }
        # Every file the package lists must have been read, so a scan that came too early or was refused does not pass.
        $listed = -1
        try { $listed = @((Get-Content -LiteralPath (Join-Path $found.FullName 'release-manifest.json') -Raw -ErrorAction Stop | ConvertFrom-Json).files).Count } catch { $listed = -1 }
        [pscustomobject]@{ Found = $true; Root = $found.FullName; Scanned = $n; Seen = $items.Count; Files = $files; Listed = $listed; Bad = $bad }
    }
}
function Receive-StageProbe($Job, [string]$Label) {
    $r = Receive-Job $Job -Wait -AutoRemoveJob
    Assert ([bool]$r.Found) "${Label}: the unpacked payload folder was never seen."
    Write-Host "${Label}: $($r.Scanned) files and folders under $($r.Root) checked; entries outside user, SYSTEM and Administrators: $(@($r.Bad).Count)"
    foreach ($b in @($r.Bad | Select-Object -First 5)) { Write-Host "  $b" }
    Assert ($r.Listed -gt 0) "${Label}: release-manifest.json in the unpacked payload could not be read or lists no files."
    Assert ($r.Scanned -eq $r.Seen -and $r.Files -gt $r.Listed) "${Label}: only $($r.Scanned) of $($r.Seen) entries could be read, $($r.Files) of them files; the package lists $($r.Listed) files and its manifest."
    Assert (@($r.Bad).Count -eq 0) "${Label}: the unpacked payload carries an entry for another account."
}
