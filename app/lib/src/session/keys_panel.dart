import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_tokens.dart';
import 'echo.dart';
import 'session_intents.dart';
import 'session_keys.dart';
import 'shortcuts_menu.dart';

/// Ctrl, Alt, Shift and Win, latched for the next key or locked.
class ModifierKeys extends StatelessWidget {
  const ModifierKeys({super.key, required this.state});

  final SessionKeysState state;

  @override
  Widget build(BuildContext context) => KeyPad(
        rows: [
          [
            for (final modifier in Modifier.values)
              LatchKey(
                key: ValueKey('modifier-${modifier.name}'),
                label: modifier.label,
                semanticLabel: modifier.spoken,
                value: state.latch(modifier),
                intent: (latch) => SetModifierIntent(modifier, latch),
              ),
          ],
        ],
      );
}

/// The panel between the picture and the key bar: paste, copy and the shortcuts, the modifiers,
/// and the keys a phone's keyboard does not have, the arrows or F1 to F12.
class KeysPanel extends StatefulWidget {
  const KeysPanel({super.key, required this.keys, required this.state, required this.live});

  final SessionKeys keys;
  final SessionKeysState state;

  /// The PC takes input.
  final bool live;

  @override
  State<KeysPanel> createState() => _KeysPanelState();
}

class _KeysPanelState extends State<KeysPanel> {
  bool _functionKeys = false;

  /// The key that is held: a second press of it is its repeat.
  String? _down;

  /// A key. One that [repeats] does so while it is held.
  KeyButton _key(String code, String label, {String? spoken, Ico? icon, bool repeats = false}) => KeyButton(
        key: ValueKey('key-$code'),
        label: icon == null ? label : null,
        icon: icon,
        semanticLabel: spoken ?? (icon == null ? null : label),
        repeats: repeats,
        intent: _press(code),
        release: _release(code),
      );

  // A held key is let go after the panel is gone, so neither closure reads the widget then.
  Intent _press(String code) {
    final keys = widget.keys;
    return Run(
      widget.live
          ? () {
              unawaited(keys.key(code, _down == code ? KeyPhase.repeat : KeyPhase.down).catchError((_) {}));
              _down = code;
            }
          : null,
      id: ('press', code),
    );
  }

  Intent _release(String code) {
    final keys = widget.keys;
    return Run(() {
      unawaited(keys.key(code, KeyPhase.up).catchError((_) {}));
      _down = null;
    }, id: ('release', code));
  }

  /// Sends the shortcut of the list with these keys.
  Future<void> _chord(List<String> wanted) async {
    final keys = widget.keys;
    final echo = EchoScope.of(context);
    final chords = await keys.shortcuts().catchError((_) => const <KeyShortcut>[]);
    final index = chords.indexWhere((chord) => listEquals(chord.keys, wanted));
    if (index < 0) {
      echo?.say('Shortcut not sent');
      return;
    }
    await sendShortcut(keys, index, wanted.join('+'), echo);
  }

  Widget _chordButton(String name, String label, List<String> chord) => Button.secondary(
        key: ValueKey('session-$name'),
        label: label,
        expand: true,
        intent: Run(widget.live ? () => unawaited(_chord(chord)) : null, id: ('chord', name)),
      );

  /// Four buttons as wide as their labels ask, or two rows of two where one row is too narrow
  /// for them at this text size.
  Widget _actions() {
    const paste = Button.secondary(
      key: ValueKey('session-paste'),
      label: 'Paste',
      icon: Ico.clipboardPaste,
      semanticLabel: 'Paste phone clipboard',
      expand: true,
      intent: PastePhoneClipboardIntent(),
    );
    final copy = _chordButton('copy', 'Copy', const ['Ctrl', 'C']);
    final altTab = _chordButton('alt-tab', 'Alt Tab', const ['Alt', 'Tab']);
    const shortcuts = Button.secondary(
      key: ValueKey('session-shortcuts'),
      label: 'Shortcuts',
      expand: true,
      intent: OpenShortcutsIntent(),
    );
    return LayoutBuilder(
      builder: (context, box) {
        if (box.maxWidth < AppSizes.keysActionsRow * MediaQuery.textScalerOf(context).scale(1)) {
          return Column(
            spacing: Space.xxs,
            children: [
              for (final pair in [
                [paste, copy],
                [altTab, shortcuts],
              ])
                Row(spacing: Space.xxs, children: [for (final button in pair) Expanded(child: button)]),
            ],
          );
        }
        // Each button's share is the width its content needs with the kit's padding and border.
        return Row(
          spacing: Space.xxs,
          children: [
            const Expanded(flex: 92, child: paste),
            Expanded(flex: 64, child: copy),
            Expanded(flex: 80, child: altTab),
            const Expanded(flex: 96, child: shortcuts),
          ],
        );
      },
    );
  }

  Widget _arrowBlocks() => Row(
        spacing: Space.md,
        children: [
          Expanded(
            child: KeyPad(
              rows: [
                [
                  _key('Escape', 'Esc', spoken: 'Escape'),
                  _key('Tab', 'Tab'),
                  _key('Delete', 'Del', spoken: 'Delete', repeats: true),
                ],
                [_key('Home', 'Home'), _key('End', 'End'), _key('Enter', 'Enter')],
              ],
            ),
          ),
          Expanded(
            child: KeyPad(
              rows: [
                [
                  _key('PageUp', 'PgUp', spoken: 'Page up', repeats: true),
                  _key('ArrowUp', 'Up', icon: Ico.arrowUp, repeats: true),
                  _key('PageDown', 'PgDn', spoken: 'Page down', repeats: true),
                ],
                [
                  _key('ArrowLeft', 'Left', icon: Ico.arrowLeft, repeats: true),
                  _key('ArrowDown', 'Down', icon: Ico.arrowDown, repeats: true),
                  _key('ArrowRight', 'Right', icon: Ico.arrowRight, repeats: true),
                ],
              ],
            ),
          ),
        ],
      );

  Widget _functionRows() => KeyPad(
        rows: [
          for (final start in const [1, 7]) [for (var i = start; i < start + 6; i++) _key('F$i', 'F$i')],
        ],
      );

  @override
  Widget build(BuildContext context) => Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: Space.xxs,
        children: [
          _actions(),
          ModifierKeys(state: widget.state),
          _functionKeys ? _functionRows() : _arrowBlocks(),
          Button.secondary(
            key: const ValueKey('session-fkeys'),
            label: _functionKeys ? 'Arrows and Esc' : 'F1 to F12',
            expand: true,
            intent: Run(() => setState(() => _functionKeys = !_functionKeys), id: 'fkeys'),
          ),
        ],
      );
}
