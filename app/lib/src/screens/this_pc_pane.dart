import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../devices/devices_controller.dart';
import '../devices/devices_model.dart';
import '../pairing/pairing_link.dart';
import '../pairing/relay_address.dart';
import 'this_pc_devices.dart';
import 'this_pc_intents.dart';
import 'this_pc_pairing.dart';

export 'this_pc_devices.dart' show lastSeenText;
export 'this_pc_intents.dart';

/// "This PC": the host's name and relay state, its PC ID and relay, the button that lets another
/// device connect, and the devices allowed in. Everything comes from the host through
/// [DevicesController]; without a host it says so and offers nothing.
class ThisPcPane extends StatelessWidget {
  const ThisPcPane({super.key, required this.devices});

  final DevicesController? devices;

  @override
  Widget build(BuildContext context) {
    final devices = this.devices;
    if (devices == null) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const _Title(pill: StatusPill('Not connected')),
          const Gap(Space.sm),
          Text(
            'The BubblePlay host is not running on this PC, so other devices cannot connect to it.',
            style: ts(context.type.ui, context.colors.textSecondary),
          ),
        ],
      );
    }
    return _Live(devices: devices);
  }
}

class _Live extends StatefulWidget {
  const _Live({required this.devices});

  final DevicesController devices;

  @override
  State<_Live> createState() => _LiveState();
}

class _LiveState extends State<_Live> {
  /// A context below this state's `Actions`, so the dialog sees them.
  BuildContext? _inner;
  bool _dialogOpen = false;

  /// This PC cancelled the pairing itself; the host's "stopped" that follows is not news.
  bool _ignoreStopped = false;

  DevicesController get _devices => widget.devices;

  @override
  void initState() {
    super.initState();
    _devices.addListener(_onChange);
    // A pairing already in progress (started from the tray) shows its dialog once built.
    WidgetsBinding.instance.addPostFrameCallback((_) => _onChange());
  }

  @override
  void dispose() {
    _devices.removeListener(_onChange);
    super.dispose();
  }

  void _onChange() {
    if (!mounted) return;
    final state = _devices.state;
    if (_dialogOpen) {
      // The host went away under the dialog: nothing it shows is true any more.
      // A failed save ended the pairing, and its notice is on the page underneath.
      final saveFailed = state.saveFailed && state.pairing is PairingNone;
      if (!state.isConnected || saveFailed) Navigator.of(_inner!).maybePop();
      return;
    }
    final phase = state.pairing;
    if (phase is PairingNone) return;
    if (phase is PairingStopped && _ignoreStopped) {
      _ignoreStopped = false;
      _devices.dismiss();
      return;
    }
    unawaited(_openDialog());
  }

  Future<void> _openDialog() async {
    final inner = _inner;
    if (inner == null || !inner.mounted || _dialogOpen) return;
    _dialogOpen = true;
    await showModalPanel<void>(
      inner,
      (dialog) => PairingDialog(devices: _devices),
      width: Widths.content,
      shrink: true,
    );
    _dialogOpen = false;
    if (mounted) _closed();
  }

  /// The dialog is gone, by a button, Escape or a tap outside: end what it showed. A code still
  /// waiting is cancelled and a request still open is denied, so closing never leaves either
  /// hanging.
  void _closed() {
    switch (_devices.state.pairing) {
      case PairingNone():
        return;
      case PairingWaiting():
        _ignoreStopped = true;
        _devices.cancelPairing();
      case PairingRequest(:final id):
        _devices.deny(id);
      case _:
        break;
    }
    _devices.dismiss();
  }

  void _start() {
    _devices.startPairing();
    unawaited(_openDialog());
  }

  Future<void> _copyLink(BuildContext context) async {
    final phase = _devices.state.pairing;
    if (phase is! PairingWaiting) return;
    await Clipboard.setData(ClipboardData(text: phase.qrUri));
    if (!context.mounted) return;
    showToast(
      context,
      builder: (context, progress) =>
          const ToastCard(title: 'Link copied', icon: Ico.check),
    );
  }

  Future<void> _revoke(BuildContext context, PairedDevice device) async {
    final ok = await showConfirm(
      context,
      title: 'Revoke ${device.name}?',
      message:
          'Connecting again needs a new pairing.',
      body: DeviceIdRow(device.id),
      confirmLabel: 'Revoke',
      danger: true,
    );
    if (ok) _devices.revoke(device.id);
  }

