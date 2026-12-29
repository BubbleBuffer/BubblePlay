import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import '../update/update_channel.dart';
import 'home_pcs.dart';
import 'pc_actions.dart';
import 'settings_screen.dart';
import 'this_pc_pane.dart';

export 'home_pcs.dart' show ShowPcActionsIntent;

/// Opens the Settings panel.
class OpenSettingsIntent extends Intent {
  const OpenSettingsIntent();
}

/// Installs the downloaded update: the tray starts the installer, which asks for administrator rights.
class ApplyUpdateIntent extends Intent {
  const ApplyUpdateIntent();
}

/// The main screen, two roles side by side: connect out to another PC (left) and let a device in
/// to this one (right, Windows only). A window narrower than [SizeClass.expanded] stacks the two
/// in one column; Android has only the first, with Settings in its title row where Windows has a
/// footer.
class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key, required this.state});

  final AppState state;

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

class _HomeScreenState extends State<HomeScreen> {
  final _thisPc = GlobalKey();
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
    // A `show` from the host (the tray's Devices item) or --section=this-pc brings This PC into
    // view; beside the PC list it always is, in a stacked window it may need a scroll.
    if (env.initialSection == 'this-pc' || devices.showPending) _showThisPc();
    devices.consumeShow();
    _shows = devices.shows.listen((_) {
      devices.consumeShow();
      _showThisPc();
    });
  }

  @override
  void dispose() {
    _shows?.cancel();
    super.dispose();
  }

  void _showThisPc() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final target = _thisPc.currentContext;
      if (mounted && target != null) {
        Scrollable.ensureVisible(target, duration: Motion.of(context).standard);
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final env = AppScope.of(context);
    // The panes side by side need an expanded window; a narrower one stacks them.
    final compact = !context.sizeClass.atLeast(SizeClass.expanded);
    final pad = compact ? Layout.gutter : Space.xxl;
    // Android has no footer: the list ends at the screen's edge, clear of the system bar.
    final phone = !env.isWindows;
    final bottom = Space.lg + (phone ? MediaQuery.paddingOf(context).bottom : 0);
    final connect = ConnectPane(
      pcs: widget.state.pcs,
      lastUsed: lastUsedPc(
        widget.state.pcs,
        connectedId: env.controller.lastConnectedPcId,
      ),
      compact: compact,
      settings: phone
          ? const Button.icon(
              Ico.settings,
              key: ValueKey('home.settings'),
              semanticLabel: 'Settings',
              intent: OpenSettingsIntent(),
            )
          : null,
    );
    final thisPc = env.isWindows
        ? Padding(
            // Inside the key, so bringing the pane into view keeps the space above it.
            key: _thisPc,
            padding: const EdgeInsets.only(top: Space.xl),
            child: ThisPcPane(devices: env.devices),
          )
        : null;
    final Widget body;
    if (compact) {
      body = ListView(
        padding: EdgeInsets.fromLTRB(pad, Space.lg, pad, bottom),
        children: [
          connect,
          if (thisPc != null) ...[
            const Gap(Space.lg),
            const HLine(),
            thisPc,
          ],
        ],
      );
    } else {
      body = Row(
        children: [
          Expanded(
            child: ListView(
              padding: EdgeInsets.fromLTRB(pad, Space.xl, pad, bottom),
              children: [
                Align(
                  alignment: Alignment.topLeft,
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(
                      maxWidth: AppSizes.connectPane,
                    ),
                    child: connect,
                  ),
                ),
              ],
            ),
          ),
          if (thisPc != null) ...[
            const VLine(height: double.infinity),
            SizedBox(
              width: AppSizes.thisPcPane,
              child: ColoredBox(
                color: context.colors.bgSecondary,
                child: ListView(
                  primary: false,
                  padding: const EdgeInsets.fromLTRB(
                    Space.xl,
                    0,
                    Space.xl,
                    Space.lg,
                  ),
                  children: [thisPc],
                ),
              ),
            ),
          ],
        ],
      );
    }
    return Actions(
      actions: {
        ShowPcActionsIntent: IntentAction<ShowPcActionsIntent>((
          intent,
          context,
        ) {
          for (final pc in widget.state.pcs) {
            if (pc.id == intent.pcId) {
              // Where a touch window opens a sheet, a pointer window opens a popover.
              if (context.sizeClass.isCompact) {
                showPcActions(context, pc);
              } else {
                showPcMenu(context, pc);
              }
              return;
            }
          }
        }),
        PairPcAgainIntent: IntentAction<PairPcAgainIntent>((intent, context) {
          for (final pc in widget.state.pcs) {
            if (pc.id != intent.pcId) continue;
            unawaited(
              forgetAndPairAgain(context, pcId: pc.id, pcName: pc.name),
            );
            return;
          }
        }),
        OpenSettingsIntent: IntentAction<OpenSettingsIntent>(
          (intent, context) => openSettings(context, widget.state),
        ),
        ApplyUpdateIntent: IntentAction<ApplyUpdateIntent>(
          (intent, context) => AppScope.of(context).updates?.apply(),
          enabled: (intent) => AppScope.of(context).updates != null,
        ),
      },
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(child: SafeArea(bottom: false, child: body)),
          if (!phone) ...[const HLine(), const _Footer()],
        ],
      ),
    );
  }
}

class _Footer extends StatelessWidget {
  const _Footer();

  @override
  Widget build(BuildContext context) {
    final compact = !context.sizeClass.atLeast(SizeClass.expanded);
    final pad = compact ? Layout.gutter : Space.xxl;
    final updates = AppScope.of(context).updates;
    return SafeArea(
      top: false,
      child: Padding(
        padding: EdgeInsets.symmetric(horizontal: pad, vertical: Space.md),
        // Settings sits at the left edge; "Update" appears beside it when the tray has a verified update.
        child: Row(
          children: [
            const IntrinsicWidth(
              child: Button.quiet(
                label: 'Settings',
                key: ValueKey('home.settings'),
                icon: Ico.settings,
                intent: OpenSettingsIntent(),
              ),
            ),
            if (updates != null)
              ValueListenableBuilder<UpdateState>(
                valueListenable: updates.state,
                builder: (context, update, _) => update.offered
                    ? const Padding(
                        padding: EdgeInsets.only(left: Space.lg),
                        child: IntrinsicWidth(
                          child: Button.quiet(
                            label: 'Update',
                            semanticLabel: 'Update ready',
                            key: ValueKey('home.update'),
                            icon: Ico.download,
                            intent: ApplyUpdateIntent(),
                          ),
                        ),
                      )
                    : const SizedBox.shrink(),
              ),
            const Spacer(),
          ],
        ),
      ),
    );
  }
}
