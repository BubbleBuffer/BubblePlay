// Opens the kit's feedback sheet ("Report a problem") and stores what it sends in the outbox.
//
// Entry points: Ctrl+Shift+F anywhere in the app ([FeedbackHost]), the Settings row, and
// [showFeedbackSheet] for any other menu (the session chrome menu calls it). The screenshot is
// taken before the sheet covers the screen, from the Flutter UI only: never while a session is
// showing (the remote picture is a texture, and it is nobody's to keep), and a failed or slow
// capture just means no screenshot. Android's shake entry is in shake_detector.dart.

import 'dart:async';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:bb_app/bb_app.dart' show redactionMark;
import 'package:bb_ui/bb_ui.dart';
import 'package:bb_ui/feedback_sheet.dart' as kit;
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../logging/app_log.dart';
import '../model/model.dart';
import '../screens/settings_screen.dart' show appVersion;
import 'outbox.dart';
import 'report.dart';

/// Set at build time with `--dart-define=GIT_COMMIT=...`; empty when absent.
const _gitCommit = String.fromEnvironment('GIT_COMMIT');

/// Set at build time with `--dart-define=BUILD_NUMBER=...`.
const _buildNumber = String.fromEnvironment('BUILD_NUMBER', defaultValue: '1');

/// What the feedback flow needs from outside: where reports go, and (tests only) a stand-in
/// for the screenshot.
class FeedbackServices {
  const FeedbackServices({required this.outbox, this.capture, this.log, this.sent, this.onQueued});

  final Outbox outbox;

  /// Ids of reports the PC has taken while connected (null: no upload, the line never changes).
  final Stream<String>? sent;

  /// Called after a report is stored, so a connected upload sends it now.
  final void Function()? onQueued;

  /// Replaces the real screenshot (widget tests: the real one needs the GPU).
  final Future<Uint8List?> Function()? capture;

  /// The logger reports are built from; null uses [AppLog.instance].
  final AppLogger? log;
}

/// Tracks the name of the top route, for the report's `route`.
class RouteTracker extends NavigatorObserver {
  final List<Route<dynamic>> _stack = [];

  /// The top route's name, or null when it has none (the home page, a panel).
  String? get current {
    if (_stack.isEmpty) return null;
    final name = _stack.last.settings.name;
    return name == null || name == '/' ? null : name;
  }

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) => _stack.add(route);

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) => _stack.remove(route);

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) => _stack.remove(route);

  @override
  void didReplace({Route<dynamic>? newRoute, Route<dynamic>? oldRoute}) {
    final i = oldRoute == null ? -1 : _stack.indexOf(oldRoute);
    if (i >= 0) _stack.removeAt(i);
    if (newRoute != null) _stack.insert(i >= 0 ? i : _stack.length, newRoute);
  }
}

/// The screen the snapshot is showing, as a plain name.
String screenName(AppState? state) {
  if (state == null) return 'start';
  if (state.session != null) return 'session';
  final flow = state.flow;
  if (flow is Enroll) return 'enroll';
  if (flow != null) return 'pairing';
  return 'home';
}

class FeedbackController {
  FeedbackController({required this.captureKey, required this.tracker, this.services});

  /// Wraps the whole app; the screenshot is taken from it.
  final GlobalKey captureKey;
  final RouteTracker tracker;
  final FeedbackServices? services;

  bool _isOpen = false;
  String? _lastId;

  /// True while the sheet is up; a second open does nothing meanwhile.
  bool get isOpen => _isOpen;

  AppLogger get _log => services?.log ?? AppLog.instance;

  /// Shows the sheet over the navigator [context] belongs to. Completes with true when a
  /// report was stored.
  Future<bool> open(BuildContext context) async {
    if (_isOpen) return false;
    _isOpen = true;
    try {
      final env = AppScope.of(context);
      final state = env.controller.state;
      final media = MediaQuery.of(context);
      final session = state?.session;
      final screenshot = session == null ? await _capture(media.devicePixelRatio) : null;
      final draft = await _draft(
        deviceId: state?.thisDevice.id ?? '',
        pc: session?.pcId,
        route: tracker.current ?? screenName(state),
      );
      if (!context.mounted) return false;
      final navigator = Navigator.of(context);
      final stored = await kit.showFeedbackSheet(
        context,
        screenshot: screenshot,
        kinds: [for (final kind in FeedbackKind.values) kind.label],
        details: draft.details,
        mark: redactionMark,
        failure: 'The report could not be saved on this device.',
        onSend: (message) => _store(draft, message),
      );
      if (stored && navigator.mounted) _showStored(navigator.context);
      return stored;
    } catch (e, stack) {
      AppLog.error('Feedback', 'Could not open the report sheet', error: e, stack: stack);
      return false;
    } finally {
      _isOpen = false;
    }
  }

  /// The state line: "Saved. ..." and, if the PC takes the report while the line is up
  /// (connected), "Sent to your PC.".
  void _showStored(BuildContext context) {
    final id = _lastId;
    final sent = ValueNotifier<bool>(false);
    StreamSubscription<String>? sub;
    Timer? stop;
    void done() {
      stop?.cancel();
      unawaited(sub?.cancel());
    }

    final stream = services?.sent;
    if (id != null && stream != null) {
      sub = stream.listen((sentId) {
        if (sentId != id) return;
        sent.value = true;
        done();
      });
      stop = Timer(const Duration(seconds: 12), done);
    }
    showToast(
      context,
      builder: (context, progress) => ListenableBuilder(
        listenable: sent,
        builder: (context, _) => ToastCard(
          title: sent.value
              ? 'Sent to your PC.'
              : 'Saved. It is sent to your PC the next time you connect.',
        ),
      ),
    );
  }

