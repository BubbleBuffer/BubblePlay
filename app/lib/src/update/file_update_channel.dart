import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../logging/app_log.dart';
import 'pipe_sender.dart';
import 'update_channel.dart';

/// Sends a command line to the tray; true when it was written.
typedef UpdateSender = bool Function(String line);

/// Reads the tray's report from `%LOCALAPPDATA%\BubblePlay\update\state.json` and asks the tray for the two steps
/// the person can take over its named pipe. Nothing the app writes starts an install.
class FileUpdateChannel implements UpdateChannel {
  FileUpdateChannel({
    required File stateFile,
    required UpdateSender sendLine,
    Duration poll = const Duration(seconds: 5),
  }) : _file = stateFile,
       _send = sendLine {
    unawaited(_read());
    _timer = Timer.periodic(poll, (_) => unawaited(_read()));
  }

  /// The Windows app's channel; null where there is no tray (or no user profile to find it by).
  static FileUpdateChannel? tryCreate() {
    if (!Platform.isWindows) return null;
    final local = Platform.environment['LOCALAPPDATA'];
    final user = Platform.environment['USERNAME'];
    if (local == null || user == null || user.isEmpty) return null;
    final pipe = r'\\.\pipe\bubbleplay-update-v1-' + user.toLowerCase();
    return FileUpdateChannel(
      stateFile: File('$local\\BubblePlay\\update\\state.json'),
      sendLine: (line) => sendToUpdatePipe(pipe, line),
    );
  }

  final File _file;
  final UpdateSender _send;
  late final Timer _timer;
  final _state = ValueNotifier<UpdateState>(const UpdateState());

  @override
  ValueListenable<UpdateState> get state => _state;

  Future<void> _read() async {
    UpdateState next;
    try {
      next = UpdateState.parse(jsonDecode(await _file.readAsString()));
    } catch (_) {
      // No tray report yet (or an unreadable one): no update control.
      next = const UpdateState();
    }
    if (next != _state.value) _state.value = next;
  }

  void _ask(String line) {
    var sent = false;
    try {
      sent = _send(line);
    } catch (e) {
      AppLog.error('Update', 'The update pipe could not be used', error: e);
    }
    if (!sent) AppLog.warn('Update', 'The tray did not take the update request', fields: {'command': line});
  }

  @override
  Future<void> apply() async => _ask('apply');

  @override
  Future<void> setAutoCheck(bool on) async {
    _ask(on ? 'auto-on' : 'auto-off');
    _state.value = _state.value.copyWith(autoCheck: on);
  }

  @override
  Future<void> setAdminMode(bool on) async {
    _ask(on ? 'admin-on' : 'admin-off');
    _state.value = _state.value.copyWith(adminPending: true, adminFailed: false);
  }

  @override
  void dispose() {
    _timer.cancel();
    _state.dispose();
  }
}
