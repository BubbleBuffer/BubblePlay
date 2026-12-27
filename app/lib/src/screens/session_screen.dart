import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/services.dart'
    show KeyDownEvent, KeyUpEvent, LogicalKeyboardKey;
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import '../session/chrome_regions.dart';
import '../session/connection_status.dart';
import '../session/diagnostics.dart';
import '../session/drop_notices.dart';
import '../session/files_panel.dart';
import '../session/game_hint.dart';
import '../session/key_bar.dart';
import '../session/notice_intents.dart';
import '../session/secure_notice.dart';
import '../session/session_intents.dart';
import '../session/session_settings.dart';
import '../session/shortcuts_menu.dart';
import '../session/stream_channel.dart';
import '../session/video_zoom.dart';
import 'monitor_preview_overlay.dart';
import 'stream_video.dart';

/// The session: the native video (see [StreamVideo]) under the session chrome.
///
/// The picture is the video's colour, not a theme colour, so it stays black in both themes. The
/// chrome hangs from the top edge: the tab at rest, the strip once it is opened, then whatever the
/// session wants the person to know, then the stats panel.
class SessionScreen extends StatefulWidget {
  const SessionScreen({super.key, required this.state, required this.session});

  final AppState state;
  final Session session;

  @override
  State<SessionScreen> createState() => _SessionScreenState();
}

class _SessionScreenState extends State<SessionScreen> {
  final FocusNode _keys = FocusNode(debugLabel: 'session');

  /// The strip is open (the tab is its handle, so the tab stays above it).
  bool _open = false;

  /// The window fills the screen (Windows); [_stream] is the channel that gave it back to leave.
  bool _fullscreen = false;
  StreamChannel? _stream;

  /// The stream metrics are shown (Settings, Diagnostics).
  final ValueNotifier<bool> _diagnostics = ValueNotifier(false);

  /// How far the picture is zoomed (Ctrl and the wheel, Windows); the strip's chip resets it.
  final VideoZoom _zoom = VideoZoom();
  double _shownZoom = 1;

  Session get _session => widget.session;

  /// The selector of the monitor on screen, or null before the host's list.
  String? get _selectedSelector {
    final monitors = _session.monitors;
    if (monitors.isEmpty) return null;
    final index = _session.monitor;
    return monitors[index >= 0 && index < monitors.length ? index : 0].selector;
  }

  @override
  void initState() {
    super.initState();
    _zoom.addListener(_zoomed);
  }

  /// Only a new zoom level changes the screen (chip, diagnostics); following the cursor moves
  /// the picture alone.
  void _zoomed() {
    if (_zoom.zoom != _shownZoom) setState(() => _shownZoom = _zoom.zoom);
  }

  @override
  void dispose() {
    _zoom.dispose();
    // Leaving the session gives the window back.
    if (_fullscreen) unawaited(_stream?.setFullscreen(false).catchError((_) {}));
    _keys.dispose();
    _diagnostics.dispose();
    super.dispose();
  }

  void _act(Action action) => AppScope.of(context).controller.act(action);

  void _toggleStrip() => setState(() => _open = !_open);

  /// The system file dialog; what the person picks goes to the PC.
  Future<void> _chooseFiles(BuildContext context) async {
    final picked = await AppScope.of(context).files.pickMany();
    final paths = [for (final file in picked) ?file.path];
    if (!mounted || paths.isEmpty) return;
    _act(Files(SendFiles(paths)));
  }

