import 'files_drop.dart';
import 'json_util.dart';

/// Which way a file goes.
enum FileDirection {
  up('Up'),
  down('Down');

  const FileDirection(this.wire);

  factory FileDirection.fromJson(Object? json) {
    final name = jsonString(json);
    for (final value in values) {
      if (value.wire == name) return value;
    }
    throw FormatException('Unknown FileDirection: $name');
  }

  final String wire;

  Object? toJson() => wire;
}

/// The web viewer's row states.
enum FileState {
  queued('Queued'),
  connecting('Connecting'),
  active('Active'),
  verifying('Verifying'),
  done('Done'),
  failed('Failed'),
  cancelled('Cancelled');

  const FileState(this.wire);

  factory FileState.fromJson(Object? json) {
    final name = jsonString(json);
    for (final value in values) {
      if (value.wire == name) return value;
    }
    throw FormatException('Unknown FileState: $name');
  }

  final String wire;

  /// Done, failed or cancelled: the row only waits to be dismissed.
  bool get finished =>
      this == FileState.done ||
      this == FileState.failed ||
      this == FileState.cancelled;

  Object? toJson() => wire;
}

/// Why a file goes to the PC: picked (saved in its Downloads), pasted with Ctrl+V (saved and
/// pasted there) or dropped on a spot of the PC's screen.
enum FilePurpose {
  save('Save'),
  paste('Paste'),
  drop('Drop');

  const FilePurpose(this.wire);

  factory FilePurpose.fromJson(Object? json) {
    final name = jsonString(json);
    for (final value in values) {
      if (value.wire == name) return value;
    }
    throw FormatException('Unknown FilePurpose: $name');
  }

  final String wire;

  Object? toJson() => wire;
}

/// One transfer row of the Files panel.
class FileRow {
  const FileRow({
    required this.id,
    required this.direction,
    required this.name,
    required this.size,
    required this.bytes,
    required this.state,
    this.error,
    this.purpose = FilePurpose.save,
    this.queued = 0,
  });

  factory FileRow.fromJson(Object? json) {
    final map = jsonMap(json);
    return FileRow(
      id: jsonInt(jsonField(map, 'id')),
      direction: FileDirection.fromJson(jsonField(map, 'direction')),
      name: jsonString(jsonField(map, 'name')),
      size: jsonInt(jsonField(map, 'size')),
      bytes: jsonInt(jsonField(map, 'bytes')),
      state: FileState.fromJson(jsonField(map, 'state')),
      error: jsonStringOrNull(map['error']),
      purpose: map['purpose'] == null
          ? FilePurpose.save
          : FilePurpose.fromJson(map['purpose']),
      queued: map['queued'] == null ? 0 : jsonInt(map['queued']),
    );
  }

  final int id;
  final FileDirection direction;
  final String name;
  final int size;

  /// Bytes the other side confirmed (upload) or this side received (download).
  final int bytes;
  final FileState state;

  /// The protocol's error code of a failed row.
  final String? error;

  /// Where an upload goes; a download is always a save.
  final FilePurpose purpose;

  /// How many files wait behind this one, where the platform has one row a direction (Android).
  final int queued;

  Object? toJson() => <String, Object?>{
        'id': id,
        'direction': direction.toJson(),
        'name': name,
        'purpose': purpose.toJson(),
        'size': size,
        'bytes': bytes,
        'state': state.toJson(),
        'error': error,
        if (queued > 0) 'queued': queued,
      };
}

/// The files the PC offers.
class FileOffer {
  const FileOffer({required this.count, required this.bytes});

  factory FileOffer.fromJson(Object? json) {
    final map = jsonMap(json);
    return FileOffer(
      count: jsonInt(jsonField(map, 'count')),
      bytes: jsonInt(jsonField(map, 'bytes')),
    );
  }

  final int count;
  final int bytes;

  Object? toJson() => <String, Object?>{'count': count, 'bytes': bytes};
}

