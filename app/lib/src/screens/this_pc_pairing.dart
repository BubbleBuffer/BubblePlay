import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;
import 'package:qr/qr.dart';

import '../devices/devices_controller.dart';
import '../pairing/relay_address.dart';
import '../pairing/pairing_link.dart';
import 'this_pc_intents.dart';

/// The dialog "Let a device connect" opens: the one-time code, the PC ID and relay to type by
/// hand, and a QR code and a link that carry all three; then the request to allow or deny, and
/// how the pairing ended. It follows [DevicesController]'s pairing phase.
class PairingDialog extends StatelessWidget {
  const PairingDialog({super.key, required this.devices});

  final DevicesController devices;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: devices,
    builder: (context, _) {
      final state = devices.state;
      final (title, body) = switch (state.pairing) {
        PairingNone() => ('Let a device connect', const _Starting()),
        final PairingWaiting waiting => (
          'Let a device connect',
          _Waiting(devices: devices, waiting: waiting),
        ),
        final PairingRequest request => (
          '${request.name} wants to pair',
          _Request(request: request),
        ),
        PairingDone(:final name) => (
          'Paired with $name',
          const _Ended(
            kind: NoticeKind.success,
            message: 'It can now connect to this PC and is in the list.',
            label: 'Done',
            primary: true,
            relayOnline: true,
          ),
        ),
        PairingDenied() => (
          'Pairing denied',
          _Ended(
            relayOnline: state.relayOnline,
            kind: NoticeKind.info,
            message: 'You denied the request. The device was not added.',
          ),
        ),
        PairingFailed() => (
          'Pairing failed',
          _Ended(
            relayOnline: state.relayOnline,
            kind: NoticeKind.danger,
            message:
                'Pairing did not complete and no device was added. Start again for a new code.',
          ),
        ),
        PairingExpired() => (
          'Code expired',
          _Ended(
            relayOnline: state.relayOnline,
            kind: NoticeKind.attention,
            message: 'No device paired in time. Start again for a new code.',
          ),
        ),
        PairingStopped() => (
          'Pairing stopped',
          _Ended(
            relayOnline: state.relayOnline,
            kind: NoticeKind.info,
            message: 'Pairing was stopped on this PC. No device was added.',
          ),
        ),
      };
      return SingleChildScrollView(
        primary: false,
        padding: const EdgeInsets.all(Space.xl),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SectionHeader(title, large: false),
            const Gap(Space.lg),
            body,
          ],
        ),
      );
    },
  );
}

class _Starting extends StatelessWidget {
  const _Starting();

  @override
  Widget build(BuildContext context) => Row(
    children: [
      const Spinner(),
      const Gap(Space.md),
      Text(
        'Getting a code',
        style: ts(context.type.ui, context.colors.textSecondary),
      ),
    ],
  );
}

/// The code, and everything that carries it to the other device.
class _Waiting extends StatelessWidget {
  const _Waiting({required this.devices, required this.waiting});

  final DevicesController devices;
  final PairingWaiting waiting;

  @override
  Widget build(BuildContext context) {
    final state = devices.state;
    final relay = state.relayOrigin;
    final details = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CopyRow('PC ID', formatCode(waiting.pcId, pcIdGroups)),
        if (relay != null) CopyRow('Relay', relayDisplay(relay)),
        const Gap(Space.lg),
        OneTimeCode(waiting.codeDisplay, groups: codeGroups, label: 'One-time code'),
        const Gap(Space.lg),
        Countdown(devices: devices),
        const Gap(Space.lg),
        const Wrap(
          spacing: Space.sm,
          runSpacing: Space.sm,
          children: [
            Button.primary(
              key: ValueKey('this-pc.copy-link'),
              label: 'Copy link',
              icon: Ico.link,
              intent: CopyPairingLinkIntent(),
            ),
            Button.secondary(
              key: ValueKey('this-pc.cancel-pairing'),
              label: 'Cancel pairing',
              intent: CancelDevicePairingIntent(),
            ),
          ],
        ),
      ],
    );
    final qr = QrFrame(
      size: Sizes.qr,
      child: CustomPaint(painter: QrPainter(waiting.qrUri, QrFrame.ink)),
    );
    if (context.sizeClass.isCompact) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [details, const Gap(Space.xl), Center(child: qr)],
      );
    }
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(child: details),
        const Gap(Space.xl),
        qr,
      ],
    );
  }
}

/// A pairing request: the device's ID, the number to compare, Deny first and Allow as the accent action.
class _Request extends StatelessWidget {
  const _Request({required this.request});