  void _toggleFullscreen() {
    final next = !_fullscreen;
    final stream = _stream = AppScope.of(context).stream;
    setState(() => _fullscreen = next);
    unawaited(stream.setFullscreen(next).catchError((_) {}));
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape) {
      _toggleStrip();
      return KeyEventResult.handled;
    }
    // Windows captures the keyboard natively; Android sends the physical key on.
    if (!AppScope.of(context).isWindows &&
        event.logicalKey != LogicalKeyboardKey.escape) {
      final usage = event.physicalKey.usbHidUsage;
      unawaited(
        AppScope.of(context).stream
            .key(usage: usage, down: event is! KeyUpEvent, modifiers: 0)
            .catchError((_) {}),
      );
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  Future<void> _pickDisplay() async {
    final monitors = _session.monitors;
    if (monitors.isEmpty) return;
    final selected = _session.monitor >= 0 && _session.monitor < monitors.length
        ? monitors[_session.monitor].selector
        : monitors.first.selector;
    await showPickerSheet<void>(
      context,
      (sheet) => Actions(
        actions: {
          SelectDisplayIntent: IntentAction<SelectDisplayIntent>((
            intent,
            context,
          ) {
            Navigator.of(context).pop();
            final index = monitors.indexWhere(
              (m) => m.selector == intent.selector,
            );
            if (index >= 0) _act(SetMonitor(index));
          }),
        },
        child: DisplayPicker(
          displays: [
            for (final monitor in monitors)
              DisplayInfo(
                id: monitor.selector,
                label: monitor.name,
                width: monitor.width,
                height: monitor.height,
                x: monitor.x,
                y: monitor.y,
                detail: monitor.refreshHz > 0 ? '${monitor.refreshHz} Hz' : null,
              ),
          ],
          selectedId: selected,
          subtitle: '${monitors.length} on ${_session.pcName}',
          footer: _session.followWindowAvailable ? _followRow() : null,
          autofocus: true,
          intent: (display) => SelectDisplayIntent(display.id),
        ),
      ),
      desktopHeight: AppSizes.displayPicker,
    );
  }

  /// The web viewer's switch under the monitors; it reads the host's answer as it comes.
  Widget _followRow() {
    final controller = AppScope.of(context).controller;
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) => SettingsRow(
        label: 'Follow active window',
        trailing: Toggle(
          key: const ValueKey('session-follow-window'),
          value: controller.state?.session?.followWindow ?? false,
          semanticLabel: 'Follow active window',
          intent: (on) => ActIntent(SetFollowWindow(on)),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    // A narrow window: the stats panel takes the full width, the strip scrolls.
    final compact = context.sizeClass.isCompact;
    final status = connectionStatus(_session);

    return Actions(
      actions: {
        ToggleStripIntent: IntentAction<ToggleStripIntent>(
          (intent, context) => _toggleStrip(),
        ),
        // One monitor leaves nothing to pick, as in the web viewer.
        PickDisplayIntent: IntentAction<PickDisplayIntent>(
          (intent, context) => _pickDisplay(),
          enabled: (intent) => _session.monitors.length > 1,
        ),
        OpenShortcutsIntent: IntentAction<OpenShortcutsIntent>(
          (intent, context) => unawaited(openShortcuts(context)),
        ),
        OpenFilesIntent: IntentAction<OpenFilesIntent>(
          (intent, context) => unawaited(openFiles(context)),
        ),
        ChooseFilesIntent: IntentAction<ChooseFilesIntent>(
          (intent, context) => unawaited(_chooseFiles(context)),
        ),
        SendShortcutIntent: IntentAction<SendShortcutIntent>((intent, context) {
          Navigator.of(context).pop();
          _act(SendShortcut(intent.shortcut));
        }),
        ToggleAudioIntent: IntentAction<ToggleAudioIntent>(
          (intent, context) => _act(SetAudio(!_session.audio)),
          enabled: (intent) => _session.audioControlsAvailable,
        ),
        ToggleFullscreenIntent: IntentAction<ToggleFullscreenIntent>(
          (intent, context) => _toggleFullscreen(),
        ),
        // The same guard as the web viewer's button: the PC offers it and has not answered yet.
        DenyPromptIntent: IntentAction<DenyPromptIntent>(
          (intent, context) => _act(const DenySecurePrompt()),
          enabled: (intent) =>
              _session.secure?.deny == true && _session.secure?.denyPending != true,
        ),
        ResetZoomIntent: IntentAction<ResetZoomIntent>(
          (intent, context) => _zoom.reset(),
        ),
        OpenSessionSettingsIntent: IntentAction<OpenSessionSettingsIntent>(
          (intent, context) =>
              unawaited(openSessionSettings(
                context,
                _diagnostics,
                () => diagnosticsReport(_session, zoom: _zoom.zoom),
              )),
        ),
        ToggleDiagnosticsIntent: IntentAction<ToggleDiagnosticsIntent>(
          (intent, context) => _diagnostics.value = !_diagnostics.value,
        ),
      },
      child: ChromeScope(
        stream: AppScope.of(context).stream,
        enabled: AppScope.of(context).isWindows,
        child: Focus(
        focusNode: _keys,
        autofocus: true,
        onKeyEvent: _onKey,
        child: _overKeyBar(context, live: status.live, child: ColoredBox(
          color: videoBackdrop,
          child: Stack(
            children: [
              Positioned.fill(
                child: StreamVideo(
                  stream: AppScope.of(context).stream,
                  resolution: _session.stats.resolution,
                  forwardPointer: !AppScope.of(context).isWindows,
                  waiting: 'Waiting for video.',
                  zoom: AppScope.of(context).isWindows ? _zoom : null,
                  captured: _session.captured,
                  crop: _session.crop,
                  follow: _session.mode == StreamMode.work,
                  onView: (zoom, v) => _act(
                    SetZoomView(zoom: zoom, x: v.left, y: v.top, w: v.width, h: v.height),
                  ),
                ),
              ),
              Positioned.fill(
                child: MonitorPreviewOverlay(
                  source: AppScope.of(context).previews,
                  selected: _selectedSelector,
                ),
              ),
              if (_session.files.drag case final veil?)
                Positioned.fill(child: DropVeil(veil: veil)),
              Positioned(
                top: 0,
                left: 0,
                right: 0,
                child: SafeArea(
                  bottom: false,
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Center(
                        child: ChromeRegion(
                          child: EdgeTab(
                            label: _session.pcName,
                            // The tab has no room for the words on a narrow window; the mark still says live or not.
                            value: MediaQuery.sizeOf(context).width >= 480 ? status.label : null,
                            mark: status.live
                                ? context.colors.accent
                                : context.colors.iconTertiary,
                            opened: _open,
                            intent: const ToggleStripIntent(),
                          ),
                        ),
                      ),
                      if (_open) ...[
                        const Gap(Space.xs),
                        Center(child: _strip(context)),
                      ],
                      for (final notice in _notices(context))
                        Padding(
                          padding: const EdgeInsets.fromLTRB(
                            Space.md,
                            Space.sm,
                            Space.md,
                            0,
                          ),
                          child: Center(
                            child: ConstrainedBox(
                              constraints: const BoxConstraints(
                                maxWidth: AppSizes.sessionNotice,
                              ),
                              child: ChromeRegion(child: notice),
                            ),
                          ),
                        ),
                      ValueListenableBuilder<bool>(
                        valueListenable: _diagnostics,
                        builder: (context, shown, _) => shown
                            ? Padding(
                                padding: const EdgeInsets.fromLTRB(
                                  Space.md,
                                  Space.sm,
                                  Space.md,
                                  0,
                                ),
                                child: Center(
                                  child: ChromeRegion(
                                    child: MetricsPanel(
                                      title: 'Stream',
                                      width: compact
                                          ? double.infinity
                                          : Widths.panel,
                                      metrics: sessionMetrics(_session, zoom: _zoom.zoom),
                                      trend: _session.stats.frameMs,
                                      trendCaption: 'Frame time',
                                    ),
                                  ),
                                ),
                              )
                            : const SizedBox.shrink(),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          ),
        )),
        ),
      ),
    );
  }

  /// [child] with the key bar under it, both above the phone's keyboard; only [child] where
  /// there is no key bar.
  Widget _overKeyBar(BuildContext context, {required bool live, required Widget child}) {
    final keys = AppScope.of(context).keys;
    if (keys == null) return child;
    return Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(child: child),
          KeyBar(keys: keys, live: live),
        ],
      ),
    );
  }

  Widget _strip(BuildContext context) {
    // The web viewer's order: monitors, pointer mode, sound, settings; Leave closes the session.
    final next = _session.mode == StreamMode.game
        ? StreamMode.work
        : StreamMode.game;
    final strip = EdgeStrip(
      pinLast: true,
      groups: [
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            const EdgeStripButton(
              key: ValueKey('session-monitors'),
              icon: Ico.monitor,
              label: 'Monitors',
              menu: true,
              intent: PickDisplayIntent(),
            ),
            EdgeStripButton(
              key: const ValueKey('session-mode'),
              icon: _session.mode == StreamMode.game
                  ? Ico.gamepad
                  : Ico.pointer,
              label: _modeText(_session.mode),
              selected: _session.mode == StreamMode.game,
              intent: ActIntent(SetMode(next)),
            ),
            if (AppScope.of(context).isWindows)
              const EdgeStripButton(
                key: ValueKey('session-shortcuts'),
                icon: Ico.keyboard,
                label: 'Shortcuts',
                menu: true,
                intent: OpenShortcutsIntent(),
              ),
          ],
        ),
        if (_zoom.zoomed)
          EdgeStripButton(
            key: const ValueKey('session-zoom-reset'),
            icon: Ico.zoomOut,
            label: _zoom.chip,
            intent: const ResetZoomIntent(),
          ),
        if (_session.files.capable)
          EdgeStripButton(
            icon: Ico.folder,
            label: 'Files',
            menu: true,
            signal: _session.files.attention,
            intent: const OpenFilesIntent(),
          ),
        if (_session.clipboardPending)
          const EdgeStripButton(
            key: ValueKey('session-copy-clipboard'),
            icon: Ico.copy,
            label: 'Copy remote clipboard',
            intent: ActIntent(CopyRemoteClipboard()),
          ),
        if (AppScope.of(context).isWindows && _session.link is Reconnecting)
          const EdgeStripButton(
            key: ValueKey('session-retry'),
            icon: Ico.refresh,
            label: 'Retry',
            intent: ActIntent(Retry()),
          ),
        if (_session.audioControlsAvailable)
          EdgeStripButton(
            key: const ValueKey('session-sound'),
            icon: Ico.volume,
            label: _session.audio ? 'Mute' : 'Unmute',
            selected: !_session.audio,
            intent: const ToggleAudioIntent(),
          ),
        if (AppScope.of(context).isWindows)
          EdgeStripButton(
            key: const ValueKey('session-fullscreen'),
            icon: _fullscreen ? Ico.minimize2 : Ico.maximize,
            label: _fullscreen ? 'Exit fullscreen' : 'Fullscreen',
            selected: _fullscreen,
            intent: const ToggleFullscreenIntent(),
          ),
        const EdgeStripButton(
          key: ValueKey('session-settings'),
          icon: Ico.slidersHorizontal,
          label: 'Settings',
          intent: OpenSessionSettingsIntent(),
        ),
        const EdgeStripButton(
          key: ValueKey('session-leave'),
          icon: Ico.logOut,
          label: 'Leave',
          intent: ActIntent(Disconnect()),
        ),
      ],
    );
    // The strip fits the width it gets and scrolls when the controls do not.
    return ChromeRegion(child: strip);
  }

  List<Widget> _notices(BuildContext context) {
    // A host that names the secure screen gets the web viewer's card; Android does not read it.
    final secure = _session.secure;
    if (secure != null) return [secureNotice(secure)];
    final text = switch (_session.notice) {
      SessionNotice.adminRequired =>
        'This window needs Admin mode \u2014 turn it on at the PC',
      SessionNotice.adminUnavailable => "Admin mode helper isn't responding",
      SessionNotice.secureDesktop => 'Secure screen open on the PC',
      null => null,
    };
    return [
      if (text != null)
        NoticeBanner(kind: NoticeKind.attention, message: text),
      if (_session.mode == StreamMode.game)
        GameHint(captured: _session.captured, released: _session.released),
      // The card of a large drop shows while the veil does not.
      if (_session.files.dropProgress case final drop? when _session.files.drag == null)
        dropCard(drop),
    ];
  }
}

/// "Work" or "Game": what the stream is set up for.
String _modeText(StreamMode mode) => mode == StreamMode.game ? 'Game' : 'Work';