  // Rebuilt with the controller, so the pairing button follows the relay state.
  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _devices,
    builder: (context, _) => _actions(),
  );

  Widget _actions() => Actions(
    actions: {
      DismissDevicesNoticeIntent: IntentAction<DismissDevicesNoticeIntent>(
        (intent, context) => _devices.dismiss(),
      ),
      StartDevicePairingIntent: IntentAction<StartDevicePairingIntent>(
        (intent, context) => _start(),
        enabled: (_) => _devices.state.relayOnline,
      ),
      CancelDevicePairingIntent: IntentAction<CancelDevicePairingIntent>(
        (intent, dialog) => Navigator.of(dialog).maybePop(),
      ),
      CopyPairingLinkIntent: IntentAction<CopyPairingLinkIntent>(
        (intent, context) => unawaited(_copyLink(context)),
      ),
      DenyPairRequestIntent: IntentAction<DenyPairRequestIntent>(
        (intent, dialog) => Navigator.of(dialog).maybePop(),
      ),
      AllowPairRequestIntent: IntentAction<AllowPairRequestIntent>((
        intent,
        context,
      ) {
        _devices.allow(intent.requestId);
      }),
      SetDeviceAskFirstIntent: IntentAction<SetDeviceAskFirstIntent>(
        (intent, context) => _devices.setAccess(intent.deviceId, ask: intent.ask),
      ),
      RevokeDeviceIntent: IntentAction<RevokeDeviceIntent>((intent, context) {
        for (final device in _devices.state.devices) {
          if (device.id == intent.deviceId) {
            unawaited(_revoke(context, device));
            return;
          }
        }
      }),
    },
    child: Builder(
      builder: (inner) {
        _inner = inner;
        return _Body(devices: _devices);
      },
    ),
  );
}

class _Body extends StatelessWidget {
  const _Body({required this.devices});

  final DevicesController devices;

  @override
  Widget build(BuildContext context) {
    final state = devices.state;
    final pcId = state.pcId;
    final relay = state.relayOrigin;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Title(
          name: state.pcName,
          pill: state.isConnected
              ? StatusPill(
                  state.relayOnline ? 'Relay online' : 'Relay offline',
                  kind: state.relayOnline
                      ? StatusKind.online
                      : StatusKind.attention,
                )
              : const StatusPill('Not connected', kind: StatusKind.offline),
        ),
        const Gap(Space.lg),
        if (state.connection case LinkDisconnected(:final reason))
          _NotConnected(reason: reason)
        else if (state.connection is LinkConnecting)
          const _Connecting()
        else ...[
          if (pcId != null) CopyRow('PC ID', formatCode(pcId, pcIdGroups)),
          if (relay != null) CopyRow('Relay', relayDisplay(relay)),
          const Gap(Space.lg),
          if (state.saveFailed) ...[
            const NoticeBanner(
              kind: NoticeKind.danger,
              title: 'Could not save the device list',
              message: 'Nothing changed. Try again.',
              intent: DismissDevicesNoticeIntent(),
            ),
            const Gap(Space.lg),
          ],
          if (!state.relayOnline) ...[
            const RelayOfflineNotice(),
            const Gap(Space.md),
          ],
          const Button.secondary(
            key: ValueKey('this-pc.let-connect'),
            label: 'Pair',
            semanticLabel: 'Pair a device',
            icon: Ico.qrCode,
            expand: true,
            intent: StartDevicePairingIntent(),
          ),
          const Gap(Space.xl),
          const HLine(),
          const Gap(Space.xl),
          DeviceList(devices: devices, state: state),
        ],
      ],
    );
  }
}

/// "This PC", the host's name and its relay state.
class _Title extends StatelessWidget {
  const _Title({this.name, required this.pill});

  /// The PC's own name, when the host has told it; the label above says This PC.
  final String? name;
  final Widget pill;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      const SectionLabel('This PC', icon: Ico.server),
      const Gap(Space.sm),
      Wrap(
        spacing: Space.md,
        runSpacing: Space.xs,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          if (name case final name?)
            Text(
              name,
              style: tsDisplay(
                context.type.h1,
                context.colors.textPrimary,
                weight: Weight.displayStrong,
              ),
            ),
          pill,
        ],
      ),
    ],
  );
}

class _Connecting extends StatelessWidget {
  const _Connecting();

  @override
  Widget build(BuildContext context) => Row(
    children: [
      const Spinner(),
      const Gap(Space.md),
      Text(
        'Connecting to the BubblePlay host',
        style: ts(context.type.ui, context.colors.textSecondary),
      ),
    ],
  );
}

/// The host cannot be reached. Pairing and revoking are not offered.
class _NotConnected extends StatelessWidget {
  const _NotConnected({required this.reason});

  final DisconnectReason reason;

  @override
  Widget build(BuildContext context) {
    final (kind, title, message) = switch (reason) {
      DisconnectReason.hostNotRunning => (
        NoticeKind.attention,
        'BubblePlay host is not running',
        'Start the BubblePlay host on this PC to let devices connect. '
            'This page connects by itself once it runs.',
      ),
      DisconnectReason.notTrusted => (
        NoticeKind.danger,
        'Host not trusted',
        'The program answering is not run by this Windows user, so the app did not connect. '
            'Restart BubblePlay while signed in as the user running this app.',
      ),
      DisconnectReason.protocol => (
        NoticeKind.attention,
        'Host sent something unreadable',
        'The connection to the BubblePlay host was closed. Retrying. '
            'If this keeps happening, update the app and the host to the same version.',
      ),
      DisconnectReason.io => (
        NoticeKind.attention,
        'Connection to the host lost',
        'The link to the BubblePlay host broke. Retrying. Paired devices are not affected.',
      ),
      DisconnectReason.unsupported => (
        NoticeKind.danger,
        'Host version not supported',
        'This app and the BubblePlay host use different versions of the devices connection. '
            'Update both to the same version.',
      ),
    };
    return NoticeBanner(kind: kind, title: title, message: message);
  }
}
