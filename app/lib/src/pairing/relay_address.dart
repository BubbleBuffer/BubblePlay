/// A relay address as the person typed or pasted it, turned into the one form the cores use: an
/// origin, `https://host[:port]` (`http://` only for a loopback host). The cores keep refusing what
/// they refused before; this only tidies the accepted spellings and says why a refused one is.
class RelayAddress {
  const RelayAddress._(this.origin, this.error);

  /// The normalised origin, or null when [error] says why the address cannot be used.
  final String? origin;
  final String? error;
}

/// The path the host's own relay URL carries (`wss://relay.example/host-ws`); it names no other
/// place, so it is dropped.
const _hostWsPath = '/host-ws';

const _empty = 'Enter the relay address shown on the PC.';
const _invalid = 'That relay address is not valid. Use an address like relay.example.';
const _plainHttp = 'Plain http is only accepted for localhost. Use an https address.';

/// Accepts `relay.example`, `https://relay.example`, `wss://relay.example/host-ws` and the same
/// with a port, in any letter case. Plain `http` and `ws` are accepted only for `127.0.0.1`,
/// `::1` and `localhost` (what the core accepts at connect time).
RelayAddress normaliseRelay(String input) {
  var text = input.trim();
  if (text.isEmpty) return const RelayAddress._(null, _empty);
  if (!text.contains('://')) text = 'https://$text';
  final Uri uri;
  try {
    uri = Uri.parse(text);
  } on FormatException {
    return const RelayAddress._(null, _invalid);
  }
  final secure = switch (uri.scheme) {
    'https' || 'wss' => true,
    'http' || 'ws' => false,
    _ => null,
  };
  final pathOk = const ['', '/', _hostWsPath, '$_hostWsPath/'].contains(uri.path);
  if (secure == null ||
      !_hostName.hasMatch(uri.host) && !uri.host.contains(':') ||
      uri.userInfo.isNotEmpty ||
      uri.hasQuery ||
      uri.hasFragment ||
      !pathOk) {
    return const RelayAddress._(null, _invalid);
  }
  if (!secure && !_loopback(uri.host)) {
    return const RelayAddress._(null, _plainHttp);
  }
  final host = uri.host.contains(':') ? '[${uri.host}]' : uri.host;
  final defaultPort = secure ? 443 : 80;
  final port = uri.hasPort && uri.port != defaultPort ? ':${uri.port}' : '';
  return RelayAddress._('${secure ? 'https' : 'http'}://$host$port', null);
}

final _hostName = RegExp(r'^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$');

bool _loopback(String host) =>
    host == 'localhost' || host == '127.0.0.1' || host == '::1';

/// How a normalised origin reads in a field or a row: without the `https://` that every relay
/// has, so `https://relay.example` shows as `relay.example`.
String relayDisplay(String origin) =>
    origin.startsWith('https://') ? origin.substring('https://'.length) : origin;
