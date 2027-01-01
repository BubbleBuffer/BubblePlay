import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/services.dart'
    show KeyDownEvent, KeyUpEvent, LogicalKeyboardKey;
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import '../session/chrome_regions.dart';
import '../session/connection_status.dart';
import '../session/diagnostics.dart';
import '../session/drop_notices.dart';
import '../session/echo.dart';
import '../session/files_panel.dart';
import '../session/key_bar.dart';
import '../session/monitor_picker.dart';
import '../session/notice_intents.dart';
import '../session/phone_settings.dart';
import '../session/session_intents.dart';
import '../session/session_menu.dart';
import '../session/session_notices.dart';
import '../session/session_settings.dart';
import '../session/session_strip.dart';
import '../session/shortcuts_menu.dart';
import '../session/stream_channel.dart';
import '../session/video_zoom.dart';
import 'monitor_preview_overlay.dart';
import 'stream_video.dart';

/// The session: the native video (see [StreamVideo]) under the session chrome.
///
/// The picture is the video's colour, not a theme colour, so it stays black in both themes. The
/// chrome hangs from the top edge: the tab at rest, the strip once it is opened, then whatever the
/// session wants the person to know, then the stats panel. On a phone the controls are in the
/// [KeyBar] along the bottom instead, and there is no tab.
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

  /// The session fills the screen; [_stream] is the channel that gives it back to leave.
  bool _fullscreen = false;
  StreamChannel? _stream;

  /// The phone's settings, and what "Start in full screen" said last: a change of it applies at once.
  ValueListenable<PhoneSettingsState>? _phone;
  bool _startFullscreen = false;

  /// The stream metrics are shown (Settings, Diagnostics).
  final ValueNotifier<bool> _diagnostics = ValueNotifier(false);

  /// The phone's Keys panel is open.
  final ValueNotifier<bool> _panel = ValueNotifier(false);

  /// Says what the person just did when the picture does not show it.
  final Echo _echo = Echo();

  /// The clipboard copy was asked for; its echo waits until the pending clip clears.
  bool _copyAsked = false;

  /// How far the picture is zoomed (Ctrl and the wheel, Windows); the strip's chip resets it.
  final VideoZoom _zoom = VideoZoom();
  double _shownZoom = 1;

  double get _pictureZoom => AppScope.of(context).pointer?.view.value.zoom ?? _zoom.zoom;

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

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final phone = AppScope.of(context).phoneSettings?.state;
    if (phone == _phone) return;
    _phone?.removeListener(_startChanged);
    _phone = phone?..addListener(_startChanged);
    _startChanged();
  }

  void _startChanged() {
    final start = _phone?.value.startFullscreen ?? false;
    if (start == _startFullscreen) return;
    _startFullscreen = start;
    if (start != _fullscreen) _toggleFullscreen();
  }

  /// The PC refused the monitor that was picked.
  @override
  void didUpdateWidget(SessionScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    _sessionChanged(oldWidget.session);
    final error = _session.monitorError;
    if (error == null || error == oldWidget.session.monitorError) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      showToast(
        context,
        builder: (context, progress) => ToastCard(title: 'Monitor not switched', message: error, progress: progress),
      );
    });
  }

  /// Echoes what changed without a visible mark, and the clipboard copy once it lands.
  void _sessionChanged(Session previous) {
    if (!AppScope.of(context).isWindows) {
      if (previous.mode != _session.mode) {
        _echo.say(_session.mode == StreamMode.game ? 'Game mode' : 'Work mode');
      }
      if (previous.audio != _session.audio) {
        _echo.say(_session.audio ? 'Sound on' : 'Sound off');
      }
    }
    if (_copyAsked && !_session.clipboardPending) {
      _copyAsked = false;
      _echo.say(AppScope.of(context).isWindows ? 'Copied to this PC' : 'Copied to this phone');
    }
  }

  /// Back closes the Keys panel; else it asks, so a stray swipe does not end the session.
  Future<void> _back() async {
    if (_panel.value) {
      _panel.value = false;
      return;
    }
    final leave = await showConfirm(context, title: 'Leave ${_session.pcName}?', confirmLabel: 'Leave');
    if (leave && mounted) _act(const Disconnect());
  }

  /// Only a new zoom level changes the screen (chip, diagnostics); following the cursor moves
  /// the picture alone.
  void _zoomed() {
    if (_zoom.zoom != _shownZoom) setState(() => _shownZoom = _zoom.zoom);
  }

  @override
  void dispose() {
    _zoom.dispose();
    _phone?.removeListener(_startChanged);
    // Leaving the session gives the screen back.
    if (_fullscreen) unawaited(_stream?.setFullscreen(false).catchError((_) {}));
    _keys.dispose();
    _diagnostics.dispose();
    _panel.dispose();
    _echo.dispose();
    super.dispose();
  }

  void _act(Action action) => AppScope.of(context).controller.act(action);

  void _toggleStrip() => setState(() => _open = !_open);

  void _toggleFullscreen() {
    final next = !_fullscreen;
    final stream = _stream = AppScope.of(context).stream;
    setState(() => _fullscreen = next);
    unawaited(stream.setFullscreen(next).catchError((_) {}));
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    // Windows captures the keyboard natively; Android sends the physical key on, Esc too.
    if (!AppScope.of(context).isWindows) {
      final usage = event.physicalKey.usbHidUsage;
      unawaited(
        AppScope.of(context).stream
            .key(usage: usage, down: event is! KeyUpEvent, modifiers: 0)
            .catchError((_) {}),
      );
      return KeyEventResult.handled;
    }
    if (event is KeyDownEvent && event.logicalKey == LogicalKeyboardKey.escape) {
      _toggleStrip();
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    // A narrow window: the stats panel takes the full width, the strip scrolls.
    final compact = context.sizeClass.isCompact;
    final status = connectionStatus(_session);
    final keys = AppScope.of(context).keys;
    final waiting = switch (_session.link) {
      Connecting() => status.label,
      Reconnecting() => null,
      Live() => 'Starting video\u2026',
    };
    final notice = sessionNotice(
      context,
      _session,
      keyboardLock: widget.state.settings.keyboardLock,
    );

    return EchoScope(
      echo: _echo,
      child: Actions(
      actions: {
        ToggleStripIntent: IntentAction<ToggleStripIntent>(
          (intent, context) => _toggleStrip(),
        ),
        // One monitor leaves nothing to pick, as in the web viewer.
        PickDisplayIntent: IntentAction<PickDisplayIntent>(
          (intent, context) => unawaited(pickDisplay(context, _session)),
          enabled: (intent) => _session.monitors.length > 1,
        ),
        OpenShortcutsIntent: IntentAction<OpenShortcutsIntent>(
          (intent, context) => unawaited(openShortcuts(context)),
        ),
        OpenFilesIntent: IntentAction<OpenFilesIntent>(
          (intent, context) => unawaited(openFiles(context)),
        ),
        ChooseFilesIntent: IntentAction<ChooseFilesIntent>(
          (intent, _) => unawaited(chooseFiles(context)),
        ),
        TakeOfferIntent: IntentAction<TakeOfferIntent>((intent, context) {
          _act(const Files(DownloadFiles()));
          _echo.say('Downloading\u2026');
        }),
        SendShortcutIntent: IntentAction<SendShortcutIntent>((intent, context) {
          Navigator.of(context).pop();
          _echo.say('${intent.shortcut.chord} sent');
          _act(SendShortcut(intent.shortcut));
        }),
        CopyClipboardIntent: IntentAction<CopyClipboardIntent>((intent, context) {
          _copyAsked = true;
          _act(const CopyRemoteClipboard());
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
                () => diagnosticsReport(_session, zoom: _pictureZoom),
              )),
        ),
        ToggleDiagnosticsIntent: IntentAction<ToggleDiagnosticsIntent>(
          (intent, context) => _diagnostics.value = !_diagnostics.value,
        ),
      },
      child: PopScope(
        canPop: false,
        onPopInvokedWithResult: (popped, _) {
          if (!popped) unawaited(_back());
        },
        child: ChromeScope(
        stream: AppScope.of(context).stream,
        enabled: AppScope.of(context).isWindows,
        child: Focus(
        focusNode: _keys,
        autofocus: true,
        onKeyEvent: _onKey,
        child: OverKeyBar(
          keys: keys,
          pointer: AppScope.of(context).pointer,
          live: status.live,
          files: _session.files.capable,
          filesAttention: _session.files.attention,
          attention: _session.clipboardPending,
          panel: _panel,
          more: () => sessionMenu(_session, status, fullscreen: _fullscreen),
          child: ColoredBox(
          color: videoBackdrop,
          child: Stack(
            children: [
              Positioned.fill(
                child: StreamVideo(
                  stream: AppScope.of(context).stream,
                  resolution: _session.stats.resolution,
                  pointer: AppScope.of(context).pointer,
                  covers: AppScope.of(context).covers,
                  waiting: waiting,
                  waitingOverPicture: _session.link is Connecting,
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
                left: 0,
                right: 0,
                bottom: Space.lg,
                child: Center(child: EchoLine(_echo)),
              ),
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
                      if (keys == null) Center(
                        child: ChromeRegion(
                          child: EdgeTab(
                            label: _session.pcName,
                            // The tab has no room for the words on a narrow window; the mark still says live or not.
                            value: MediaQuery.sizeOf(context).width >= 480 &&
                                    (status.live || _session.secure != null)
                                ? status.label
                                : null,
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
                        Center(
                          child: SessionStrip(
                            session: _session,
                            zoom: _zoom,
                            fullscreen: _fullscreen,
                          ),
                        ),
                      ],
                      if (notice != null)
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
                              child: ChromeRegion(
                                // The fill of a notice is see-through in the dark theme; over the
                                // picture it needs a ground of its own.
                                child: DecoratedBox(
                                  decoration: BlockDecoration(
                                    color: context.colors.bgElevated,
                                    borderRadius: context.shape.field,
                                  ),
                                  child: notice,
                                ),
                              ),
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
                                      metrics: sessionMetrics(_session, zoom: _pictureZoom),
                                      trend: _session.stats.frameMs,
                                      trendCaption: 'Frame time',
                                      intent: const ToggleDiagnosticsIntent(),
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
      ),
      ),
    );
  }
}
