import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_tokens.dart';
import 'pointer_controls.dart';
import 'session_intents.dart';
import 'session_keys.dart';
import 'session_pointer.dart';

/// [child] with the key bar under it, both above the phone's keyboard; only [child] where there
/// are no [keys] to press.
class OverKeyBar extends StatelessWidget {
  const OverKeyBar({
    super.key,
    required this.keys,
    this.pointer,
    required this.live,
    this.files = false,
    this.attention = false,
    required this.more,
    required this.child,
  });

  final SessionKeys? keys;
  final SessionPointer? pointer;
  final bool live;
  final bool files;
  final bool attention;
  final List<Widget> Function() more;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final keys = this.keys;
    if (keys == null) return child;
    return Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(child: child),
          KeyBar(keys: keys, pointer: pointer, live: live, files: files, attention: attention, more: more),
        ],
      ),
    );
  }
}

/// The bar at the bottom of a session on a phone, with every control of the session in reach of a
/// thumb: the phone's keyboard, the PC's monitors, the touch mode, the shortcuts, the keys the
/// keyboard does not have, the arrows, the phone's clipboard and files, and a menu with the rest.
/// While the keyboard is open the modifiers have a row of their own right above it. The bar and its
/// pads do not take the focus, so the keyboard stays open.
class KeyBar extends StatefulWidget {
  const KeyBar({
    super.key,
    required this.keys,
    this.pointer,
    required this.live,
    this.files = false,
    this.attention = false,
    required this.more,
  });

  final SessionKeys keys;

  /// How a finger points; without it the bar has no switch for it.
  final SessionPointer? pointer;

  /// The PC takes input. Without it nothing here presses a key, and an open pad closes.
  final bool live;

  /// The PC takes files.
  final bool files;

  /// Something in the menu waits for the person.
  final bool attention;

  /// The rows of the menu at the end of the bar.
  final List<Widget> Function() more;

  @override
  State<KeyBar> createState() => _KeyBarState();
}

enum _Pad { keys, arrows, more }

class _KeyBarState extends State<KeyBar> {
  _Pad? _open;

  /// The key that is held: a second press of it is its repeat.
  String? _down;

