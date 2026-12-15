/// Why pairing came back to the input form. A state without the field reads as [other].
enum PairErrorKind {
  other,
  codeRefused,
  relayUnreachable;

  /// The name in the state JSON.
  String get wire => switch (this) {
    other => 'Other',
    codeRefused => 'CodeRefused',
    relayUnreachable => 'RelayUnreachable',
  };

  static PairErrorKind parse(Object? value) => switch (value) {
    'CodeRefused' => codeRefused,
    'RelayUnreachable' => relayUnreachable,
    _ => other,
  };
}
