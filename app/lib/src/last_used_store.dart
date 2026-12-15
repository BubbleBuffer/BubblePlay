import 'dart:io';

import 'logging/app_log.dart';

/// The id of the PC a session last connected to, kept in one small file beside the app's other
/// data (the Windows viewer folder, Android's files directory), so the PC list can put its accent
/// and the relay prefill on that PC after a restart. The cores keep no time of last use.
class LastUsedStore {
  LastUsedStore(this._file);

  /// The store in [dir] (created on the first write).
  factory LastUsedStore.inDirectory(Directory dir) =>
      LastUsedStore(File('${dir.path}${Platform.pathSeparator}last-used-pc'));

  final File _file;

  /// The saved PC id; null when none, or when the file cannot be read.
  String? read() {
    try {
      final text = _file.readAsStringSync().trim();
      return text.isEmpty ? null : text;
    } on FileSystemException {
      return null;
    }
  }

  /// Saves [pcId], or forgets it when null. A failure is logged and otherwise ignored: the
  /// accent then only falls back to the list's own order.
  Future<void> write(String? pcId) async {
    try {
      if (pcId == null) {
        if (_file.existsSync()) await _file.delete();
        return;
      }
      await _file.parent.create(recursive: true);
      final tmp = File('${_file.path}.tmp');
      await tmp.writeAsString(pcId, flush: true);
      await tmp.rename(_file.path);
    } on FileSystemException catch (e) {
      AppLog.error('LastUsedStore', 'Could not save the last used PC', error: e);
    }
  }
}
