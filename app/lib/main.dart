import 'dart:io';

import 'package:bb_agent/bb_agent.dart';
import 'package:bb_files/system.dart';
import 'package:flutter/foundation.dart' show kReleaseMode;
import 'package:flutter/widgets.dart';

import 'src/app.dart';
import 'src/app_controller.dart';
import 'src/backend/channel.dart';
import 'src/backend/frb_channel.dart';
import 'src/backend/pigeon_channel.dart';
import 'src/devices/devices_controller.dart';
import 'src/devices/frb_devices_channel.dart';
import 'src/feedback/feedback_controller.dart';
import 'src/feedback/outbox.dart';
import 'src/feedback/shake_sensor.dart';
import 'src/logging/app_log.dart';
import 'src/logging/error_hooks.dart';
import 'src/logging/upload/ctl_bridge_factory.dart';
import 'src/logging/upload/upload_coordinator.dart';
import 'src/pairing/incoming_link.dart';
import 'src/key_passphrase.dart';
import 'src/session/monitor_previews.dart';
import 'src/session/monitor_previews_windows.dart';
import 'src/session/phone_settings.dart';
import 'src/session/session_files.dart';
import 'src/session/session_keys.dart';
import 'src/session/session_pointer.dart';
import 'src/session/stream_channel.dart';
import 'src/session/stream_covers.dart';
import 'src/update/file_update_channel.dart';
import 'src/last_used_store.dart';
import 'src/presence/presence_lifecycle.dart';
import 'src/presence/presence_service.dart';
import 'src/screens/settings_screen.dart' show appVersion;

Future<void> main(List<String> args) async => runGuarded(() => _start(args));

Future<void> _start(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  // Operable by an agent in debug and profile builds when BB_AGENT is set. The constant guard lets
  // release builds drop the bridge altogether (CI checks that the release app holds none of it).
  if (!kReleaseMode) await BbAgent.start();
  final logRoot = resolveLogRoot();
  try {
    await AppLog.open(root: logRoot);
  } catch (_) {
    // No log file is better than no app: the in-memory ring still works.
  }
  installErrorHooks();
  AppLog.info('main', 'App started', fields: {'version': appVersion, 'platform': Platform.operatingSystem});
  final isWindows = Platform.isWindows;
  final AppChannel channel = isWindows ? await FrbChannel.open() : PigeonChannel();
  final controller = AppController(
    channel,
    presence: PresenceService(),
    lastUsed: LastUsedStore.inDirectory(logRoot.parent),
  );
  PresenceLifecycle(controller.setForeground);
  await controller.refresh();
  final devicesChannel = isWindows ? FrbDevicesChannel.tryOpen() : null;
  const sectionFlag = '--section=';
  final section = args
      .where((arg) => arg.startsWith(sectionFlag))
      .map((arg) => arg.substring(sectionFlag.length))
      .firstOrNull;
  final outbox = Outbox.forRoot(logRoot);
  final bridge = createPlatformCtlBridge();
  final uploads = bridge == null
      ? null
      : UploadCoordinator(
          bridge: bridge,
          appLog: AppLog.instance,
          outbox: outbox,
          stream: AppLog.instance.src,
        );
  uploads?.start();
  runApp(
    BubblePlayApp(
      env: AppEnv(
        controller: controller,
        isWindows: isWindows,
        files: systemFiles,
        stream: Platform.isAndroid ? AndroidStreamChannel() : MethodStreamChannel(),
        keys: Platform.isAndroid ? MethodSessionKeys() : null,
        pointer: Platform.isAndroid ? MethodSessionPointer() : null,
        phoneFiles: Platform.isAndroid ? MethodSessionFiles() : null,
        links: Platform.isAndroid ? MethodIncomingLinks() : null,
        phoneSettings: Platform.isAndroid ? MethodPhoneSettings() : null,
        covers: Platform.isAndroid ? MethodStreamCovers() : null,
        passphrase: Platform.isAndroid ? const MethodKeyPassphrase() : null,
        previews: isWindows ? const RustMonitorPreviews() : const NoMonitorPreviews(),
        theme: ValueNotifier<Brightness?>(null),
        devices: devicesChannel == null ? null : DevicesController(devicesChannel),
        updates: FileUpdateChannel.tryCreate(),
        initialSection: section,
        feedback: FeedbackServices(
          outbox: outbox,
          sent: uploads?.sentReports,
          onQueued: uploads?.checkFeedback,
        ),
        shakeSamples: Platform.isAndroid ? accelerometerSamples : null,
      ),
    ),
  );
}