  final PairingRequest request;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      DeviceIdRow(request.id),
      const Gap(Space.md),
      ComparisonNumber(
        request.sasDisplay,
        label: 'Comparison number',
        caption: 'Allow only if ${request.name} shows the same number.',
      ),
      const Gap(Space.lg),
      // Deny comes first (and takes focus first): the safe answer is the one nearest to hand.
      Row(
        children: [
          Expanded(
            child: Button.danger(
              key: const ValueKey('this-pc.deny'),
              label: 'Deny',
              intent: DenyPairRequestIntent(request.id),
            ),
          ),
          const Gap(Space.sm),
          Expanded(
            child: Button.primary(
              key: const ValueKey('this-pc.allow'),
              label: 'Allow',
              icon: Ico.check,
              intent: AllowPairRequestIntent(request.id),
            ),
          ),
        ],
      ),
    ],
  );
}

/// How an ended pairing reads, with Close (or Done) to leave and Try again to start over.
class _Ended extends StatelessWidget {
  const _Ended({
    required this.kind,
    required this.message,
    required this.relayOnline,
    this.label = 'Close',
    this.primary = false,
  });

  final NoticeKind kind;
  final String message;

  /// Without the relay a new attempt is not possible, and the dialog says why.
  final bool relayOnline;
  final String label;
  final bool primary;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      NoticeBanner(kind: kind, message: message),
      if (!relayOnline) ...[
        const Gap(Space.md),
        const RelayOfflineNotice(),
      ],
      const Gap(Space.lg),
      if (primary)
        Button.primary(
          key: const ValueKey('this-pc.close-pairing'),
          label: label,
          expand: true,
          intent: const DismissIntent(),
        )
      else
        Row(
          children: [
            Expanded(
              child: Button.secondary(
                key: const ValueKey('this-pc.close-pairing'),
                label: label,
                intent: const DismissIntent(),
              ),
            ),
            const Gap(Space.sm),
            Expanded(
              // A const button in a dialog does not hear the Action's enabled state change, so a
              // new key builds it again when the relay goes or comes back.
              child: KeyedSubtree(
                key: ValueKey(relayOnline),
                child: const Button.primary(
                  key: ValueKey('this-pc.pair-again'),
                  label: 'Try again',
                  intent: StartDevicePairingIntent(),
                ),
              ),
            ),
          ],
        ),
    ],
  );
}

/// A device's ID, in the text form the PC's ask-first popup shows.
class DeviceIdRow extends StatelessWidget {
  const DeviceIdRow(this.id, {super.key});

  final String id;

  @override
  Widget build(BuildContext context) => KeyValueRow('Device ID', id, mono: true);
}

/// Why no pairing can start.
class RelayOfflineNotice extends StatelessWidget {
  const RelayOfflineNotice({super.key});

  @override
  Widget build(BuildContext context) => const NoticeBanner(
    kind: NoticeKind.attention,
    message: 'Pairing needs the relay, which is offline.',
    compact: true,
  );
}

/// A label with a value you can copy, in the column widths of a key-value row.
class CopyRow extends StatelessWidget {
  const CopyRow(this.label, this.value, {super.key});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(vertical: Space.xxs),
    child: Row(
      children: [
        SizedBox(
          width: Sizes.labelColumn,
          child: Text(
            label,
            style: ts(
              context.type.ui,
              context.colors.textTertiary,
              weight: Weight.regular,
            ),
          ),
        ),
        Flexible(child: CopyableText(value)),
      ],
    ),
  );
}

/// "Expires in 4:32", redrawn each second from the controller's clock.
class Countdown extends StatefulWidget {
  const Countdown({super.key, required this.devices});

  final DevicesController devices;

  @override
  State<Countdown> createState() => _CountdownState();
}

class _CountdownState extends State<Countdown> {
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _timer = Timer.periodic(const Duration(seconds: 1), (_) => setState(() {}));
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final left = widget.devices.remaining ?? Duration.zero;
    final minutes = left.inMinutes;
    final seconds = (left.inSeconds % 60).toString().padLeft(2, '0');
    return Row(
      children: [
        Icon20(
          Ico.clock,
          size: IconSize.sm,
          color: context.colors.iconSecondary,
        ),
        const Gap(Space.xs),
        Text(
          left == Duration.zero ? 'Code expired' : 'Expires in $minutes:$seconds',
          style: ts(context.type.ui, context.colors.textSecondary),
        ),
      ],
    );
  }
}

/// Draws a QR code's dark modules in [ink] over the frame's paper. [data] is the pairing link.
class QrPainter extends CustomPainter {
  QrPainter(this.data, this.ink);

  final String data;
  final Color ink;

  @override
  void paint(Canvas canvas, Size size) {
    final image = QrImage(
      QrCode.fromData(data: data, errorCorrectLevel: QrErrorCorrectLevel.M),
    );
    final count = image.moduleCount;
    final cell = size.shortestSide / count;
    final paint = Paint()..color = ink;
    for (var row = 0; row < count; row++) {
      for (var col = 0; col < count; col++) {
        if (image.isDark(row, col)) {
          canvas.drawRect(
            Rect.fromLTWH(col * cell, row * cell, cell + .5, cell + .5),
            paint,
          );
        }
      }
    }
  }

  @override
  bool shouldRepaint(QrPainter old) => old.data != data || old.ink != ink;
}
