import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';

import 'backend/channel.dart';
import 'last_used_store.dart';
import 'logging/app_log.dart';
import 'model/model.dart' as model;
import 'presence/presence_service.dart';

/// The app's one source of truth: the latest [model.AppState] from the core, and the way to send
/// it actions. Screens read [state] and call [act]; they never hold copies.
class AppController extends ChangeNotifier {
  /// [presence], when given, fills in `RemotePc.online` from the relays (the cores report false).
  AppController(
    this._channel, {
    PresenceService? presence,
    LastUsedStore? lastUsed,
    this.presenceInterval = const Duration(seconds: 30),
    this.waitTick = const Duration(seconds: 1),
  }) : _presence = presence, // ignore: prefer_initializing_formals
       _lastUsed = lastUsed,
       _lastConnectedPcId = lastUsed?.read() {
    _subscription = _channel.changes.listen((_) => refresh());
  }

  final AppChannel _channel;
  late final StreamSubscription<void> _subscription;
  final PresenceService? _presence;
  final LastUsedStore? _lastUsed;

  /// How often a waiting pairing or approval re-reads the core for its counted seconds; null
  /// turns the refresh off (widget tests, where a periodic timer outlives the test body).
  final Duration? waitTick;

  /// How often the PC list is polled while shown.
  final Duration presenceInterval;
  Timer? _presenceTimer;
  Timer? _waitTimer;
  bool _foreground = true;
  bool _polling = false;
  model.AppState? _core;
  model.AppState? _state;
  Object? _error;
  bool _disposed = false;
  String? _lastErrorText;
  String? _loggedPc;
  String? _lastConnectedPcId;

  /// What the last Pair press on the Add a PC form sent, so the form can come back with it after
  /// the attempt failed. In memory only; see [_dropPairDraft].
  PairDraft? pairDraft;

  /// The parts of a pairing link another app opened, until the Add a PC form takes them. In memory only.
  final ValueNotifier<PairDraft?> incomingLink = ValueNotifier(null);

  /// The latest snapshot; null only until the first one arrives.
  model.AppState? get state => _state;

  /// The PC a session last really connected to, kept over restarts; the core carries no time of
  /// last use, so the list falls back to its own order without it.
  String? get lastConnectedPcId => _lastConnectedPcId;

  /// Set when the core could not be reached or answered something unreadable.
  Object? get error => _error;

  /// The typed pairing values live only while the attempt does: on the form, while it waits for
  /// the PC, and on the form again after a failure. Anything else (success, denied, Cancel, the
  /// form closed) drops them. They are never logged or stored.
  void _dropPairDraft(model.Flow? flow) {
    final keep = flow is model.PairEnter ||
        (flow is model.PairConfirm && flow.outcome is model.Waiting);
    if (!keep) pairDraft = null;
  }

  /// Reads a fresh snapshot.
  Future<void> refresh() async {
    try {
      final text = await _channel.snapshot();
      final next = model.AppState.fromJson(jsonDecode(text));
      if (_disposed) return;
      _core = next;
      _dropPairDraft(next.flow);
      _noteLastUsed(next);
      _state = _overlay(next);
      _error = null;
      _lastErrorText = null;
      _logContext(next);
    } catch (e) {
      if (_disposed) return;
      _error = e;
      // Once per distinct error: a core that stays down must not fill the log on every poll.
      final text = e.toString();
      if (text != _lastErrorText) {
        _lastErrorText = text;
        AppLog.error('AppController', 'Could not read the core snapshot', error: e);
      }
    }
    notifyListeners();
    _schedulePresence();
    _scheduleWaitTick();
  }

  /// While a pairing or approval is waiting, reads a snapshot every second so the seconds the
  /// core counts show up (the core only reports them when asked).
  void _scheduleWaitTick() {
    final flow = _core?.flow;
    final waiting = !_disposed &&
        ((flow is model.PairConfirm && flow.outcome is model.Waiting) ||
            (flow is model.Approval && flow.outcome is model.Waiting));
    final tick = waitTick;
    if (!waiting || tick == null) {
      _waitTimer?.cancel();
      _waitTimer = null;
      return;
    }
    _waitTimer ??= Timer.periodic(tick, (_) => refresh());
  }

