import 'common.dart';
import 'files.dart';
import 'json_util.dart';
import 'secure.dart';
import 'view_parts.dart';

/// The live session with a remote PC, when connected (or reconnecting).
class Session {
  const Session({
    required this.pcId,
    required this.pcName,
    required this.mode,
    required this.rttMs,
    required this.monitors,
    required this.monitor,
    this.monitorPending = false,
    this.monitorError,
    required this.quality,
    this.qualityControlsAvailable = false,
    this.followWindowAvailable = false,
    this.followWindow = false,
    required this.audio,
    this.audioControlsAvailable = false,
    this.clipboardPending = false,
    this.files = const FilesState(),
    required this.captured,
    this.released = false,
    required this.link,
    this.notice,
    this.secure,
    this.crop,
    this.cursor,
    required this.stats,
  });

  factory Session.fromJson(Object? json) {
    final map = jsonMap(json);
    final notice = map['notice'];
    return Session(
      pcId: jsonString(jsonField(map, 'pc_id')),
      pcName: jsonString(jsonField(map, 'pc_name')),
      mode: StreamMode.fromJson(jsonField(map, 'mode')),
      rttMs: jsonInt(jsonField(map, 'rtt_ms')),
      monitors: jsonListOf(jsonField(map, 'monitors'), Monitor.fromJson),
      monitor: jsonInt(jsonField(map, 'monitor')),
      monitorPending: jsonBoolOr(map['monitor_pending'], false),
      monitorError: jsonStringOrNull(map['monitor_error']),
      quality: Quality.fromJson(jsonField(map, 'quality')),
      qualityControlsAvailable:
          jsonBoolOr(map['quality_controls_available'], false),
      followWindowAvailable:
          jsonBoolOr(map['follow_window_available'], false),
      followWindow: jsonBoolOr(map['follow_window'], false),
      audio: jsonBool(jsonField(map, 'audio')),
      audioControlsAvailable:
          jsonBoolOr(map['audio_controls_available'], false),
      clipboardPending: jsonBoolOr(map['clipboard_pending'], false),
      files: FilesState.fromJson(map['files']),
      captured: jsonBool(jsonField(map, 'captured')),
      released: jsonBoolOr(map['released'], false),
      link: Link.fromJson(jsonField(map, 'link')),
      notice: notice == null ? null : SessionNotice.fromJson(notice),
      secure: map['secure'] == null ? null : SecureDesktop.fromJson(map['secure']),
      crop: map['crop'] == null ? null : SharpCrop.fromJson(map['crop']),
      cursor: map['cursor'] == null ? null : CursorAt.fromJson(map['cursor']),
      stats: Stats.fromJson(jsonField(map, 'stats')),
    );
  }

  final String pcId;
  final String pcName;
  final StreamMode mode;
  final int rttMs;
  final List<Monitor> monitors;

  /// The index into [monitors] of the monitor being streamed.
  final int monitor;

  /// A monitor pick is waiting for the host to switch.
  final bool monitorPending;

  /// The last monitor pick the host refused or failed, as shown to the user.
  final String? monitorError;
  final Quality quality;

  /// Whether the quality picker can change anything here.
  final bool qualityControlsAvailable;

  /// The host can follow the window the person is working in (the web viewer's switch).
  final bool followWindowAvailable;

  /// Following is on, as the host last said.
  final bool followWindow;
  final bool audio;

  /// Whether the audio toggle can change anything here.
  final bool audioControlsAvailable;

  /// The PC sent a clipboard that is not on this computer yet (the web viewer's "Copy remote
  /// clipboard" button).
  final bool clipboardPending;

  /// File transfer with the PC: the offer, the transfers and whether they can start.
  final FilesState files;

  /// Input capture is running.
  final bool captured;

  /// The release chord was used: the pointer stays free until the chord is used again.
  final bool released;
  final Link link;
  final SessionNotice? notice;

  /// The secure desktop on screen and what this viewer may do there; null when none is.
  final SecureDesktop? secure;

  /// The picture on screen is this part of the desktop (sharp zoom); null is the whole desktop.
  final SharpCrop? crop;

  /// The PC's cursor, when it shows one on the picture.
  final CursorAt? cursor;
  final Stats stats;

  Object? toJson() => <String, Object?>{
        'pc_id': pcId,
        'pc_name': pcName,
        'mode': mode.toJson(),
        'rtt_ms': rttMs,
        'monitors': [for (final monitor in monitors) monitor.toJson()],
        'monitor': monitor,
        'monitor_pending': monitorPending,
        'monitor_error': monitorError,
        'quality': quality.toJson(),
        'quality_controls_available': qualityControlsAvailable,
        'follow_window_available': followWindowAvailable,
        'follow_window': followWindow,
        'audio': audio,
        'audio_controls_available': audioControlsAvailable,
        'clipboard_pending': clipboardPending,
        'files': files.toJson(),
        'captured': captured,
        'released': released,
        'link': link.toJson(),
        'notice': notice?.toJson(),
        'secure': secure?.toJson(),
        'crop': crop?.toJson(),
        'cursor': cursor?.toJson(),
        'stats': stats.toJson(),
      };
}

