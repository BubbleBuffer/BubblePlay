// Uncaught error capture: bb-ui chains FlutterError.onError and PlatformDispatcher.onError (the
// handler that was there before still runs), and [runGuarded] adds the zone handler for async
// errors outside both. Each error becomes one level "error" line with target "uncaught" and
// fields.zone, in the app's log.

import 'dart:async';

import 'package:bb_app/error_hooks.dart' as hooks;
import 'package:flutter/foundation.dart';

import 'app_log.dart';

/// Logs one uncaught error. [zone] says where it was caught: `flutter`, `platform` or `zone`.
void logUncaught(Object error, StackTrace? stack, String zone, {AppLogger? log}) {
  try {
    (log ?? AppLog.instance).log(
      LogLevel.error,
      'uncaught',
      'Uncaught error',
      error: error,
      stack: stack,
      fields: {'zone': zone},
    );
  } catch (_) {}
}

/// Chains [FlutterError.onError] and [PlatformDispatcher.onError] into the log. Calling it
/// again while these hooks are still in place does nothing.
void installErrorHooks({AppLogger? log}) => hooks.installErrorHooks(
      (error, stack, {required source}) => logUncaught(error, stack, source, log: log),
    );

/// Runs [body] in a zone whose uncaught async errors go to the log and then to the console.
void runGuarded(FutureOr<void> Function() body, {AppLogger? log}) {
  runZonedGuarded<Future<void>>(
    () async => body(),
    (error, stack) {
      logUncaught(error, stack, 'zone', log: log);
      debugPrint('Uncaught zone error: $error\n$stack');
    },
  );
}
