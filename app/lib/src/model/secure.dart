import 'json_util.dart';

/// Which secure screen is open on the PC.
enum SecureKind {
  /// A UAC prompt.
  uac('Uac'),

  /// The lock or sign-in screen.
  lock('Lock'),

  /// Any other secure screen.
  other('Other');

  const SecureKind(this.wire);

  /// The name serde writes.
  final String wire;

  static SecureKind fromJson(Object? json) {
    for (final value in values) {
      if (value.wire == json) return value;
    }
    throw FormatException('Unknown SecureKind: $json');
  }

  String toJson() => wire;
}

/// The secure desktop on screen (UAC prompt, sign-in screen) and what this viewer may do there,
/// as the PC's `secureCapabilities` say.
class SecureDesktop {
  const SecureDesktop({
    required this.kind,
    required this.view,
    required this.deny,
    required this.input,
    this.denyPending = false,
    this.denyError,
  });

  factory SecureDesktop.fromJson(Object? json) {
    final map = jsonMap(json);
    return SecureDesktop(
      kind: SecureKind.fromJson(jsonField(map, 'kind')),
      view: jsonBool(jsonField(map, 'view')),
      deny: jsonBool(jsonField(map, 'deny')),
      input: jsonBool(jsonField(map, 'input')),
      denyPending: jsonBoolOr(map['deny_pending'], false),
      denyError: jsonStringOrNull(map['deny_error']),
    );
  }

  final SecureKind kind;

  /// The PC can show this screen.
  final bool view;

  /// The PC can close the prompt on request (the Deny button).
  final bool deny;

  /// Mouse and keyboard reach this screen.
  final bool input;

  /// Deny was sent and the PC has not answered yet.
  final bool denyPending;

  /// Why the last Deny failed, as the PC or this client said.
  final String? denyError;

  Object? toJson() => <String, Object?>{
        'kind': kind.toJson(),
        'view': view,
        'deny': deny,
        'input': input,
        'deny_pending': denyPending,
        'deny_error': denyError,
      };
}
