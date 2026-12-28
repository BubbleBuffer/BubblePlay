import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// What the PC encodes the picture with. The names are the ones the platform stores.
enum StreamCodec {
  auto('Auto'),
  hevc('HEVC'),
  h264('H.264');

  const StreamCodec(this.label);

  final String label;
}

/// The settings only a phone has. The platform keeps them.
@immutable
class PhoneSettingsState {
  const PhoneSettingsState({
    this.startFullscreen = false,
    this.keepScreenOn = true,
    this.stayConnected = true,
    this.codec = StreamCodec.auto,
    this.defaultMonitorName = '',
  });

  final bool startFullscreen;
  final bool keepScreenOn;

  /// The session goes on while the app is in the background.
  final bool stayConnected;
  final StreamCodec codec;

  /// What the saved default monitor was called, for when the PC does not list it.
  final String defaultMonitorName;

  PhoneSettingsState copyWith({bool? startFullscreen, bool? keepScreenOn, bool? stayConnected, StreamCodec? codec}) =>
      PhoneSettingsState(
        startFullscreen: startFullscreen ?? this.startFullscreen,
        keepScreenOn: keepScreenOn ?? this.keepScreenOn,
        stayConnected: stayConnected ?? this.stayConnected,
        codec: codec ?? this.codec,
        defaultMonitorName: defaultMonitorName,
      );
}

/// Reads and changes the phone's own settings; a change also takes hold in a running session.
abstract interface class PhoneSettings {
  ValueListenable<PhoneSettingsState> get state;

  Future<void> setStartFullscreen(bool on);
  Future<void> setKeepScreenOn(bool on);
  Future<void> setStayConnected(bool on);

  /// True when the running session reconnects for it.
  Future<bool> setCodec(StreamCodec codec);
}

/// The Android side of [PhoneSettings]: `bubbleplay/settings` (`PhoneSettings.kt`).
class MethodPhoneSettings implements PhoneSettings {
  MethodPhoneSettings() {
    _channel.setMethodCallHandler((call) async {
      if (call.method == 'changed') _read(call.arguments);
      return null;
    });
    unawaited(_channel.invokeMethod<Object?>('get').then(_read).catchError((_) {}));
  }

  static const _channel = MethodChannel('bubbleplay/settings');
  final _state = ValueNotifier(const PhoneSettingsState());

  @override
  ValueListenable<PhoneSettingsState> get state => _state;

  void _read(Object? at) {
    if (at is! Map) return;
    _state.value = PhoneSettingsState(
      startFullscreen: at['startFullscreen'] == true,
      keepScreenOn: at['keepScreenOn'] == true,
      stayConnected: at['stayConnected'] == true,
      codec: StreamCodec.values.asNameMap()[at['codec']] ?? StreamCodec.auto,
      defaultMonitorName: at['defaultMonitorName'] as String? ?? '',
    );
  }

  Future<bool?> _set(String name, Object value) => _channel.invokeMethod<bool>(name, {'value': value});

  @override
  Future<void> setStartFullscreen(bool on) => _set('startFullscreen', on);

  @override
  Future<void> setKeepScreenOn(bool on) => _set('keepScreenOn', on);

  @override
  Future<void> setStayConnected(bool on) => _set('stayConnected', on);

  @override
  Future<bool> setCodec(StreamCodec codec) async => await _set('codec', codec.name) ?? false;
}
