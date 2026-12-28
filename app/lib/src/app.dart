import 'package:bb_files/bb_files.dart';
import 'package:bb_ui/bb_ui.dart';
import 'dart:async';

import 'package:flutter/widgets.dart' hide Action, Flow;

import 'app_controller.dart';
import 'app_intents.dart';
import 'app_tokens.dart';
import 'devices/devices_controller.dart';
import 'update/update_channel.dart';
import 'feedback/feedback_controller.dart';
import 'feedback/shake_detector.dart';
import 'pairing/incoming_link.dart';
import 'session/monitor_previews.dart';
import 'session/phone_settings.dart';
import 'session/session_files.dart';
import 'session/session_keys.dart';
import 'session/session_pointer.dart';
import 'session/stream_channel.dart';
import 'session/stream_covers.dart';
import 'key_passphrase.dart';
import 'screens/gate.dart';

/// What every screen needs besides the snapshot: the controller to act through, the platform
/// (Windows has a "This PC" section, Android does not) and the file dialogs.
class AppEnv {
  const AppEnv({
    required this.controller,
    required this.isWindows,
    required this.files,
    this.theme,
    this.stream = const NoStreamChannel(),
    this.keys,
    this.pointer,
    this.phoneFiles,
    this.links,
    this.phoneSettings,
    this.covers,
    this.passphrase,
    this.previews = const NoMonitorPreviews(),
    this.devices,
    this.updates,
    this.initialSection,
    this.feedback,
    this.shakeSamples,
  });

  final AppController controller;
  final bool isWindows;
  final Files files;

  /// The native session video and input (see session/stream_channel.dart).
  final StreamChannel stream;

  /// Typing from the phone (Android); null elsewhere, and the session has no key bar then.
  final SessionKeys? keys;

  /// Pointing from the phone (Android); null where the platform reads the mouse itself.
  final SessionPointer? pointer;

  /// Files from and to the phone (Android); null where the app picks the paths with [files].
  final SessionFiles? phoneFiles;

  /// Pairing links other apps open (Android); null where the system hands the app none.
  final IncomingLinks? links;

  /// Full screen, screen on, background and codec (Android); null where there are none of these.
  final PhoneSettings? phoneSettings;

  /// The last frame and the monitor previews the platform puts over the video (Android); null elsewhere.
  final StreamCovers? covers;

  /// Sets and changes the passphrase of this device's key (Android); null where the app cannot.
  final KeyPassphrase? passphrase;

  /// Snapshots of the monitors the host is not streaming (Windows); none elsewhere.
  final MonitorPreviewSource previews;

  /// The person's light/dark choice; null follows the system.
  final ValueNotifier<Brightness?>? theme;

  /// The host's Devices pipe (Windows only); null where there is no "This PC" to manage.
  final DevicesController? devices;

  /// The tray's update state and the two asks the app can make of it (Windows only); null elsewhere.
  final UpdateChannel? updates;

  /// The section to open on start (`--section=this-pc`); null opens the PC list's first PC.
  final String? initialSection;

  /// Where "Report a problem" stores reports; null makes Send report that it could not save.
  final FeedbackServices? feedback;

  /// Opens the accelerometer for shake-to-report; null (everywhere but Android) turns it off.
  final Stream<ShakeSample> Function()? shakeSamples;
}

class AppScope extends InheritedWidget {
  const AppScope({super.key, required this.env, required super.child});

  final AppEnv env;

  static AppEnv of(BuildContext context) {
    final scope = context.dependOnInheritedWidgetOfExactType<AppScope>();
    assert(scope != null, 'No AppScope above this widget');
    return scope!.env;
  }

  @override
  bool updateShouldNotify(AppScope oldWidget) => env != oldWidget.env;
}

/// The app root: bb-ui theme over a plain WidgetsApp (no Material).
class BubblePlayApp extends StatefulWidget {
  const BubblePlayApp({super.key, required this.env, this.brightness});

  final AppEnv env;

  /// Pins the brightness (tests and goldens); null uses the person's choice, then the system's.
  final Brightness? brightness;

  @override
  State<BubblePlayApp> createState() => _BubblePlayAppState();
}

class _BubblePlayAppState extends State<BubblePlayApp> {
  final _navigatorKey = GlobalKey<NavigatorState>();
  final _tracker = RouteTracker();
  StreamSubscription<void>? _feedbackRequests;
  ShakeService? _shake;
  FileNotices? _fileNotices;
  LinkOpener? _linkOpener;

