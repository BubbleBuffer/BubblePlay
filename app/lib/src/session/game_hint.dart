import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart';

/// How long the hint stays up: the web viewer's hint goes away too, and clicks on the strip go
/// to the PC while the pointer is captured, so it cannot carry a Dismiss button.
const gameHintTime = Duration(seconds: 8);

/// What Game mode tells the person when it starts: where the pointer went and the chord that
/// gives it back (the web viewer's hint says "Esc releases it"; the app's chords are
/// Ctrl+Alt+Shift+Z and M, which the PC never sees). A phone releases with Esc, as the native app.
class GameHint extends StatefulWidget {
  const GameHint({required this.captured, this.released = false, this.escapeHeld, super.key});

  /// The pointer is captured by the PC.
  final bool captured;

  /// The pointer was released with the chord. Neither captured nor released means the window
  /// lost focus (or the stream is not ready): the hint says nothing then, because the chord
  /// would not bring the capture back.
  final bool released;

  /// On a phone: whether Esc has to be held, because it goes to the PC. Null on Windows.
  final bool? escapeHeld;

  @override
  State<GameHint> createState() => _GameHintState();
}

class _GameHintState extends State<GameHint> {
  Timer? _timer;
  bool _shown = true;

  @override
  void initState() {
    super.initState();
    _arm();
  }

  @override
  void didUpdateWidget(GameHint old) {
    super.didUpdateWidget(old);
    if (old.captured != widget.captured || old.released != widget.released) _arm();
  }

  void _arm() {
    _shown = true;
    _timer?.cancel();
    _timer = Timer(gameHintTime, () {
      if (mounted) setState(() => _shown = false);
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (!_shown || (!widget.captured && !widget.released)) {
      return const SizedBox.shrink();
    }
    return NoticeBanner(
      key: const ValueKey('session-game-hint'),
      kind: NoticeKind.info,
      message: widget.escapeHeld != null
          ? 'Mouse captured · ${widget.escapeHeld! ? 'hold Esc to release it' : 'Esc releases it'}'
          : widget.captured
          ? 'Pointer captured by the PC. Ctrl+Alt+Shift+Z releases it, '
              'Ctrl+Alt+Shift+M switches to Work.'
          : 'Pointer released. Ctrl+Alt+Shift+Z captures it again.',
    );
  }
}