/// One of the host's monitors, for the picker and the monitor map.
class Monitor {
  const Monitor({
    this.selector = '',
    required this.name,
    required this.width,
    required this.height,
    required this.refreshHz,
    required this.x,
    required this.y,
    required this.primary,
  });

  factory Monitor.fromJson(Object? json) {
    final map = jsonMap(json);
    return Monitor(
      selector: jsonStringOrNull(map['selector']) ?? '',
      name: jsonString(jsonField(map, 'name')),
      width: jsonInt(jsonField(map, 'width')),
      height: jsonInt(jsonField(map, 'height')),
      refreshHz: jsonInt(jsonField(map, 'refresh_hz')),
      x: jsonInt(jsonField(map, 'x')),
      y: jsonInt(jsonField(map, 'y')),
      primary: jsonBool(jsonField(map, 'primary')),
    );
  }

  /// The host's id for this monitor, sent back when it is picked.
  final String selector;
  final String name;
  final int width;
  final int height;
  final int refreshHz;

  /// Position in the host's desktop, for the monitor map.
  final int x;
  final int y;
  final bool primary;

  Object? toJson() => <String, Object?>{
        'selector': selector,
        'name': name,
        'width': width,
        'height': height,
        'refresh_hz': refreshHz,
        'x': x,
        'y': y,
        'primary': primary,
      };
}

/// The stream's quality preset, as the web viewer names them.
enum Quality {
  auto('Auto', 'Auto'),
  high('High', 'High'),
  balanced('Balanced', 'Balanced'),
  saver('Saver', 'Data Saver');

  const Quality(this.wire, this.label);

  /// The name serde writes.
  final String wire;

  /// What the person reads.
  final String label;

  static Quality fromJson(Object? json) {
    for (final value in values) {
      if (value.wire == json) return value;
    }
    throw FormatException('Unknown Quality: $json');
  }

  String toJson() => wire;
}

/// How fast the wheel scrolls on the PC.
enum ScrollSpeed {
  slow('Slow', 'Slow'),
  normal('Normal', 'Normal'),
  fast('Fast', 'Fast'),
  fastest('Fastest', 'Fastest');

  const ScrollSpeed(this.wire, this.label);

  /// The name serde writes.
  final String wire;

  /// What the person reads.
  final String label;

  static ScrollSpeed fromJson(Object? json) {
    for (final value in values) {
      if (value.wire == json) return value;
    }
    throw FormatException('Unknown ScrollSpeed: $json');
  }

  String toJson() => wire;
}

/// A chord of the Shortcuts menu, in the web viewer's order.
enum Shortcut {
  closeTab('CloseTab', 'Close tab', 'Ctrl+W'),
  newTab('NewTab', 'New tab', 'Ctrl+T'),
  newWindow('NewWindow', 'New window', 'Ctrl+N'),
  reopenTab('ReopenTab', 'Reopen closed tab', 'Ctrl+Shift+T'),
  switchWindow('SwitchWindow', 'Switch window', 'Alt+Tab'),
  closeWindow('CloseWindow', 'Close window', 'Alt+F4'),
  startMenu('StartMenu', 'Start menu', 'Win'),
  showDesktop('ShowDesktop', 'Show desktop', 'Win+D'),
  taskManager('TaskManager', 'Task Manager', 'Ctrl+Shift+Esc');

  const Shortcut(this.wire, this.label, this.chord);

  /// The name serde writes.
  final String wire;

  /// What the person reads, and the keys it sends.
  final String label;
  final String chord;

  static Shortcut fromJson(Object? json) {
    for (final value in values) {
      if (value.wire == json) return value;
    }
    throw FormatException('Unknown Shortcut: $json');
  }

  String toJson() => wire;
}

/// What the viewer keeps between sessions (the web viewer's saved settings).
class ViewerSettings {
  const ViewerSettings({
    this.quality = Quality.high,
    this.keyboardLock = true,
    this.clipboardAutoCopy = true,
    this.scrollSpeed = ScrollSpeed.normal,
    this.defaultMonitor,
    this.followWindow = false,
  });

  /// A missing or short object (an older core) gives the defaults.
  factory ViewerSettings.fromJson(Object? json) {
    if (json == null) return const ViewerSettings();
    final map = jsonMap(json);
    return ViewerSettings(
      quality: map['quality'] == null
          ? Quality.high
          : Quality.fromJson(map['quality']),
      keyboardLock: jsonBoolOr(map['keyboard_lock'], true),
      clipboardAutoCopy: jsonBoolOr(map['clipboard_auto_copy'], true),
      scrollSpeed: map['scroll_speed'] == null
          ? ScrollSpeed.normal
          : ScrollSpeed.fromJson(map['scroll_speed']),
      defaultMonitor: jsonStringOrNull(map['default_monitor']),
      followWindow: jsonBoolOr(map['follow_window'], false),
    );
  }

  final Quality quality;