  @override
  void initState() {
    super.initState();
    if (widget.env.phoneFiles case final files?) _fileNotices = FileNotices(files, _navigatorKey);
    if (widget.env.links case final links?) {
      _linkOpener = LinkOpener(links, widget.env.controller, _navigatorKey);
    }
    if (widget.env.shakeSamples != null) {
      _shake = ShakeService(
        samples: widget.env.shakeSamples,
        onShake: _onShake,
        allowed: _shakeAllowed,
      );
    }
    // The tray's "Report a problem" item arrives as `openFeedback` on the devices pipe.
    final devices = widget.env.devices;
    if (devices == null) return;
    _feedbackRequests = devices.feedbackRequests.listen((_) => _openFeedback(devices));
    if (devices.feedbackPending) {
      // It arrived while the app was starting: open once the first frame has a navigator.
      WidgetsBinding.instance.addPostFrameCallback((_) => _openFeedback(devices));
    }
  }

  @override
  void dispose() {
    _shake?.dispose();
    _fileNotices?.dispose();
    _linkOpener?.dispose();
    _feedbackRequests?.cancel();
    super.dispose();
  }

  /// Never while a remote session is on screen: a shake there is the phone moving with the game.
  bool _shakeAllowed() =>
      screenName(widget.env.controller.state) != 'session' && !(_tracker.current ?? '').contains('session');

  void _onShake() {
    final context = _navigatorKey.currentContext;
    if (!mounted || context == null) return;
    unawaited(showFeedbackSheet(context));
  }

  void _openFeedback(DevicesController devices) {
    final context = _navigatorKey.currentContext;
    if (!mounted || context == null) return;
    devices.consumeFeedback();
    unawaited(showFeedbackSheet(context));
  }

  @override
  Widget build(BuildContext context) {
    final env = widget.env;
    final brightness = widget.brightness;
    final choice = env.theme;
    return ListenableBuilder(
      listenable: choice ?? const AlwaysStoppedAnimation<double>(0),
      builder: (context, _) => WidgetsApp(
        title: 'BubblePlay',
        navigatorKey: _navigatorKey,
        navigatorObservers: [_tracker],
        color: AppColors.light.desk,
        debugShowCheckedModeBanner: false,
        pageRouteBuilder: <T>(settings, builder) => PageRouteBuilder<T>(
          settings: settings,
          pageBuilder: (context, animation, secondary) => builder(context),
        ),
        builder: (context, child) {
          final dark = (brightness ?? choice?.value ?? MediaQuery.platformBrightnessOf(context)) ==
              Brightness.dark;
          // Sizes and type follow how the person points (a mouse on Windows, a finger on
          // Android); the layout follows the room the window gives (see SizeClass). Text follows
          // the system size up to [maxTextScale].
          return MediaQuery.withClampedTextScaling(
            maxScaleFactor: maxTextScale,
            child: LayoutBuilder(
              builder: (context, constraints) => SizeClassScope(
                sizeClass: SizeClass.forWidth(constraints.maxWidth),
                child: AppTheme(
                  colors: dark ? AppColors.darkTheme : AppColors.light,
                  density: env.isWindows ? Density.pointer : Density.touch,
                  child: AppScope(
                    env: env,
                    child: Actions(
                      actions: {
                        ActIntent: CallbackAction<ActIntent>(
                          onInvoke: (intent) => env.controller.act(intent.action),
                        ),
                        DismissErrorIntent: CallbackAction<DismissErrorIntent>(
                          onInvoke: (_) => env.controller.dismissError(),
                        ),
                        RefreshCoreIntent: CallbackAction<RefreshCoreIntent>(
                          onInvoke: (_) => env.controller.refresh(),
                        ),
                      },
                      child: Builder(
                        builder: (context) => ColoredBox(
                          color: context.colors.bgPrimary,
                          child: DefaultTextStyle(
                            style: ts(context.type.body, context.colors.textPrimary),
                            child: ScrollConfiguration(
                              behavior: const AppScrollBehavior(),
                              child: FeedbackHost(
                                navigatorKey: _navigatorKey,
                                tracker: _tracker,
                                child: child!,
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          );
        },
        home: const Gate(),
      ),
    );
  }
}
