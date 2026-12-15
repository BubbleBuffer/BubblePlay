import 'package:bb_ui/bb_ui.dart';

import 'relay_address.dart';

/// The parts of a pairing link, in the forms the fields show.
class PairingLink {
  const PairingLink({required this.pcId, required this.code, this.relay});

  /// `XXXX-XXXX-XXXX-XXXX`.
  final String pcId;

  /// `XXXXX-XXXXX`.
  final String code;

  /// The normalised relay origin, when the link names one.
  final String? relay;
}

/// A parsed link, or why it could not be read.
class LinkResult {
  const LinkResult._(this.link, this.error);

  final PairingLink? link;
  final String? error;
}

const pcIdGroups = [4, 4, 4, 4];
const codeGroups = [5, 5];

const _notALink = 'This is not a BubblePlay pairing link.';
const _missing = 'The pairing link has no PC ID or no code.';
const _badId = 'The PC ID in the link is not valid.';
const _badCode = 'The code in the link is not valid.';

/// Reads the link a PC shows: `bubbleplay://pair?relay=...&pc=...&code=...` (what the QR code
/// carries), or the browser form `https://relay.example/pair#pc=...&code=...`, whose relay is the
/// page's own origin. Nothing is logged: the link carries the one-time code.
LinkResult parsePairingLink(String text) {
  final uri = Uri.tryParse(text.trim());
  if (uri == null) return const LinkResult._(null, _notALink);
  final Map<String, String> params;
  String? relay;
  if (uri.scheme == 'bubbleplay' && uri.host == 'pair') {
    params = uri.queryParameters;
    relay = params['relay'];
  } else if ((uri.scheme == 'https' || uri.scheme == 'http') &&
      uri.pathSegments.where((s) => s.isNotEmpty).toList().join('/') ==
          'pair') {
    try {
      params = Uri.splitQueryString(uri.fragment);
    } on FormatException {
      return const LinkResult._(null, _notALink);
    }
    relay = '${uri.scheme}://${uri.authority}';
  } else {
    return const LinkResult._(null, _notALink);
  }
  final pc = params['pc'];
  final code = params['code'];
  if (pc == null || code == null) return const LinkResult._(null, _missing);
  final id = codeCharacters(pc, pcIdGroups);
  if (id.length != 16) return const LinkResult._(null, _badId);
  final secret = codeCharacters(code, codeGroups);
  if (secret.length != 10) return const LinkResult._(null, _badCode);
  String? origin;
  if (relay != null) {
    final normal = normaliseRelay(relay);
    if (normal.error case final error?) return LinkResult._(null, error);
    origin = normal.origin;
  }
  return LinkResult._(
    PairingLink(
      pcId: formatCode(id, pcIdGroups),
      code: formatCode(secret, codeGroups),
      relay: origin,
    ),
    null,
  );
}