  /// Inside the open pad, to close it from here.
  BuildContext? _pad;
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(onInactive: _close);
  }

  @override
  void didUpdateWidget(KeyBar old) {
    super.didUpdateWidget(old);
    // The menu stays: leaving and the settings need no PC.
    if (!widget.live && _open != _Pad.more) WidgetsBinding.instance.addPostFrameCallback((_) => _close());
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  void _close() {
    final pad = _pad;
    if (pad != null && pad.mounted && (ModalRoute.isCurrentOf(pad) ?? false)) Navigator.of(pad).pop();
  }

  void _show(BuildContext anchor, _Pad pad, Widget Function() content, {double? width}) {
    setState(() => _open = pad);
    unawaited(
      showPopover<void>(
        anchor,
        globalRectOf(anchor),
        above: true,
        keepFocus: true,
        (context) {
          _pad = context;
          return MenuSurface(
            width: width,
            padding: const EdgeInsets.all(Space.sm),
            child: SingleChildScrollView(child: content()),
          );
        },
      ).whenComplete(() {
        _pad = null;
        if (mounted) setState(() => _open = null);
      }),
    );
  }

  Future<void> _paste(BuildContext context) async {
    final result = await widget.keys.pasteClipboard().catchError((_) => PasteResult.failed);
    if (!context.mounted || result == PasteResult.sent) return;
    showToast(
      context,
      builder: (context, progress) => ToastCard(
        title: result == PasteResult.empty ? 'The phone clipboard is empty' : 'Paste did not go through',
      ),
    );
  }

  Future<void> _phase(String code, KeyPhase phase) => widget.keys.key(code, phase).catchError((_) {});

  /// A key of a pad. One that [repeats] does so while it is held.
  KeyButton _key(String code, String label, {String? spoken, Ico? icon, bool repeats = false}) => KeyButton(
        key: ValueKey('key-$code'),
        label: icon == null ? label : null,
        icon: icon,
        semanticLabel: spoken ?? (icon == null ? null : label),
        repeats: repeats,
        intent: _press(code),
        release: _release(code),
      );

  Intent _press(String code) => Run(
        widget.live
            ? () {
                unawaited(_phase(code, _down == code ? KeyPhase.repeat : KeyPhase.down));
                _down = code;
              }
            : null,
        id: ('press', code),
      );

  Intent _release(String code) => Run(() {
        unawaited(_phase(code, KeyPhase.up));
        _down = null;
      }, id: ('release', code));

  Widget _modifiers() => ValueListenableBuilder(
        valueListenable: widget.keys.state,
        builder: (context, state, _) => KeyPad(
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
        ),
      );

  Widget _keysPad() => SizedBox(
        width: AppSizes.keysPad,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: Space.xxs,
          children: [
            _modifiers(),
            KeyPad(
              rows: [
                [
                  _key('Escape', 'Esc', spoken: 'Escape'),
                  _key('Tab', 'Tab'),
                  _key('Home', 'Home'),
                  _key('End', 'End'),
                  _key('PageUp', 'PgUp', spoken: 'Page up', repeats: true),
                  _key('PageDown', 'PgDn', spoken: 'Page down', repeats: true),
                ],
                [
                  _key('Delete', 'Del', spoken: 'Delete', repeats: true),
                  _key('ArrowLeft', 'Left', icon: Ico.arrowLeft, repeats: true),
                  _key('ArrowUp', 'Up', icon: Ico.arrowUp, repeats: true),
                  _key('ArrowDown', 'Down', icon: Ico.arrowDown, repeats: true),
                  _key('ArrowRight', 'Right', icon: Ico.arrowRight, repeats: true),
                ],
                for (final start in const [1, 7]) [for (var i = start; i < start + 6; i++) _key('F$i', 'F$i')],
              ],
            ),
          ],
        ),
      );

  Widget _arrowsPad() => ArrowPad(
        intent: (arrow) => _press(_arrowCode(arrow)),
        release: (arrow) => _release(_arrowCode(arrow)),
        center: _key('Enter', 'Enter'),
        topLeft: _key('Home', 'Home'),
        topRight: _key('PageUp', 'PgUp', spoken: 'Page up', repeats: true),
        bottomLeft: _key('End', 'End'),
        bottomRight: _key('PageDown', 'PgDn', spoken: 'Page down', repeats: true),
      );

  Widget _padButton(_Pad pad, Ico icon, String name, Widget Function() content) => Builder(
        builder: (anchor) => EdgeStripButton(
          key: ValueKey('session-${pad.name}'),
          icon: icon,
          semanticLabel: name,
          menu: true,
          selected: _open == pad,
          intent: Run(widget.live ? () => _show(anchor, pad, content) : null, id: pad),
        ),
      );

  Widget _menu() => Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: widget.more(),
      );

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
        valueListenable: widget.keys.state,
        builder: (context, state, _) => Actions(
          actions: {
            ShowKeyboardIntent: IntentAction<ShowKeyboardIntent>(
              (intent, context) => unawaited(widget.keys.showKeyboard(intent.show).catchError((_) {})),
              // It can be put away at any time.
              enabled: (intent) => widget.live || !intent.show,
            ),
            SetModifierIntent: IntentAction<SetModifierIntent>(
              (intent, context) =>
                  unawaited(widget.keys.setModifier(intent.modifier, intent.latch).catchError((_) {})),
              enabled: (intent) => widget.live,
            ),
            ReleaseModifiersIntent: IntentAction<ReleaseModifiersIntent>(
              (intent, context) => unawaited(widget.keys.releaseModifiers().catchError((_) {})),
            ),
            PastePhoneClipboardIntent: IntentAction<PastePhoneClipboardIntent>(
              (intent, context) => unawaited(_paste(context)),
              enabled: (intent) => widget.live,
            ),
          },
          child: EdgeStrip.docked(
            // The menu, or what is held, stays in view when the bar scrolls.
            pinLast: true,
            items: [
              EdgeStripButton(
                key: const ValueKey('session-keyboard'),
                icon: state.keyboard ? Ico.keyboardHide : Ico.keyboard,
                semanticLabel: state.keyboard ? 'Hide keyboard' : 'Show keyboard',
                selected: state.keyboard,
                intent: ShowKeyboardIntent(!state.keyboard),
              ),
              const EdgeStripButton(
                key: ValueKey('session-monitors'),
                icon: Ico.monitor,
                semanticLabel: 'Monitors',
                intent: PickDisplayIntent(),
              ),
              if (widget.pointer case final pointer?) TouchModeButton(pointer: pointer),
              const EdgeStripButton(
                key: ValueKey('session-shortcuts'),
                icon: Ico.bullets,
                semanticLabel: 'Shortcuts',
                intent: OpenShortcutsIntent(),
              ),
              _padButton(_Pad.keys, Ico.layoutGrid, 'Keys', _keysPad),
              _padButton(_Pad.arrows, Ico.arrowLeftRight, 'Arrow keys', _arrowsPad),
              const EdgeStripButton(
                key: ValueKey('session-paste'),
                icon: Ico.clipboardPaste,
                semanticLabel: 'Paste phone clipboard',
                intent: PastePhoneClipboardIntent(),
              ),
              if (widget.files)
                const EdgeStripButton(
                  key: ValueKey('session-attach'),
                  icon: Ico.attach,
                  semanticLabel: 'Send files to the PC',
                  intent: ChooseFilesIntent(),
                ),
              Builder(
                builder: (anchor) => EdgeStripButton(
                  key: const ValueKey('session-more'),
                  icon: Ico.more,
                  semanticLabel: 'More',
                  menu: true,
                  selected: _open == _Pad.more,
                  signal: widget.attention,
                  intent: Run(() => _show(anchor, _Pad.more, _menu, width: Widths.menu), id: _Pad.more),
                ),
              ),
              if (state.held.isNotEmpty)
                EdgeStripButton(
                  key: const ValueKey('session-release-modifiers'),
                  icon: Ico.close,
                  label: state.held,
                  semanticLabel: 'Release ${state.held}',
                  signal: true,
                  intent: const ReleaseModifiersIntent(),
                ),
            ],
            below: state.keyboard ? _modifiers() : null,
          ),
        ),
      );
}

String _arrowCode(AxisDirection arrow) => switch (arrow) {
      AxisDirection.up => 'ArrowUp',
      AxisDirection.right => 'ArrowRight',
      AxisDirection.down => 'ArrowDown',
      AxisDirection.left => 'ArrowLeft',
    };
