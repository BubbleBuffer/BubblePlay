#Requires -Version 7.0
<#
.SYNOPSIS
    Signs the update manifest for an installer and checks the result. release.yml runs it with the release key;
    package.yml runs it with a key made in the job, so the same steps are tested without a tag.
.DESCRIPTION
    The signing key is read from the environment variable BP_UPDATE_SIGNING_KEY (base64 of the 32-byte seed) by
    bp-update-tool, never from a parameter. After signing, the variable is removed from this process and the
    manifest is verified against the public key and the installer file, so a manifest that does not verify is
    never written out as a result.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Tool,
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$KeyId,
    [Parameter(Mandatory)][string]$PublicKey,
    [Parameter(Mandatory)][string]$Out,
    [string]$Published = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $Tool)) { throw "$Tool is missing" }
if (-not (Test-Path -LiteralPath $Installer)) { throw "$Installer is missing" }
if (-not $env:BP_UPDATE_SIGNING_KEY) { throw 'BP_UPDATE_SIGNING_KEY is not set: refusing to sign.' }
& $Tool sign --installer $Installer --key-id $KeyId --version $Version --published $Published --out $Out
if ($LASTEXITCODE -ne 0) { throw 'signing failed' }
Remove-Item Env:\BP_UPDATE_SIGNING_KEY
& $Tool verify --manifest $Out --key-id $KeyId --public-key $PublicKey --installer $Installer
if ($LASTEXITCODE -ne 0) { Remove-Item -LiteralPath $Out -Force -ErrorAction SilentlyContinue; throw 'verification failed' }
