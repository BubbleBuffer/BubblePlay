import 'json_util.dart';

/// What the drop veil says while files are dragged over the window.
enum DragMode {
  /// Saved in the PC's Downloads.
  save('Save'),

  /// Dropped on the spot under the pointer.
  drop('Drop'),

  /// The stream cannot take a drop yet.
  blocked('Blocked');

  const DragMode(this.wire);

  factory DragMode.fromJson(Object? json) {
    final name = jsonString(json);
    for (final value in values) {
      if (value.wire == name) return value;
    }
    throw FormatException('Unknown DragMode: $name');
  }

  final String wire;

  Object? toJson() => wire;
}

/// Files dragged over the session window: how many items (folders too) and where the pointer is,
/// in physical pixels of the window.
class DragVeil {
  const DragVeil({
    required this.mode,
    required this.count,
    required this.x,
    required this.y,
  });

  factory DragVeil.fromJson(Object? json) {
    final map = jsonMap(json);
    return DragVeil(
      mode: DragMode.fromJson(jsonField(map, 'mode')),
      count: jsonInt(jsonField(map, 'count')),
      x: jsonDouble(jsonField(map, 'x')),
      y: jsonDouble(jsonField(map, 'y')),
    );
  }

  final DragMode mode;
  final int count;
  final double x;
  final double y;

  Object? toJson() => <String, Object?>{
        'mode': mode.toJson(),
        'count': count,
        'x': x,
        'y': y,
      };
}

/// Where a large drop stands.
enum DropPhase {
  sending('Sending'),

  /// Every byte is there; the PC app has not accepted the files yet.
  attaching('Attaching'),

  /// The PC app could not take the drop; the files are being saved in its Downloads instead.
  saving('Saving'),

  /// Every file was saved in the PC's Downloads instead.
  saved('Saved'),
  done('Done'),
  failed('Failed'),
  cancelled('Cancelled');

  const DropPhase(this.wire);

  factory DropPhase.fromJson(Object? json) {
    final name = jsonString(json);
    for (final value in values) {
      if (value.wire == name) return value;
    }
    throw FormatException('Unknown DropPhase: $name');
  }

  final String wire;

  Object? toJson() => wire;
}

/// A drop of 10 MB or more: the card the web viewer shows for it.
class DropProgress {
  const DropProgress({
    required this.phase,
    required this.terminal,
    required this.count,
    required this.bytes,
    required this.total,
    required this.saved,
    this.error,
  });

  factory DropProgress.fromJson(Object? json) {
    final map = jsonMap(json);
    return DropProgress(
      phase: DropPhase.fromJson(jsonField(map, 'phase')),
      terminal: jsonBool(jsonField(map, 'terminal')),
      count: jsonInt(jsonField(map, 'count')),
      bytes: jsonInt(jsonField(map, 'bytes')),
      total: jsonInt(jsonField(map, 'total')),
      saved: jsonInt(jsonField(map, 'saved')),
      error: jsonStringOrNull(map['error']),
    );
  }

  final DropPhase phase;

  /// Every file has finished: the card offers Dismiss instead of Cancel.
  final bool terminal;
  final int count;
  final int bytes;
  final int total;

  /// How many files were saved in the PC's Downloads after the PC app could not take the drop.
  final int saved;

  /// The error code of the first file that failed.
  final String? error;

  Object? toJson() => <String, Object?>{
        'phase': phase.toJson(),
        'terminal': terminal,
        'count': count,
        'bytes': bytes,
        'total': total,
        'saved': saved,
        'error': error,
      };
}
