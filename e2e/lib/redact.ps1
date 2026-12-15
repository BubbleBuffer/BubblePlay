# Replaces the secrets of a run (tokens, device keys) in every text file under -Dir with ***.
# The secrets are in the run's own secrets list file, which is deleted here and never uploaded.
param([Parameter(Mandatory)][string]$Dir)
$list = Join-Path $Dir 'secrets.txt'
if (-not (Test-Path $list)) { Write-Host 'No secrets list; nothing to redact.'; return }
$secrets = Get-Content $list | Where-Object { $_ }
Remove-Item $list -Force
$n = 0
Get-ChildItem $Dir -Recurse -File | Where-Object { $_.Extension -in '.log', '.json', '.jsonl', '.txt', '.yaml', '.md', '.out', '.err' } | ForEach-Object {
  $text = [IO.File]::ReadAllText($_.FullName)
  $new = $text
  foreach ($s in $secrets) { $new = $new.Replace($s, '***') }
  if ($new -ne $text) { [IO.File]::WriteAllText($_.FullName, $new); $n++ }
}
Write-Host "Redacted $n file(s)."