  /// Capture the system shortcuts while the window fills the screen.
  final bool keyboardLock;

  /// Copy what the PC copies to this device's clipboard.
  final bool clipboardAutoCopy;
  final ScrollSpeed scrollSpeed;

  /// The selector of the monitor new sessions start on; null leaves it to the PC.
  final String? defaultMonitor;
  final bool followWindow;

  Object? toJson() => <String, Object?>{
        'quality': quality.toJson(),
        'keyboard_lock': keyboardLock,
        'clipboard_auto_copy': clipboardAutoCopy,
        'scroll_speed': scrollSpeed.toJson(),
        'default_monitor': defaultMonitor,
        'follow_window': followWindow,
      };
}

/// The state of the connection to the host.
sealed class Link {
  const Link();

  factory Link.fromJson(Object? json) {
    final variant = JsonVariant.parse(json);
    switch (variant.name) {
      case 'Live':
        return const Live();
      case 'Reconnecting':
        {
          final map = jsonMap(variant.value);
          return Reconnecting(
            attempt: jsonInt(jsonField(map, 'attempt')),
            secs: jsonInt(jsonField(map, 'secs')),
          );
        }
    }
    throw FormatException('Unknown Link variant: ${variant.name}');
  }

  Object? toJson();
}

/// The stream is up.
class Live extends Link {
  const Live();

  @override
  Object? toJson() => 'Live';
}

/// The stream dropped and is being re-established.
class Reconnecting extends Link {
  const Reconnecting({required this.attempt, required this.secs});

  final int attempt;
  final int secs;

  @override
  Object? toJson() => <String, Object?>{
        'Reconnecting': <String, Object?>{'attempt': attempt, 'secs': secs},
      };
}

/// Something the PC wants the user to know about the session.
enum SessionNotice {
  /// Input to an elevated window is blocked until Admin mode is on.
  adminRequired('AdminRequired'),

  /// UAC prompt or sign-in screen on the PC.
  secureDesktop('SecureDesktop'),

  /// The PC's Admin mode helper is not answering.
  adminUnavailable('AdminUnavailable');

  const SessionNotice(this.wire);

  /// The name serde writes.
  final String wire;

  static SessionNotice fromJson(Object? json) {
    for (final value in values) {
      if (value.wire == json) return value;
    }
    throw FormatException('Unknown SessionNotice: $json');
  }

  String toJson() => wire;
}

/// The numbers under the session's stats panel.
class Stats {
  const Stats({
    required this.resolution,
    required this.fps,
    required this.bitrateMbps,
    required this.rttMs,
    required this.decodeMs,
    required this.dropped,
    required this.transport,
    required this.codec,
    required this.frameMs,
    this.encryption = '',
    this.route = '',
    this.jitterMs = 0,
    this.lossPercent = 0,
  });

  factory Stats.fromJson(Object? json) {
    final map = jsonMap(json);
    return Stats(
      resolution: jsonString(jsonField(map, 'resolution')),
      fps: jsonDouble(jsonField(map, 'fps')),
      bitrateMbps: jsonDouble(jsonField(map, 'bitrate_mbps')),
      rttMs: jsonInt(jsonField(map, 'rtt_ms')),
      decodeMs: jsonDouble(jsonField(map, 'decode_ms')),
      dropped: jsonInt(jsonField(map, 'dropped')),
      transport: jsonString(jsonField(map, 'transport')),
      codec: jsonString(jsonField(map, 'codec')),
      frameMs: jsonListOf(jsonField(map, 'frame_ms'), jsonDouble),
      encryption: jsonStringOrNull(map['encryption']) ?? '',
      route: jsonStringOrNull(map['route']) ?? '',
      jitterMs: map['jitter_ms'] == null ? 0 : jsonDouble(map['jitter_ms']),
      lossPercent:
          map['loss_percent'] == null ? 0 : jsonDouble(map['loss_percent']),
    );
  }

  final String resolution;
  final double fps;
  final double bitrateMbps;
  final int rttMs;
  final double decodeMs;
  final int dropped;
  final String transport;
  final String codec;

  /// Recent frame times in ms, oldest first, for the sparkline.
  final List<double> frameMs;

  /// "End to end" or "Relay can read"; empty when unknown (the row is then not shown).
  final String encryption;

  /// How the media travels: the ICE pair of a WebRTC stream (`host->srflx`); empty over WSS.
  final String route;

  /// Jitter of the video packets in ms; 0 when the stream is not WebRTC.
  final double jitterMs;

  /// Share of video packets lost since the stream started, in percent; 0 when not WebRTC.
  final double lossPercent;

  Object? toJson() => <String, Object?>{
        'resolution': resolution,
        'fps': fps,
        'bitrate_mbps': bitrateMbps,
        'rtt_ms': rttMs,
        'decode_ms': decodeMs,
        'dropped': dropped,
        'transport': transport,
        'codec': codec,
        'frame_ms': [for (final ms in frameMs) ms],
        'encryption': encryption,
        'route': route,
        'jitter_ms': jitterMs,
        'loss_percent': lossPercent,
      };
}