  /// Keeps the log's device and PC context in step with the snapshot, and notes when a session
  /// screen opens or closes.
  void _logContext(model.AppState next) {
    AppLog.setDevice(next.thisDevice.id);
    final pc = next.session?.pcId;
    if (pc == _loggedPc) return;
    if (pc != null) {
      AppLog.setContext(pc: pc);
      AppLog.info('AppController', 'Session started');
    } else {
      AppLog.info('AppController', 'Session ended');
      AppLog.setContext();
    }
    _loggedPc = pc;
  }

  /// Tells the controller whether the app is in the foreground; polling pauses in the background.
  void setForeground(bool value) {
    if (_foreground == value) return;
    _foreground = value;
    _schedulePresence();
  }

  bool get _listShown {
    final s = _core;
    return s != null && s.session == null && s.flow is! model.Enroll;
  }

  model.AppState _overlay(model.AppState s) {
    final presence = _presence;
    if (presence == null) return s;
    return model.AppState(
      thisDevice: s.thisDevice,
      host: s.host,
      flow: s.flow,
      session: s.session,
      settings: s.settings,
      pcs: [
        for (final pc in s.pcs)
          model.RemotePc(
            id: pc.id,
            name: pc.name,
            kind: pc.kind,
            relay: pc.relay,
            online: presence.online(pc.id) ?? false,
            lastMode: pc.lastMode,
            lastSeen: pc.lastSeen,
            allowed: pc.allowed,
            vouchRequest: pc.vouchRequest,
            problem: pc.problem,
            defaultMonitor: pc.defaultMonitor,
          ),
      ],
    );
  }

  /// Starts or stops the poll loop to match what is on screen.
  void _schedulePresence() {
    if (_presence == null || _disposed) return;
    if (!(_listShown && _foreground)) {
      _presenceTimer?.cancel();
      _presenceTimer = null;
      return;
    }
    if (_presenceTimer == null) {
      _presenceTimer = Timer.periodic(presenceInterval, (_) => _pollPresence());
      _pollPresence();
    }
  }

  Future<void> _pollPresence() async {
    final presence = _presence;
    final core = _core;
    if (presence == null || core == null || _polling || !_listShown || !_foreground) return;
    _polling = true;
    try {
      final changed = await presence.poll(core.pcs);
      final latest = _core;
      if (_disposed || !changed || latest == null) return;
      _state = _overlay(latest);
      notifyListeners();
    } finally {
      _polling = false;
    }
  }

  /// A live session makes its PC the last used one; a PC that is no longer in the list (forgotten
  /// here or elsewhere) is dropped. A try that failed never gets here as a live session.
  void _noteLastUsed(model.AppState next) {
    final session = next.session;
    String? id = _lastConnectedPcId;
    if (session != null && session.link is model.Live) {
      id = session.pcId;
    } else if (id != null && !next.pcs.any((pc) => pc.id == id)) {
      id = null;
    }
    if (id == _lastConnectedPcId) return;
    _lastConnectedPcId = id;
    unawaited(_lastUsed?.write(id) ?? Future<void>.value());
  }

  /// Sends [action] to the core. Its effect arrives as a later snapshot.
  Future<void> act(model.Action action) async {
    try {
      await _channel.act(jsonEncode(action.toJson()));
    } catch (e) {
      _error = e;
      // The action's class only: its fields can carry pairing codes and links.
      AppLog.error('AppController', 'The core refused an action', error: e, fields: {'action': action.runtimeType.toString()});
      notifyListeners();
    }
  }

  /// Hides the failure notice (a later good snapshot clears it too).
  void dismissError() {
    if (_error == null) return;
    _error = null;
    notifyListeners();
  }

  /// The stored key as portable text, for saving to a file.
  Future<String> exportKey({String? passphrase}) => _channel.exportKey(passphrase: passphrase);

  /// Whether an export asks for a passphrase to seal the file with.
  bool get sealsKeyExport => _channel.sealsExport;

  @override
  void dispose() {
    _disposed = true;
    _presenceTimer?.cancel();
    _waitTimer?.cancel();
    _subscription.cancel();
    incomingLink.dispose();
    super.dispose();
  }
}

/// The PC ID, the code and the relay as typed on the Add a PC form.
class PairDraft {
  const PairDraft({required this.pcId, required this.code, required this.relay});

  final String pcId;
  final String code;
  final String relay;
}
