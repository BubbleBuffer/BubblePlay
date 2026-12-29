import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart';

/// Says for a moment what the person just did, when the picture does not show it: a shortcut that
/// was sent, a paste, another touch mode. The newest replaces the one before.
class Echo extends ChangeNotifier {
  String? _text;
  Timer? _timer;

  /// What is shown now, or null.
  String? get text => _text;

  void say(String text) {
    _text = text;
    _timer?.cancel();
    _timer = Timer(Motion.confirm, () {
      _text = null;
      notifyListeners();
    });
    notifyListeners();
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }
}

/// Gives a session's controls its [Echo].
class EchoScope extends InheritedWidget {
  const EchoScope({super.key, required this.echo, required super.child});

  final Echo echo;

  /// Sheets and menus stand outside the session: take it before opening one.
  static Echo? of(BuildContext context) => context.getInheritedWidgetOfExactType<EchoScope>()?.echo;

  @override
  bool updateShouldNotify(EchoScope old) => echo != old.echo;
}

/// The line of [echo] at the bottom of the picture. It takes no touches.
class EchoLine extends StatelessWidget {
  const EchoLine(this.echo, {super.key});

  final Echo echo;

  @override
  Widget build(BuildContext context) => IgnorePointer(
        child: ListenableBuilder(
          listenable: echo,
          builder: (context, _) => AnimatedSwitcher(
            duration: Motion.of(context).fast,
            child: switch (echo.text) {
              final text? => Semantics(
                  key: ValueKey(text),
                  liveRegion: true,
                  child: BlockCard(
                    depth: 0,
                    borderRadius: Radii.pill,
                    padding: const EdgeInsets.symmetric(horizontal: Space.lg, vertical: Space.sm),
                    child: Text(
                      text,
                      textAlign: TextAlign.center,
                      style: ts(context.type.uiSmall, context.colors.textPrimary, weight: Weight.strong),
                    ),
                  ),
                ),
              null => const SizedBox.shrink(),
            },
          ),
        ),
      );
}
