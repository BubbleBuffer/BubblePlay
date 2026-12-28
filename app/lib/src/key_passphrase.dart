import 'package:flutter/services.dart';

/// The passphrase of this device's key, and its removal. The key itself never changes with a passphrase.
abstract interface class KeyPassphrase {
  Future<bool> isSet();

  /// Seals the key under [next], or leaves it without a passphrase when [next] is null. [current]
  /// opens it first; null when none is set. Returns what went wrong, or null when it is done.
  Future<String?> change({required String? current, required String? next});

  /// Deletes this device's key, also one that cannot be opened. Throws when it is still there.
  Future<void> remove();
}

/// The Android side of [KeyPassphrase]: `bubbleplay/key` (`KeyPassphrase.kt`).
class MethodKeyPassphrase implements KeyPassphrase {
  const MethodKeyPassphrase();

  static const _channel = MethodChannel('bubbleplay/key');

  @override
  Future<bool> isSet() async => await _channel.invokeMethod<bool>('protected') ?? false;

  @override
  Future<String?> change({required String? current, required String? next}) =>
      _channel.invokeMethod<String>('change', {'current': current, 'next': next});

  @override
  Future<void> remove() => _channel.invokeMethod<void>('remove');
}
