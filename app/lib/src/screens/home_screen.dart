import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import '../devices/devices_controller.dart';
import 'pc_actions.dart';
import 'settings_screen.dart';
import 'this_pc_detail.dart';

/// Selects a PC in the list, to show its details beside it.
class SelectPcIntent extends ValueIntent {
  const SelectPcIntent(this.pcId);

  final String pcId;

  @override
  List<Object?> get props => [pcId];
}

/// Selects the pinned "This PC" row: its details beside the list, or a pushed page when narrow.
class SelectThisPcIntent extends Intent {
  const SelectThisPcIntent();
}

/// Opens a PC's actions (connect, rename, forget) from its row in a narrow window.
class ShowPcActionsIntent extends ValueIntent {
  const ShowPcActionsIntent(this.pcId);

  final String pcId;

  @override
  List<Object?> get props => [pcId];
}

/// Opens the Settings panel.
class OpenSettingsIntent extends Intent {
  const OpenSettingsIntent();
}

/// Your PCs, with "This PC" pinned above them on Windows. An expanded window shows the list beside
/// the selected PC's details; a narrower one (a phone, a small window) shows the list alone and
/// opens a PC's actions from its row.
class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key, required this.state});

  final AppState state;

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends State<HomeScreen> {
  String? _selectedId;
  bool _thisPcSelected = false;
  StreamSubscription<void>? _shows;

  bool _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_started) return;
    _started = true;
    final env = AppScope.of(context);
    final devices = env.devices;
    if (devices == null) return;
    // A `show` from the host (the tray's Devices item) or --section=this-pc picks This PC.
    _thisPcSelected = env.initialSection == 'this-pc' || devices.showPending;
    devices.consumeShow();
    _shows = devices.shows.listen((_) {
      devices.consumeShow();
      if (mounted) setState(() => _thisPcSelected = true);
    });
  }

  @override
  void dispose() {
    _shows?.cancel();
    super.dispose();
  }

  RemotePc? get _selected {
    final pcs = widget.state.pcs;
    for (final pc in pcs) {
      if (pc.id == _selectedId) return pc;
    }
    return pcs.isEmpty ? null : pcs.first;
  }

  @override
  Widget build(BuildContext context) {
    final env = AppScope.of(context);
    // The list beside the details needs an expanded window. A narrower one shows the list alone
    // and opens a PC's actions or This PC from its row.
    final compact = !context.sizeClass.atLeast(SizeClass.expanded);
    final list = _PcList(
      state: widget.state,
      showThisPc: env.isWindows,
      devices: env.devices,
      thisPcSelected: _thisPcSelected,
      selectedId: _thisPcSelected ? null : _selected?.id,
      compact: compact,
    );
    final Widget body;
    if (compact) {
      body = SafeArea(child: list);
    } else {
      final selected = _selected;
      body = Row(
        children: [
          Expanded(child: list),
          const VLine(height: double.infinity),
          SizedBox(
            width: AppSizes.detailPane,
            child: _thisPcSelected && env.devices != null
                ? ThisPcDetail(devices: env.devices!)
                : selected == null
                ? const SizedBox.shrink()
                : PcDetail(key: ValueKey(selected.id), pc: selected),
          ),
        ],
      );
    }
    return Actions(
      actions: {
        SelectPcIntent: IntentAction<SelectPcIntent>(
          (intent, context) => setState(() {
            _selectedId = intent.pcId;
            _thisPcSelected = false;
          }),
        ),
        SelectThisPcIntent: IntentAction<SelectThisPcIntent>((intent, context) {
          final devices = env.devices;
          if (compact && devices != null) {
            // Narrow window: the detail is a pushed page, like a PC's actions.
            pushScreen<void>(
              context,
              (_) => ScreenScaffold(
                title: 'This PC',
                body: ThisPcDetail(devices: devices),
              ),
            );
            return;
          }
          setState(() => _thisPcSelected = true);
        }),
        ShowPcActionsIntent: IntentAction<ShowPcActionsIntent>((
          intent,
          context,
        ) {
          for (final pc in widget.state.pcs) {
            if (pc.id == intent.pcId) {
              showPcActions(context, pc);
              return;
            }
          }
        }),
        OpenSettingsIntent: IntentAction<OpenSettingsIntent>(
          (intent, context) => openSettings(context, widget.state),
        ),
      },
      child: body,
    );
  }
}

class _PcList extends StatelessWidget {
  const _PcList({
    required this.state,
    required this.showThisPc,
    required this.devices,
    required this.thisPcSelected,
    required this.selectedId,
    required this.compact,
  });

  final AppState state;
  final bool showThisPc;
  final DevicesController? devices;
  final bool thisPcSelected;
  final String? selectedId;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final pcs = state.pcs;
    final pad = compact ? Layout.gutter : Space.xxl;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(
          child: ListView(
            padding: EdgeInsets.fromLTRB(
              pad,
              compact ? Space.lg : Space.xl,
              pad,
              Space.lg,
            ),
            children: [
              if (showThisPc) ...[
                const SectionLabel('This PC', icon: Ico.monitorPlay),
                const Gap(Space.sm),
                ThisPcRow(
                  host: state.host,
                  devices: devices,
                  selected: thisPcSelected,
                ),
                const Gap(Space.lg),
                const HLine(),
                const Gap(Space.xl),
              ],
              SectionHeader(
                'Your PCs',
                subtitle: "Other PCs paired with this device's key.",
                trailing: compact
                    ? null
                    : IntrinsicWidth(
                        child: const SecondaryButton(
                          key: ValueKey('home-pair'),
                          label: 'Pair a new PC',
                          icon: Ico.plus,
                          size: ControlSize.lg,
                          intent: ActIntent(StartPairing()),
                        ),
                      ),
              ),
              const Gap(Space.md),
              if (pcs.isEmpty)
                EmptyState(
                  icon: Ico.monitor,
                  title: 'No PCs yet',
                  message: 'Pair a PC to stream from it.',
                  action: const PrimaryButton(
                    key: ValueKey('home-pair-empty'),
                    label: 'Pair a PC',
                    intent: ActIntent(StartPairing()),
                  ),
                )
              else
                for (final pc in pcs)
                  PcRow(
                    key: ValueKey(pc.id),
                    pc: pc,
                    selected: pc.id == selectedId,
                    compact: compact,
                  ),
            ],
          ),
        ),
        const HLine(),
        _DeviceFooter(state: state, compact: compact),
      ],
    );
  }
}