/// What the Files button and panel show.
class FilesState {
  const FilesState({
    this.capable = false,
    this.available = false,
    this.status,
    this.offer,
    this.rows = const <FileRow>[],
    this.drag,
    this.dropProgress,
  });

  factory FilesState.fromJson(Object? json) {
    if (json == null) return const FilesState();
    final map = jsonMap(json);
    final offer = map['offer'];
    final drag = map['drag'];
    final progress = map['drop_progress'];
    return FilesState(
      capable: jsonBoolOr(map['capable'], false),
      available: jsonBoolOr(map['available'], false),
      status: jsonStringOrNull(map['status']),
      offer: offer == null ? null : FileOffer.fromJson(offer),
      rows: map['rows'] == null
          ? const <FileRow>[]
          : jsonListOf(map['rows'], FileRow.fromJson),
      drag: drag == null ? null : DragVeil.fromJson(drag),
      dropProgress: progress == null ? null : DropProgress.fromJson(progress),
    );
  }

  /// The host has file transfer: the strip has the Files button.
  final bool capable;

  /// Files can be sent and downloaded right now.
  final bool available;

  /// Why they cannot, as the web viewer words it.
  final String? status;
  final FileOffer? offer;
  final List<FileRow> rows;

  /// Files are being dragged over the window.
  final DragVeil? drag;

  /// A large drop is on its way or just ended.
  final DropProgress? dropProgress;

  /// A transfer is running or the PC offers files: the button asks for attention.
  bool get attention => offer != null || rows.any((row) => !row.state.finished);

  Object? toJson() => <String, Object?>{
        'capable': capable,
        'available': available,
        'status': status,
        'offer': offer?.toJson(),
        'rows': [for (final row in rows) row.toJson()],
        'drag': drag?.toJson(),
        'drop_progress': dropProgress?.toJson(),
      };
}

/// What the Files panel can ask for.
sealed class FileAction {
  const FileAction();

  factory FileAction.fromJson(Object? json) {
    final variant = JsonVariant.parse(json);
    switch (variant.name) {
      case 'Send':
        return SendFiles(
          jsonListOf(jsonField(jsonMap(variant.value), 'paths'), jsonString),
        );
      case 'Download':
        return const DownloadFiles();
      case 'DismissOffer':
        return const DismissOffer();
      case 'Cancel':
        return CancelFile(jsonInt(jsonField(jsonMap(variant.value), 'id')));
      case 'Dismiss':
        return DismissFile(jsonInt(jsonField(jsonMap(variant.value), 'id')));
      case 'CancelDrop':
        return const CancelDrop();
      case 'DismissDrop':
        return const DismissDrop();
    }
    throw FormatException('Unknown FileAction variant: ${variant.name}');
  }

  Object? toJson();
}

/// Send files (chosen in the system file picker) to the PC.
class SendFiles extends FileAction {
  const SendFiles(this.paths);

  final List<String> paths;

  @override
  Object? toJson() => <String, Object?>{
        'Send': <String, Object?>{'paths': paths},
      };
}

/// Download everything the PC offers.
class DownloadFiles extends FileAction {
  const DownloadFiles();

  @override
  Object? toJson() => 'Download';
}

/// Hide the offer chip.
class DismissOffer extends FileAction {
  const DismissOffer();

  @override
  Object? toJson() => 'DismissOffer';
}

/// Stop a running transfer.
class CancelFile extends FileAction {
  const CancelFile(this.id);

  final int id;

  @override
  Object? toJson() => <String, Object?>{
        'Cancel': <String, Object?>{'id': id},
      };
}

/// Remove a finished row.
class DismissFile extends FileAction {
  const DismissFile(this.id);

  final int id;

  @override
  Object? toJson() => <String, Object?>{
        'Dismiss': <String, Object?>{'id': id},
      };
}

/// Stop the large drop that is running.
class CancelDrop extends FileAction {
  const CancelDrop();

  @override
  Object? toJson() => 'CancelDrop';
}

/// Hide the card of the large drop that ended.
class DismissDrop extends FileAction {
  const DismissDrop();

  @override
  Object? toJson() => 'DismissDrop';
}

