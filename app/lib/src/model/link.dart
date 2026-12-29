import 'json_util.dart';

/// The state of the connection to the host.
sealed class Link {
  const Link();

  factory Link.fromJson(Object? json) {
    final variant = JsonVariant.parse(json);
    switch (variant.name) {
      case 'Live':
        return const Live();
      case 'Connecting':
        {
          final map = jsonMap(variant.value);
          return Connecting(
            stage: ConnectStage.fromJson(jsonField(map, 'stage')),
          );
        }
      case 'Reconnecting':
        {
          final map = jsonMap(variant.value);
          return Reconnecting(
            attempt: jsonInt(jsonField(map, 'attempt')),
            secs: jsonInt(jsonField(map, 'secs')),
          );
        }
    }
    throw FormatException('Unknown Link variant: ${variant.name}');
  }

  Object? toJson();
}

/// What a first connection is waiting for.
enum ConnectStage {
  relay('Relay'),
  pc('Pc'),
  video('Video');

  const ConnectStage(this.wire);

  /// The name serde writes.
  final String wire;

  static ConnectStage fromJson(Object? json) {
    for (final value in values) {
      if (value.wire == json) return value;
    }
    throw FormatException('Unknown ConnectStage: $json');
  }
}

/// The stream is up.
class Live extends Link {
  const Live();

  @override
  Object? toJson() => 'Live';
}

/// A first connection is still setting up.
class Connecting extends Link {
  const Connecting({required this.stage});

  final ConnectStage stage;

  @override
  Object? toJson() => <String, Object?>{
        'Connecting': <String, Object?>{'stage': stage.wire},
      };
}

/// The stream dropped and is being re-established.
class Reconnecting extends Link {
  const Reconnecting({required this.attempt, required this.secs});

  final int attempt;
  final int secs;

  @override
  Object? toJson() => <String, Object?>{
        'Reconnecting': <String, Object?>{'attempt': attempt, 'secs': secs},
      };
}
