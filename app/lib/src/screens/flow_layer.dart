import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_controller.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import '../pairing/relay_address.dart';
import 'home_pcs.dart';
import 'pairing/approval_view.dart';
import 'pairing/pair_confirm_view.dart';
import 'pairing/pair_enter_form.dart';
import 'pc_actions.dart';

/// The pairing flow (enter code, compare number) over the PC list, and the fallback for flows
/// that need a streaming session.
class FlowLayer extends StatefulWidget {
  const FlowLayer({super.key, required this.state, required this.flow});

  final AppState state;
  final Flow flow;

  @override
  State<FlowLayer> createState() => _FlowLayerState();
}

class _FlowLayerState extends State<FlowLayer> {
  /// Turning the phone swaps the pane around the step; the step moves over with what was typed, its
  /// focus and its scroll position.
  final _body = GlobalKey();

  AppState get state => widget.state;
  Flow get flow => widget.flow;

  /// The panel's title: what this step is, or why it cannot run. The number is only compared once
  /// it has arrived; until then the step is still connecting.
  String get _title => switch (flow) {
    PairEnter() => 'Add a PC',
    PairConfirm(outcome: Waiting(), number: 0) => 'Connecting',
    PairConfirm(outcome: Waiting()) => 'Compare the number',
    PairConfirm() => 'Add a PC',
    Approval(outcome: Waiting()) => 'Connecting',
    Approval(outcome: Denied() || TimedOut()) => 'Could not connect',
    Failed(:final error) => switch (error) {
      PcOffline() => 'PC not reachable',
      PcKeyChanged() => 'PC key changed',
      RelayUnreachable() ||
      NoFirstFrame() ||
      KeyLocked() ||
      NoHardwareDecoder() => 'Could not connect',
      OtherConnError() => 'Could not connect',
      EndedConnError() => 'Disconnected',
    },
    Refused() => 'Not admitted',
    _ => 'Not available yet',
  };

  /// The relay of the PC used last, as the form shows it.
  String _lastRelay(AppController controller) {
    final pc = lastUsedPc(
      state.pcs,
      connectedId: controller.lastConnectedPcId,
    );
    if (pc == null) return '';
    final origin = normaliseRelay(pc.relay).origin;
    return origin == null ? pc.relay : relayDisplay(origin);
  }

  /// The PC's name as Your PCs shows it; its ID when the list does not have it.
  String _pcName(String id) {
    for (final pc in state.pcs) {
      if (pc.id == id) return pc.name;
    }
    return id;
  }

  /// The step itself. The form is keyed so a new snapshot does not throw away what the person
  /// typed.
  Widget _step(AppController controller) => switch (flow) {
    final PairEnter enter => PairEnterForm(
      key: const ValueKey('pair-enter'),
      error: enter.error,
      errorKind: enter.errorKind,
      initialRelay: _lastRelay(controller),
    ),
    final PairConfirm confirm => PairConfirmView(confirm: confirm),
    final Approval approval
        when approval.outcome is Waiting ||
            approval.outcome is Denied ||
            approval.outcome is TimedOut =>
      ApprovalView(approval: approval, pcName: _pcName(approval.pcId)),
    final Failed failed => _FailedStep(
      error: failed.error,
      pcId: failed.pcId,
      pcName: _pcName(failed.pcId),
    ),
    final Refused refused => _RefusedStep(
      pcId: refused.pcId,
      pcName: _pcName(refused.pcId),
    ),
    _ => const _UnavailableStep(),
  };

  @override
  Widget build(BuildContext context) {
    final controller = AppScope.of(context).controller;
    void cancel() => controller.act(const CancelFlow());
    final step = _step(controller);
    return Focus(
      autofocus: true,
      onKeyEvent: (node, event) {
        if (event is KeyDownEvent &&
            event.logicalKey == LogicalKeyboardKey.escape) {
          cancel();
          return KeyEventResult.handled;
        }
        return KeyEventResult.ignored;
      },
      child: Stack(
        children: [
          Positioned.fill(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: () {},
              child: ColoredBox(color: context.colors.overlay),
            ),
          ),
          if (context.sizeClass.isCompact)
            Positioned.fill(
              child: _PhonePane(title: _title, body: _body, child: step),
            )
          else
            Positioned.fill(
              child: _DesktopPane(title: _title, body: _body, child: step),
            ),
        ],
      ),
    );
  }
}

/// Wider window: a centred 480 px panel on the scrim, scrolling when the content is taller than
/// the window.
class _DesktopPane extends StatelessWidget {
  const _DesktopPane({required this.title, required this.body, required this.child});

  final String title;
  final Key body;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final c = context.colors;
    return Center(
      child: ConstrainedBox(
        constraints: BoxConstraints(
          maxHeight:
              MediaQuery.sizeOf(context).height * AppSizes.flowPaneHeight,
        ),
        child: Container(
          width: Widths.sheet,
          decoration: BlockDecoration(
            color: c.bgElevated,
            borderRadius: Radii.panel,
            border: Border.all(color: c.border),
            boxShadow: c.shadowHover,
          ),
          child: SingleChildScrollView(
            key: body,
            padding: const EdgeInsets.all(Space.xl),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              mainAxisSize: MainAxisSize.min,
              children: [SectionHeader(title), const Gap(Space.lg), child],
            ),
          ),
        ),
      ),
    );
  }
}

/// Narrow window: the flow takes the whole screen, with a 44 px bar carrying the back arrow and
/// title.
class _PhonePane extends StatelessWidget {
  const _PhonePane({required this.title, required this.body, required this.child});