/// The pinned "This PC" row. Hosting itself is not in this version, so without a host it says
/// so; with one it shows the host's name and run state.
class ThisPcRow extends StatelessWidget {
  const ThisPcRow({
    super.key,
    required this.host,
    this.devices,
    this.selected = false,
  });

  final HostStatus? host;

  /// The host's Devices pipe; when set the row reflects it and opens the Devices detail.
  final DevicesController? devices;
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final devices = this.devices;
    if (devices != null) {
      return ListenableBuilder(
        listenable: devices,
        builder: (context, _) {
          final state = devices.state;
          final (label, kind) = switch (state.connection) {
            LinkConnecting() => ('Connecting', StatusKind.attention),
            LinkDisconnected() => ('Not connected', StatusKind.offline),
            LinkConnected() =>
              state.relayOnline
                  ? ('Relay online', StatusKind.online)
                  : ('Relay offline', StatusKind.attention),
          };
          final count = state.devices.length;
          return DeviceRow(
            icon: Ico.server,
            title: state.pcName ?? 'This PC',
            status: StatusPill(label, kind: kind),
            meta: [
              if (state.isConnected)
                count == 1 ? '1 paired device' : '$count paired devices',
            ],
            selected: selected,
            intent: const SelectThisPcIntent(),
          );
        },
      );
    }
    final host = this.host;
    if (host == null) {
      return const DeviceRow(
        icon: Ico.server,
        title: 'Hosting',
        status: StatusPill('Not connected'),
      );
    }
    final (label, kind) = switch (host.run) {
      HostStarting() => ('Starting', StatusKind.attention),
      HostRunning() => ('Hosting', StatusKind.online),
      HostRestarting() => ('Restarting', StatusKind.attention),
      HostStopped() => ('Stopped', StatusKind.offline),
      HostNotConfigured() => ('Not set up', StatusKind.neutral),
    };
    final viewer = host.viewer;
    return DeviceRow(
      icon: Ico.server,
      title: host.pcName,
      status: StatusPill(label, kind: kind),
      meta: [if (viewer != null) '${viewer.name} connected'],
    );
  }
}

/// One of Your PCs.
class PcRow extends StatelessWidget {
  const PcRow({
    super.key,
    required this.pc,
    required this.selected,
    required this.compact,
  });

  final RemotePc pc;
  final bool selected;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final connect = ActIntent(Connect(pcId: pc.id));
    return DeviceRow(
      icon: pc.kind == PcKind.laptop ? Ico.laptop : Ico.monitor,
      title: pc.name,
      status: pcStatusPill(pc),
      id: pc.id,
      meta: [pcLastText(pc)],
      selected: selected && !compact,
      intent: compact ? connect : SelectPcIntent(pc.id),
      trailing: compact
          ? IconBtn(
              Ico.more,
              size: ControlSize.xl,
              semanticLabel: 'Actions for ${pc.name}',
              intent: ShowPcActionsIntent(pc.id),
            )
          : (selected
                ? PrimaryButton(
                    key: ValueKey('connect-${pc.id}'),
                    label: 'Connect',
                    size: ControlSize.md,
                    icon: Ico.monitorPlay,
                    intent: connect,
                  )
                : SecondaryButton(
                    key: ValueKey('connect-${pc.id}'),
                    label: 'Connect',
                    size: ControlSize.md,
                    intent: connect,
                  )),
    );
  }
}

class _DeviceFooter extends StatelessWidget {
  const _DeviceFooter({required this.state, required this.compact});

  final AppState state;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final id = state.thisDevice.id;
    final label = Text(
      'This device',
      style: ts(context.type.uiSmall, context.colors.textSecondary),
    );
    final pad = compact ? Layout.gutter : Space.xxl;
    if (!compact) {
      final thisDevice = Row(
        children: [
          label,
          const Gap(Space.sm),
          Flexible(child: CopyableText(id)),
        ],
      );
      return Padding(
        padding: EdgeInsets.symmetric(horizontal: pad, vertical: Space.md),
        child: Row(
          children: [
            Expanded(child: thisDevice),
            const TextBtn(
              'Settings',
              icon: Ico.settings,
              intent: OpenSettingsIntent(),
            ),
          ],
        ),
      );
    }
    return Padding(
      padding: EdgeInsets.fromLTRB(pad, Space.md, pad, Space.lg),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // The ID goes under the label when a narrow phone or large text leaves no room beside it.
          InlineOrStacked(
            main: label,
            trailing: CopyableText(id),
            gap: Space.sm,
          ),
          const Gap(Space.md),
          const SecondaryButton(
            label: 'Settings',
            intent: OpenSettingsIntent(),
          ),
          const Gap(Space.sm),
          const PrimaryButton(
            key: ValueKey('home-pair-side'),
            label: 'Pair a PC',
            expand: true,
            intent: ActIntent(StartPairing()),
          ),
        ],
      ),
    );
  }
}
