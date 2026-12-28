import 'package:bb_ui/session.dart' show KeyLatch;
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// The modifiers of the key bar, in its order. [code] is the DOM `KeyboardEvent.code` the core uses.
enum Modifier {
  ctrl('ControlLeft', 'Ctrl', 'Control'),
  alt('AltLeft', 'Alt', 'Alt'),
  shift('ShiftLeft', 'Shift', 'Shift'),
  win('MetaLeft', 'Win', 'Windows');

  const Modifier(this.code, this.label, this.spoken);

  final String code;
  final String label;
  final String spoken;
}

/// What a finger does to a key of the bar. The PC does not repeat a held key by itself, so the
/// bar sends each repeat.
enum KeyPhase { down, repeat, up }

/// What the key bar shows: whether the phone's keyboard is open, and the modifiers.
@immutable
class SessionKeysState {
  const SessionKeysState({this.keyboard = false, this.modifiers = const {}});

  final bool keyboard;

  /// The modifiers that are not off.
  final Map<Modifier, KeyLatch> modifiers;

  KeyLatch latch(Modifier modifier) => modifiers[modifier] ?? KeyLatch.off;

  /// The labels of the modifiers that are on, "Ctrl+Shift"; empty when none is.
  String get held => [
        for (final modifier in Modifier.values)
          if (latch(modifier) != KeyLatch.off) modifier.label,
      ].join('+');
}

/// A row of the Shortcuts menu: what it does and its keys, "Ctrl", "Shift", "T".
@immutable
class KeyShortcut {
  const KeyShortcut(this.label, this.keys);

  final String label;
  final List<String> keys;
}

/// What became of "Paste phone clipboard".
enum PasteResult { sent, empty, failed }

/// Typing into the session from a phone: its keyboard, and the keys it does not have. The platform
/// owns the text input and the modifiers, because both meet there: a latched Ctrl goes with the
/// next letter of the phone's keyboard. Where a platform has none of this there is no
/// [SessionKeys], and the session shows no key bar.
abstract interface class SessionKeys {
  ValueListenable<SessionKeysState> get state;

  Future<void> showKeyboard(bool show);

  /// One phase of a key, by its DOM code ("PageUp").
  Future<void> key(String code, KeyPhase phase);

  Future<void> setModifier(Modifier modifier, KeyLatch latch);

  /// Lets go of every modifier.
  Future<void> releaseModifiers();

  /// Pastes the text on the phone's clipboard on the PC.
  Future<PasteResult> pasteClipboard();

  /// The chords of the Shortcuts menu.
  Future<List<KeyShortcut>> shortcuts();

  /// Sends one of [shortcuts], by its place.
  Future<void> shortcut(int index);
}

/// The Android side of [SessionKeys]: `bubbleplay/keys` (`KeysRouter.kt`).
class MethodSessionKeys implements SessionKeys {
  MethodSessionKeys() {
    _channel.setMethodCallHandler(_call);
  }

  static const _channel = MethodChannel('bubbleplay/keys');
  final _state = ValueNotifier(const SessionKeysState());

  @override
  ValueListenable<SessionKeysState> get state => _state;

  Future<Object?> _call(MethodCall call) async {
    final at = call.arguments;
    if (call.method != 'state' || at is! Map) return null;
    final latched = at['latched'] as List? ?? const [];
    final locked = at['locked'] as List? ?? const [];
    _state.value = SessionKeysState(
      keyboard: at['keyboard'] == true,
      modifiers: {
        for (final modifier in Modifier.values)
          if (locked.contains(modifier.code))
            modifier: KeyLatch.locked
          else if (latched.contains(modifier.code))
            modifier: KeyLatch.once,
      },
    );
    return null;
  }

  @override
  Future<void> showKeyboard(bool show) => _channel.invokeMethod<void>('keyboard', {'show': show});

  @override
  Future<void> key(String code, KeyPhase phase) =>
      _channel.invokeMethod<void>('key', {'code': code, 'phase': phase.name});

  @override
  Future<void> setModifier(Modifier modifier, KeyLatch latch) =>
      _channel.invokeMethod<void>('modifier', {'code': modifier.code, 'state': latch.name});

  @override
  Future<void> releaseModifiers() => _channel.invokeMethod<void>('clear');

  @override
  Future<PasteResult> pasteClipboard() async {
    final result = await _channel.invokeMethod<String>('paste');
    return PasteResult.values.asNameMap()[result] ?? PasteResult.failed;
  }

  @override
  Future<List<KeyShortcut>> shortcuts() async => [
        for (final row in await _channel.invokeListMethod<Map<Object?, Object?>>('shortcuts') ?? const [])
          KeyShortcut(row['label']! as String, (row['keys']! as List).cast<String>()),
      ];

  @override
  Future<void> shortcut(int index) => _channel.invokeMethod<void>('shortcut', {'index': index});
}
