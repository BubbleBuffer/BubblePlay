import 'json_util.dart';

/// Why a connect attempt ended, for `Failed`. Each is a typed reason from the core; the screen
/// never reads the message to decide what to show.
sealed class ConnError {
  const ConnError();

  factory ConnError.fromJson(Object? json) {
    final variant = JsonVariant.parse(json);
    switch (variant.name) {
      case 'NoFirstFrame':
        {
          final map = jsonMap(variant.value);
          return NoFirstFrame(secs: jsonInt(jsonField(map, 'secs')));
        }
      case 'RelayUnreachable':
        return const RelayUnreachable();
      case 'PcOffline':
        return const PcOffline();
      case 'KeyLocked':
        return const KeyLocked();
      case 'Other':
        {
          final map = jsonMap(variant.value);
          return OtherConnError(message: jsonString(jsonField(map, 'message')));
        }
      case 'NoHardwareDecoder':
        {
          final map = jsonMap(variant.value);
          return NoHardwareDecoder(
            codec: jsonString(jsonField(map, 'codec')),
            detail: jsonString(jsonField(map, 'detail')),
          );
        }
      case 'PcKeyChanged':
        return const PcKeyChanged();
      case 'Ended':
        {
          final map = jsonMap(variant.value);
          return EndedConnError(message: jsonString(jsonField(map, 'message')));
        }
    }
    throw FormatException('Unknown ConnError variant: ${variant.name}');
  }

  Object? toJson();
}

/// Key accepted, stream negotiated, but no video within [secs].
class NoFirstFrame extends ConnError {
  const NoFirstFrame({required this.secs});

  final int secs;

  @override
  Object? toJson() => <String, Object?>{
        'NoFirstFrame': <String, Object?>{'secs': secs},
      };
}

/// The relay did not answer.
class RelayUnreachable extends ConnError {
  const RelayUnreachable();

  @override
  Object? toJson() => 'RelayUnreachable';
}

/// The relay took this device but the PC never answered: its host is not connected.
class PcOffline extends ConnError {
  const PcOffline();

  @override
  Object? toJson() => 'PcOffline';
}

/// This device's key is not unlocked, so nothing could be signed.
class KeyLocked extends ConnError {
  const KeyLocked();

  @override
  Object? toJson() => 'KeyLocked';
}

/// Any other reason; [message] is the real one.
class OtherConnError extends ConnError {
  const OtherConnError({required this.message});

  final String message;

  @override
  Object? toJson() => <String, Object?>{
        'Other': <String, Object?>{'message': message},
      };
}

/// This computer has no hardware decoder for the stream's codec.
class NoHardwareDecoder extends ConnError {
  const NoHardwareDecoder({required this.codec, required this.detail});

  final String codec;

  /// The one-line reason from `media::NoHardwareVideoDecoder`.
  final String detail;

  @override
  Object? toJson() => <String, Object?>{
        'NoHardwareDecoder': <String, Object?>{'codec': codec, 'detail': detail},
      };
}

/// The PC's key does not match the pinned one; nothing was sent.
class PcKeyChanged extends ConnError {
  const PcKeyChanged();

  @override
  Object? toJson() => 'PcKeyChanged';
}

/// A session that was running ended; [message] says why.
class EndedConnError extends ConnError {
  const EndedConnError({required this.message});

  final String message;

  @override
  Object? toJson() => <String, Object?>{
        'Ended': <String, Object?>{'message': message},
      };
}
