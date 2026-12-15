<#
.SYNOPSIS
  Creates an ed25519 key pair for signing BubblePlay update manifests.
.DESCRIPTION
  For a key rotation (the first key already exists, see docs/installer-and-updates.md). Run this on the
  owner's own PC, not on a shared machine. It writes the private key (base64 of the 32-byte seed) to -KeyFile,
  which must not exist yet and must be outside the repository, and prints the public key. Nothing is uploaded:
  you put the private key into the GitHub environment secret BP_UPDATE_SIGNING_KEY of the "release"
  environment yourself, then delete the key file or keep it in a password manager. The public key and its key id
  go into host/src/tray/update_keys.rs and into the environment variables BP_UPDATE_PUBLIC_KEY and
  BP_UPDATE_KEY_ID (see "Rotating the key" in docs/installer-and-updates.md).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$KeyFile
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$full = [IO.Path]::GetFullPath($KeyFile)
if ($full.StartsWith($repo, [StringComparison]::OrdinalIgnoreCase)) { throw 'Put the key file outside the repository.' }
if (Test-Path -LiteralPath $full) { throw "$full already exists; refusing to overwrite a key." }
$manifest = Join-Path $repo 'crates\bp-update\Cargo.toml'
& cargo run --quiet --release --manifest-path $manifest --features tool --bin bp-update-tool -- keygen --out $full
if ($LASTEXITCODE -ne 0) { throw 'Key generation failed.' }
Write-Host "Private key written to $full. Keep it secret; it is the only copy."
