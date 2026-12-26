import 'dart:math' as math;

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';

/// What the veil over the session says while files are dragged over it, in the web viewer's
/// words (`showDropHint` in `worker/public/file-ui.js`).
({String title, String detail}) veilText(DragVeil veil) {
  switch (veil.mode) {
    case DragMode.save:
      return (
        title: 'Drop to send to the PC',
        detail: r'Saved in Downloads\BubblePlay.',
      );
    case DragMode.drop:
      final count = veil.count == 0
          ? ''
          : '${veil.count} ${veil.count == 1 ? 'file' : 'files'} · ';
      return (title: 'Drop on PC here', detail: '${count}Release to send to this spot.');
    case DragMode.blocked:
      return (
        title: "Can't drop here yet",
        detail: describeFileError('drop-not-ready'),
      );
  }
}

/// The card of a large drop, as the web viewer words it (`largeDropStatus`), with Cancel while
/// it runs and Dismiss once every file has finished.
Widget dropCard(DropProgress drop) {
  final files = '${drop.count} ${drop.count == 1 ? 'file' : 'files'}';
  final (kind, title, detail) = switch (drop.phase) {
    // The PC app did not take the drop and the files were sent to its Downloads instead: say
    // what became of them, not the error of the drop.
    DropPhase.failed when drop.saved > 0 => (
        NoticeKind.danger,
        'Saved ${drop.saved} of ${drop.count} files',
        describeFileError(drop.error),
      ),
    DropPhase.failed => (
        NoticeKind.danger,
        "Couldn't drop files on PC",
        describeFileError(drop.error),
      ),
    DropPhase.saving => (
        NoticeKind.info,
        'Saving on the PC… '
            '${drop.total == 0 ? 0 : math.min(100, drop.bytes * 100 ~/ drop.total)}%',
        '$files · ${formatBytes(drop.bytes)} of ${formatBytes(drop.total)}',
      ),
    DropPhase.saved => (
        NoticeKind.info,
        r'Saved in Downloads\BubblePlay',
        drop.count == 1
            ? 'The PC app did not take this file where you dropped it.'
            : 'The PC app did not take these files where you dropped them.',
      ),
    DropPhase.cancelled => (
        NoticeKind.attention,
        'File drop cancelled',
        'Check the PC app before trying again.',
      ),
    DropPhase.done => (
        NoticeKind.info,
        'Dropped on PC',
        '$files · ${formatBytes(drop.total)}',
      ),
    DropPhase.attaching => (
        NoticeKind.info,
        'Attaching…',
        'Waiting for the PC app to accept.',
      ),
    DropPhase.sending => (
        NoticeKind.info,
        'Sending files to PC… '
            '${drop.total == 0 ? 0 : math.min(100, drop.bytes * 100 ~/ drop.total)}%',
        '$files · ${formatBytes(drop.bytes)} of ${formatBytes(drop.total)}',
      ),
  };
  return NoticeBanner(
    kind: kind,
    title: title,
    message: detail,
    actions: [
      if (drop.terminal)
        const Button.secondary(
          label: 'Dismiss',
          intent: ActIntent(Files(DismissDrop())),
        )
      else
        const Button.secondary(
          label: 'Cancel',
          intent: ActIntent(Files(CancelDrop())),
        ),
    ],
  );
}

/// Puts its child by the pointer (the badge, on the side with room) or on it (the marker).
class _BesidePointer extends SingleChildLayoutDelegate {
  const _BesidePointer(this.pointer, {this.centered = false});

  final Offset pointer;
  final bool centered;

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) =>
      centered ? const BoxConstraints() : constraints.loosen().copyWith(
            maxWidth: math.min(AppSizes.dropBadge, constraints.maxWidth - 2 * Space.sm),
          );

  @override
  Offset getPositionForChild(Size size, Size child) {
    if (centered) return pointer - Offset(child.width, child.height) / 2;
    final right = pointer.dx + Space.lg;
    final below = pointer.dy + Space.lg;
    final x = right + child.width > size.width - Space.sm ? pointer.dx - Space.lg - child.width : right;
    final y = below + child.height > size.height - Space.sm ? pointer.dy - Space.lg - child.height : below;
    return Offset(
      x.clamp(Space.sm, math.max(Space.sm, size.width - child.width - Space.sm)),
      y.clamp(Space.sm, math.max(Space.sm, size.height - child.height - Space.sm)),
    );
  }

  @override
  bool shouldRelayout(_BesidePointer old) =>
      old.pointer != pointer || old.centered != centered;
}

/// The veil over the session while files are dragged over it. It takes no input.
class DropVeil extends StatelessWidget {
  const DropVeil({super.key, required this.veil});

  final DragVeil veil;

  @override
  Widget build(BuildContext context) {
    final c = context.colors;
    final text = veilText(veil);
    final card = NoticeBanner(
      kind: veil.mode == DragMode.blocked ? NoticeKind.attention : NoticeKind.info,
      title: text.title,
      message: text.detail,
    );
    if (veil.mode != DragMode.drop) {
      return IgnorePointer(
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: c.overlay,
            border: Border.all(color: c.accent, width: Stroke.bold),
          ),
          child: Center(
            child: Padding(
              padding: const EdgeInsets.all(Space.lg),
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: AppSizes.dropCard),
                child: card,
              ),
            ),
          ),
        ),
      );
    }
    // The pointer comes in physical pixels of the window.
    final pointer = Offset(veil.x, veil.y) / MediaQuery.devicePixelRatioOf(context);
    return IgnorePointer(
      child: Stack(
        children: [
          Positioned.fill(
            child: CustomSingleChildLayout(
              delegate: _BesidePointer(pointer, centered: true),
              child: DecoratedBox(
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  border: Border.all(color: c.accent, width: Stroke.bold),
                ),
                child: const SizedBox.square(dimension: AppSizes.dropMarker),
              ),
            ),
          ),
          Positioned.fill(
            child: CustomSingleChildLayout(
              delegate: _BesidePointer(pointer),
              child: card,
            ),
          ),
        ],
      ),
    );
  }
}