/// The panel's wording of a transfer's error code: the web viewer's `describeFileError`, and the
/// codes only the Android app has. An upload ([direction]) is read by this device, not the PC.
String describeFileError(String? code, [FileDirection direction = FileDirection.down]) {
  switch (code) {
    case 'unreadable' when direction == FileDirection.up:
      return 'This phone could not read the file.';
    case 'size-changed':
      return 'The file changed while sending.';
    case 'storage':
      return 'No room in Downloads.';
    case 'e2ee-refused':
      return 'The file failed its encryption checks; nothing was kept.';
    case 'batch-failed':
      return 'Another file of the same batch failed.';
    case 'hash-mismatch':
      return 'The file arrived damaged; nothing was kept.';
    case 'size-mismatch':
      return 'The file size changed during the transfer; nothing was kept.';
    case 'seq-gap':
    case 'unexpected':
      return 'The transfer got out of step; nothing was kept.';
    case 'too-large':
      return 'Larger than 2 GB, the limit per file.';
    case 'busy':
      return 'The PC is busy with another file.';
    case 'write-failed':
      return 'The PC could not save the file.';
    case 'save-failed':
      return 'This computer could not save the file.';
    case 'unreadable':
      return 'The PC could not read the file.';
    case 'unknown-offer':
      return 'The PC no longer offers this file.';
    case 'unannounced':
    case 'duplicate-batch':
      return 'The PC did not accept this transfer. Try again.';
    case 'unauthorized':
      return 'The PC did not authorize this download. Try again.';
    case 'offer-replaced':
      return 'The PC replaced these files. Try again.';
    case 'window-exceeded':
      return 'The PC sent more file data than this computer could save; the '
          'transfer was stopped.';
    case 'timeout':
      return 'The transfer stalled.';
    case 'not-confirmed':
      return 'Not confirmed';
    case 'unavailable':
    case 'no-peer':
    case 'not-ready':
      return 'The PC is not ready for files. Try again in a moment.';
    case 'version-mismatch':
      return 'The PC app and this app differ in version. Update the PC app or '
          'this app.';
    case 'connection':
    case 'disconnected':
      return 'The connection dropped; the transfer was stopped.';
    case 'too-many':
      return 'More than 64 files in one go.';
    case 'invalid-drop':
      return 'The file drop could not be prepared. Try again.';
    case 'drop-not-ready':
      return 'Wait for the PC stream to be ready, then drop again.';
    case 'drop-stale-view':
      return 'The PC view changed. Drop the files again at the new spot.';
    case 'drop-desktop-unavailable':
      return 'Wait for the PC desktop to return, then drop again.';
    case 'drop-timeout':
      return 'The PC app took too long to accept the files. Try again.';
    case 'drop-input-busy':
      return "Release the PC's keys and mouse buttons, then drop again.";
    case 'drop-target-moved':
    case 'drop-target-changed':
      return 'The drop target changed. Drop the files again.';
    case 'drop-interrupted':
      return 'PC input changed while sending. Drop the files again.';
    case 'drop-rejected':
      return 'The PC app did not accept these files. Try another drop area.';
    case 'drop-failed':
      return 'The PC could not complete the file drop.';
    case 'drop-unavailable':
      return 'File dropping is unavailable on the PC right now.';
    case 'drop-cancelled':
      return 'The file drop was cancelled.';
    case 'drop-superseded':
      return 'The PC kept waiting for an answer, so a newer drop replaced this one.';
    case 'drop-too-large':
      return 'The files exceed the 2 GB limit for one drop.';
    case null:
    case '':
      return 'Stopped.';
  }
  return 'Stopped ($code).';
}

/// Sizes as the web viewer writes them: B, KB, MB, GB, one decimal below 100.
String formatBytes(int bytes) {
  const units = ['B', 'KB', 'MB', 'GB'];
  var value = bytes.toDouble();
  var unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  final digits = unit == 0 || value >= 100 ? 0 : 1;
  return '${value.toStringAsFixed(digits)} ${units[unit]}';
}
