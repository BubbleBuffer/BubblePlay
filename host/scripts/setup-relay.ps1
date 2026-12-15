#Requires -Version 5.1
<#
.SYNOPSIS
    Relay address rules of setup: one function that turns what a person types into the
    worker URL the host stores, plus a small check mode the installer wizard uses.
.DESCRIPTION
    Accepts a bare host (relay.example), https://relay.example, wss://relay.example and the full
    wss://relay.example/host-ws, with an optional port. The stored form is always
    wss://<host>[:port]/host-ws. Cleartext ws:// and http:// are accepted only for a loopback relay,
    the same rule the host applies (host/src/relay_url.rs). Dot-sourced by setup-user.ps1. Run with
    -File <this script> <address> <result file> it only checks the address and writes "OK <url>" or
    "ERR <reason>" to the result file (the installer wizard uses that).
#>

function Test-LoopbackRelayHost([string]$HostName) {
    # The same three names the app accepts for cleartext (app/lib/src/relay_address.dart).
    $bare = $HostName.Trim('[', ']')
    $address = $null
    if ($bare.Contains(':') -and [Net.IPAddress]::TryParse($bare, [ref]$address)) { $bare = $address.ToString() }
    return ($bare -ieq 'localhost') -or $bare -eq '127.0.0.1' -or $bare -eq '::1'
}

function ConvertTo-RelayWorkerUrl([string]$Address) {
    $text = if ($null -eq $Address) { '' } else { $Address.Trim() }
    if (-not $text) { throw 'Enter the relay address, for example relay.example.' }
    if ($text -match '\s') { throw 'The relay address must not contain spaces.' }
    if ($text -notmatch '^[A-Za-z][A-Za-z0-9+.-]*://') { $text = "wss://$text" }
    $uri = $null
    if (-not [Uri]::TryCreate($text, [UriKind]::Absolute, [ref]$uri)) { throw 'The relay address is not a valid address.' }
    $scheme = $uri.Scheme.ToLowerInvariant()
    if ($scheme -notin @('wss', 'https', 'ws', 'http')) { throw "The relay address must start with https:// or wss:// (got ${scheme}://)." }
    if ($uri.UserInfo) { throw 'The relay address must not contain a user name or password.' }
    if ($uri.Query -or $uri.Fragment) { throw 'The relay address must not contain a query or fragment.' }
    if ($uri.AbsolutePath -notin @('/', '/host-ws', '/host-ws/')) { throw 'The relay address must be the relay itself (no path, or /host-ws).' }
    # Same host rule as the app: letters, digits, dots and hyphens (an IPv6 literal is checked by the parser).
    if ($uri.HostNameType -ne [UriHostNameType]::IPv6 -and $uri.DnsSafeHost.ToLowerInvariant() -notmatch '^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$') { throw 'The relay address has no valid host name.' }
    if ([Uri]::CheckHostName($uri.DnsSafeHost) -eq [UriHostNameType]::Unknown) { throw 'The relay address has no valid host name.' }
    $secure = $scheme -in @('wss', 'https')
    if (-not $secure -and -not (Test-LoopbackRelayHost $uri.Host)) {
        throw 'A relay on another computer must use https:// or wss://. Cleartext is accepted only for a relay on this PC.'
    }
    $port = if ($uri.IsDefaultPort) { '' } else { ":$($uri.Port)" }
    $bareHost = $uri.Host.Trim([char[]]@(91, 93))
    $outHost = if ($uri.HostNameType -eq [UriHostNameType]::IPv6) { "[" + [Net.IPAddress]::Parse($bareHost).ToString() + "]" } else { $uri.DnsSafeHost.ToLowerInvariant() }
    return "$(if ($secure) { 'wss' } else { 'ws' })://$outHost$port/host-ws"
}

if ($MyInvocation.InvocationName -ne '.' -and $args.Count -eq 2) {
    try { $outcome = 'OK ' + (ConvertTo-RelayWorkerUrl ([string]$args[0])) }
    catch { $outcome = 'ERR ' + $_.Exception.Message }
    [IO.File]::WriteAllText([string]$args[1], $outcome, [Text.UTF8Encoding]::new($false))
}