  final String title;
  final Key body;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final c = context.colors;
    return ColoredBox(
      color: c.bgPrimary,
      child: SafeArea(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ConstrainedBox(
              // At least the bar's height; taller when large system text needs it.
              constraints: const BoxConstraints(minHeight: Layout.topbarHeight),
              child: Row(
                children: [
                  const Gap(Space.xxs),
                  Button.icon(
                    Ico.chevronLeft,
                    semanticLabel: 'Back',
                    intent: const ActIntent(CancelFlow()),
                  ),
                  const Gap(Space.xxs),
                  Expanded(
                    child: Semantics(
                      header: true,
                      child: Text(
                        title,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: ts(context.type.h3, c.textPrimary),
                      ),
                    ),
                  ),
                  const Gap(Space.lg),
                ],
              ),
            ),
            Expanded(
              child: SingleChildScrollView(
                key: body,
                padding: const EdgeInsets.fromLTRB(
                  Layout.gutter,
                  Space.sm,
                  Layout.gutter,
                  Space.xl,
                ),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  mainAxisSize: MainAxisSize.min,
                  children: [child],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Connecting, key rotation and the approval outcomes the core never raises have no screen here
/// (only the mock does), so this only stands in for them.
class _UnavailableStep extends StatelessWidget {
  const _UnavailableStep();

  @override
  Widget build(BuildContext context) {
    final compact = context.sizeClass.isCompact;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        const NoticeBanner(
          kind: NoticeKind.attention,
          message:
              'This step needs streaming, which this version does not have.',
        ),
        if (!compact) ...[
          const Gap(Space.xl),
          const Button.secondary(
            label: 'Close',
            intent: ActIntent(CancelFlow()),
          ),
        ],
      ],
    );
  }
}

/// Asks to forget the PC and then opens the pairing form.
class _ForgetAndPairAgainIntent extends Intent {
  const _ForgetAndPairAgainIntent();
}

/// The PC no longer accepts this device (unpaired or removed there): the relay's refusal, naming
/// the PC, a way to pair again and a retry.
class _RefusedStep extends StatelessWidget {
  const _RefusedStep({required this.pcId, required this.pcName});

  final String pcId;
  final String pcName;

  @override
  Widget build(BuildContext context) {
    final compact = context.sizeClass.isCompact;
    return Actions(
      actions: {
        _ForgetAndPairAgainIntent: IntentAction<_ForgetAndPairAgainIntent>(
          (intent, context) => unawaited(
            forgetAndPairAgain(context, pcId: pcId, pcName: pcName),
          ),
        ),
      },
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          NoticeBanner(
            kind: NoticeKind.attention,
            message:
                '$pcName no longer accepts this device. If it was removed on '
                'the PC, pair again.',
          ),
          const Gap(Space.xl),
          const Button.primary(
            label: 'Pair again',
            expand: true,
            intent: _ForgetAndPairAgainIntent(),
          ),
          const Gap(Space.sm),
          Button.secondary(
            label: 'Retry',
            intent: ActIntent(Connect(pcId: pcId)),
          ),
          if (!compact) ...[
            const Gap(Space.sm),
            const Button.secondary(
              label: 'Back',
              semanticLabel: 'Back to PCs',
              intent: ActIntent(CancelFlow()),
            ),
          ],
        ],
      ),
    );
  }
}

/// A session that ended: what happened, with Retry where another connect can help.
class _FailedStep extends StatelessWidget {
  const _FailedStep({
    required this.error,
    required this.pcId,
    required this.pcName,
  });

  final ConnError error;
  final String pcId;
  final String pcName;

  /// What happened, said for the person; each outcome has its own, none says "not reachable"
  /// for another cause.
  String get _message => switch (error) {
    NoFirstFrame() => 'The PC let this device in but sent no video.',
    RelayUnreachable() =>
      'The relay could not be reached. Check the relay address and the network.',
    PcOffline() =>
      'The PC did not answer. Check that it is on and that BubblePlay is running there.',
    KeyLocked() => "This device's key is locked, so it cannot connect. Unlock it first.",
    NoHardwareDecoder(:final codec) =>
      "No hardware decoder for $codec. This computer's graphics adapter cannot decode the stream.",
    PcKeyChanged() =>
      '$pcName answered with a different key than before, so nothing was sent. If the PC was reinstalled, pair again.',
    OtherConnError(:final message) => message,
    EndedConnError(:final message) => message,
  };

  /// Another connect can help unless the PC's key changed, this PC cannot decode the stream or
  /// the key is locked.
  bool get _retryable =>
      error is! PcKeyChanged &&
      error is! NoHardwareDecoder &&
      error is! KeyLocked;

  @override
  Widget build(BuildContext context) {
    final compact = context.sizeClass.isCompact;
    final keyChanged = error is PcKeyChanged;
    return Actions(
      actions: {
        _ForgetAndPairAgainIntent: IntentAction<_ForgetAndPairAgainIntent>(
          (intent, context) => unawaited(
            forgetAndPairAgain(context, pcId: pcId, pcName: pcName),
          ),
        ),
      },
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          NoticeBanner(kind: NoticeKind.attention, message: _message),
          const Gap(Space.xl),
          if (keyChanged) ...[
            const Button.primary(
              label: 'Pair again',
              expand: true,
              intent: _ForgetAndPairAgainIntent(),
            ),
            if (!compact) const Gap(Space.sm),
          ] else if (_retryable) ...[
            const Button.primary(label: 'Retry', intent: ActIntent(Retry())),
            if (!compact) const Gap(Space.sm),
          ],
          if (!compact)
            const Button.secondary(
              label: 'Back',
              semanticLabel: 'Back to PCs',
              intent: ActIntent(CancelFlow()),
            ),
        ],
      ),
    );
  }
}