  /// The Flutter UI as PNG, or null when there is no picture to take or it takes too long.
  Future<Uint8List?> _capture(double devicePixelRatio) async {
    final custom = services?.capture;
    try {
      if (custom != null) return await custom();
      final box = captureKey.currentContext?.findRenderObject();
      if (box is! RenderRepaintBoundary) return null;
      final image = await box
          .toImage(pixelRatio: math.min(devicePixelRatio, 2.0))
          .timeout(const Duration(seconds: 3));
      try {
        final data = await image.toByteData(format: ui.ImageByteFormat.png);
        return data?.buffer.asUint8List();
      } finally {
        image.dispose();
      }
    } catch (e) {
      AppLog.warn('Feedback', 'No screenshot', error: e);
      return null;
    }
  }

  /// The report as it stands when the sheet opens: all but what the person adds.
  Future<FeedbackReport> _draft({
    required String deviceId,
    required String? pc,
    required String route,
  }) async {
    final log = _log;
    return buildReport(
      log: log,
      now: DateTime.now().toUtc(),
      app: const FeedbackApp(version: appVersion, build: _buildNumber, commit: _gitCommit),
      platform: Platform.operatingSystem,
      device: FeedbackDevice(id: deviceId, name: _hostName(), model: _osVersion()),
      pc: pc,
      session: null,
      route: route,
      locale: ui.PlatformDispatcher.instance.locale.toLanguageTag(),
      logs: await log.reportLogs(pc: pc),
    );
  }

  /// Completes the report and queues it. Throws when it could not be stored.
  Future<void> _store(FeedbackReport draft, kit.FeedbackMessage message) async {
    final kind = FeedbackKind.values[message.kind];
    final screenshot = message.screenshot;
    try {
      final outbox = services?.outbox;
      if (outbox == null) throw Exception('No outbox to store the report in');
      final report = draft.complete(
        text: _log.redact(message.text),
        kind: kind,
        screenshotFile: screenshot == null
            ? null
            : Outbox.screenshotName(draft.id, draft.created),
      );
      await outbox.add(report, screenshot: screenshot);
      AppLog.info('Feedback', 'Report stored', fields: {'kind': kind.name, 'id': report.id});
      _lastId = report.id;
      try {
        services?.onQueued?.call();
      } catch (_) {}
    } catch (e, stack) {
      AppLog.error('Feedback', 'Could not store the report', error: e, stack: stack);
      rethrow;
    }
  }
}

String _hostName() {
  try {
    return Platform.localHostname;
  } catch (_) {
    return 'unknown';
  }
}

String _osVersion() {
  try {
    return Platform.operatingSystemVersion;
  } catch (_) {
    return 'unknown';
  }
}

/// Opens the report sheet. Menus call this (the session chrome menu does); it does nothing
/// when no [FeedbackHost] is above [context]. Completes with true when a report was stored.
Future<bool> showFeedbackSheet(BuildContext context) {
  final scope = context.getInheritedWidgetOfExactType<_FeedbackScope>();
  if (scope == null) return Future.value(false);
  return scope.controller.open(context);
}

/// Gives the app its feedback controller, the screenshot boundary and Ctrl+Shift+F. Sits
/// above the navigator, inside [AppScope].
class FeedbackHost extends StatefulWidget {
  const FeedbackHost({
    super.key,
    required this.navigatorKey,
    required this.tracker,
    required this.child,
  });

  /// The navigator the sheet opens over (the shortcut has no context of its own).
  final GlobalKey<NavigatorState> navigatorKey;
  final RouteTracker tracker;
  final Widget child;

  @override
  State<FeedbackHost> createState() => _FeedbackHostState();
}

class _FeedbackHostState extends State<FeedbackHost> {
  final _captureKey = GlobalKey();
  FeedbackController? _controller;

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _controller ??= FeedbackController(
      captureKey: _captureKey,
      tracker: widget.tracker,
      services: AppScope.of(context).feedback,
    );
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    super.dispose();
  }

  bool _onKey(KeyEvent event) {
    if (event is! KeyDownEvent || event.logicalKey != LogicalKeyboardKey.keyF) return false;
    final keyboard = HardwareKeyboard.instance;
    if (!keyboard.isControlPressed || !keyboard.isShiftPressed) return false;
    if (keyboard.isAltPressed || keyboard.isMetaPressed) return false;
    final context = widget.navigatorKey.currentContext;
    final controller = _controller;
    if (context != null && controller != null && !controller.isOpen) {
      unawaited(controller.open(context));
    }
    return true;
  }

  @override
  Widget build(BuildContext context) => _FeedbackScope(
        controller: _controller!,
        child: RepaintBoundary(key: _captureKey, child: widget.child),
      );
}

class _FeedbackScope extends InheritedWidget {
  const _FeedbackScope({required this.controller, required super.child});

  final FeedbackController controller;

  @override
  bool updateShouldNotify(_FeedbackScope old) => old.controller != controller;
}
