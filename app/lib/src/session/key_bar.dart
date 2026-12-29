import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_tokens.dart';
import 'echo.dart';
import 'keys_panel.dart';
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
    this.filesAttention = false,
    this.attention = false,
    required this.panel,
    required this.more,
    required this.child,
  });

  final SessionKeys? keys;
  final SessionPointer? pointer;
  final bool live;
  final bool files;
  final bool filesAttention;
  final bool attention;
  final ValueNotifier<bool> panel;
  final List<Widget> Function() more;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final keys = this.keys;
    if (keys == null) return child;
    return Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
      child: LayoutBuilder(
        builder: (context, box) => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(child: child),
            KeyBar(
              keys: keys,
              pointer: pointer,
              live: live,
              files: files,
              filesAttention: filesAttention,
              attention: attention,
              panel: panel,
              panelHeight: (box.maxHeight - MediaQuery.paddingOf(context).top) * AppSizes.keysPanelShare,
              more: more,
            ),
          ],
        ),
      ),
    );
  }
}

/// The bar at the bottom of a session on a phone, six named buttons in reach of a thumb: the
/// phone's keyboard, the PC's monitors, the touch mode, the Keys panel ([KeysPanel]), the files and
/// a menu with the rest. The panel and the phone's keyboard take turns. The modifiers have a row
/// right above the keyboard while it is open, and under the bar while one is held and the panel is
/// closed. The bar and the panel do not take the focus.
class KeyBar extends StatefulWidget {
  const KeyBar({
    super.key,
    required this.keys,
    this.pointer,
    required this.live,
    this.files = false,
    this.filesAttention = false,
    this.attention = false,
    required this.panel,
    this.panelHeight = double.infinity,
    required this.more,
  });

  final SessionKeys keys;

  /// How a finger points; without it the bar has no switch for it.
  final SessionPointer? pointer;

  /// The PC takes input. Without it nothing here presses a key, and the panel closes.
  final bool live;

  /// The PC takes files.
  final bool files;

  /// A files matter waits for the person.
  final bool filesAttention;

  /// Something in the menu waits for the person.
  final bool attention;

  /// The Keys panel is open. The screen owns it: Back closes the panel.
  final ValueNotifier<bool> panel;

  /// The panel's largest height; a taller one scrolls.
  final double panelHeight;

  /// The rows of the menu at the end of the bar.
  final List<Widget> Function() more;

  @override
  State<KeyBar> createState() => _KeyBarState();
}

class _KeyBarState extends State<KeyBar> {
  bool _menuOpen = false;

  /// Inside the open menu, to close it from here.
  BuildContext? _popover;

