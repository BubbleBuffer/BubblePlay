import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../devices/devices_controller.dart';
import 'this_pc_intents.dart';

/// The paired devices of This PC, each with its last-seen time and a Revoke control.
class DeviceList extends StatelessWidget {
  const DeviceList({super.key, required this.devices, required this.state});

  final DevicesController devices;
  final DevicesState state;

  @override
  Widget build(BuildContext context) {
    final c = context.colors;
    final list = state.devices;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SectionHeader('Allowed devices', large: false),
        const Gap(Space.sm),
        if (list.isEmpty)
          Text(
            'No devices yet',
            style: ts(context.type.ui, c.textSecondary, weight: Weight.regular),
          )
        else
          for (final device in list)
            DeviceRow(
              key: ValueKey(device.id),
              icon: Ico.userCheck,
              title: device.name,
              id: device.id,
              status: _status(
                connected: device.connected,
                isNew: device.id == state.newDeviceId,
              ),
              meta: [
                if (!device.connected)
                  lastSeenText(device.lastSeen, devices.now),
              ],
              trailing: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    'Ask first',
                    style: ts(context.type.ui, c.textSecondary, weight: Weight.regular),
                  ),
                  const Gap(Space.sm),
                  Toggle(
                    key: ValueKey('this-pc.ask-first.${device.id}'),
                    value: device.askFirst,
                    semanticLabel: 'Ask first for ${device.name}, ${device.id}',
                    intent: (ask) => SetDeviceAskFirstIntent(device.id, ask),
                  ),
                  const Gap(Space.lg),
                  Button.danger(
                    key: ValueKey('this-pc.revoke.${device.id}'),
                    label: 'Revoke',
                    size: ControlSize.md,
                    intent: RevokeDeviceIntent(device.id),
                  ),
                ],
              ),
            ),
      ],
    );
  }
}

/// The pills after a device's name; null when there is nothing to say.
Widget? _status({required bool connected, required bool isNew}) =>
    switch ((connected, isNew)) {
      (false, false) => null,
      (true, false) => const StatusPill('Connected', kind: StatusKind.online),
      (false, true) => const StatusPill('New', kind: StatusKind.positive),
      (true, true) => const Wrap(
        spacing: Space.sm,
        runSpacing: Space.xxs,
        children: [
          StatusPill('New', kind: StatusKind.positive),
          StatusPill('Connected', kind: StatusKind.online),
        ],
      ),
    };

/// "Last seen 5 min ago", "Last seen 12 Oct", or "Never seen".
String lastSeenText(DateTime? seen, DateTime now) {
  if (seen == null) return 'Never seen';
  final ago = now.difference(seen);
  if (ago.inMinutes < 1) return 'Last seen just now';
  if (ago.inMinutes < 60) return 'Last seen ${ago.inMinutes} min ago';
  if (ago.inHours < 24) return 'Last seen ${ago.inHours} h ago';
  if (ago.inDays < 7) return 'Last seen ${ago.inDays} d ago';
  const months = [
    'Jan',
    'Feb',
    'Mar',
    'Apr',
    'May',
    'Jun',
    'Jul',
    'Aug',
    'Sep',
    'Oct',
    'Nov',
    'Dec',
  ];
  final local = seen.toLocal();
  return 'Last seen ${local.day} ${months[local.month - 1]}';
}