  /// The keyboard as last seen: the panel closes when it opens.
  late bool _keyboard;
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    _keyboard = widget.keys.state.value.keyboard;
    widget.keys.state.addListener(_keyboardChanged);
    _lifecycle = AppLifecycleListener(onInactive: _away);
  }

  @override
  void didUpdateWidget(KeyBar old) {
    super.didUpdateWidget(old);
    if (old.keys != widget.keys) {
      old.keys.state.removeListener(_keyboardChanged);
      widget.keys.state.addListener(_keyboardChanged);
      _keyboardChanged();
    }
    // The menu stays: leaving and the settings need no PC.
    if (!widget.live && widget.panel.value) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) widget.panel.value = false;
      });
    }
  }

  @override
  void dispose() {
    widget.keys.state.removeListener(_keyboardChanged);
    _lifecycle.dispose();
    super.dispose();
  }

  void _keyboardChanged() {
    final open = widget.keys.state.value.keyboard;
    if (open && !_keyboard) widget.panel.value = false;
    _keyboard = open;
  }

  void _away() {
    widget.panel.value = false;
    final popover = _popover;
    if (popover != null && popover.mounted && (ModalRoute.isCurrentOf(popover) ?? false)) {
      Navigator.of(popover).pop();
    }
  }

  void _togglePanel() {
    final open = !widget.panel.value;
    if (open && widget.keys.state.value.keyboard) _showKeyboard(false);
    widget.panel.value = open;
  }

  void _showKeyboard(bool show) => unawaited(widget.keys.showKeyboard(show).catchError((_) {}));

  void _showMenu(BuildContext anchor) {
    setState(() => _menuOpen = true);
    unawaited(
      showPopover<void>(
        anchor,
        globalRectOf(anchor),
        above: true,
        keepFocus: true,
        (context) {
          _popover = context;
          return MenuSurface(
            width: Widths.menu,
            padding: const EdgeInsets.all(Space.sm),
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: widget.more(),
              ),
            ),
          );
        },
      ).whenComplete(() {
        _popover = null;
        if (mounted) setState(() => _menuOpen = false);
      }),
    );
  }

  Future<void> _paste(BuildContext context) async {
    final echo = EchoScope.of(context);
    final result = await widget.keys.pasteClipboard().catchError((_) => PasteResult.failed);
    echo?.say(switch (result) {
      PasteResult.sent => 'Paste sent',
      PasteResult.empty => 'The phone clipboard is empty',
      PasteResult.failed => 'Paste did not go through',
    });
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: Listenable.merge([widget.keys.state, widget.panel]),
        builder: (context, _) {
          final state = widget.keys.state.value;
          final panel = widget.panel.value;
          return Actions(
            actions: {
              ShowKeyboardIntent: IntentAction<ShowKeyboardIntent>(
                (intent, context) => _showKeyboard(intent.show),
                // It can be put away at any time.
                enabled: (intent) => widget.live || !intent.show,
              ),
              SetModifierIntent: IntentAction<SetModifierIntent>(
                (intent, context) =>
                    unawaited(widget.keys.setModifier(intent.modifier, intent.latch).catchError((_) {})),
                enabled: (intent) => widget.live,
              ),
              PastePhoneClipboardIntent: IntentAction<PastePhoneClipboardIntent>(
                (intent, context) => unawaited(_paste(context)),
                enabled: (intent) => widget.live,
              ),
            },
            child: EdgeStrip.docked(
              labelled: true,
              items: [
                EdgeStripButton(
                  key: const ValueKey('session-keyboard'),
                  icon: state.keyboard ? Ico.keyboardHide : Ico.keyboard,
                  label: 'Keyboard',
                  semanticLabel: state.keyboard ? 'Hide keyboard' : 'Show keyboard',
                  selected: state.keyboard,
                  intent: ShowKeyboardIntent(!state.keyboard),
                ),
                const EdgeStripButton(
                  key: ValueKey('session-monitors'),
                  icon: Ico.monitor,
                  label: 'Monitors',
                  intent: PickDisplayIntent(),
                ),
                if (widget.pointer case final pointer?) TouchModeButton(pointer: pointer),
                EdgeStripButton(
                  key: const ValueKey('session-keys'),
                  icon: Ico.layoutGrid,
                  label: 'Keys',
                  menu: true,
                  selected: panel,
                  intent: Run(widget.live ? _togglePanel : null, id: 'keys'),
                ),
                if (widget.files)
                  EdgeStripButton(
                    key: const ValueKey('session-files'),
                    icon: Ico.folder,
                    label: 'Files',
                    signal: widget.filesAttention,
                    intent: const OpenFilesIntent(),
                  ),
                Builder(
                  builder: (anchor) => EdgeStripButton(
                    key: const ValueKey('session-more'),
                    icon: Ico.more,
                    label: 'More',
                    menu: true,
                    selected: _menuOpen,
                    signal: widget.attention,
                    intent: Run(() => _showMenu(anchor), id: 'more'),
                  ),
                ),
              ],
              above: panel
                  ? ConstrainedBox(
                      constraints: BoxConstraints(maxHeight: widget.panelHeight),
                      child: SingleChildScrollView(
                        child: KeysPanel(keys: widget.keys, state: state, live: widget.live),
                      ),
                    )
                  : null,
              below: !panel && (state.keyboard || state.held.isNotEmpty) ? ModifierKeys(state: state) : null,
            ),
          );
        },
      );
}
