import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../model/model.dart';
import 'session_intents.dart';

/// What became of a file, or of asking for one.
enum FileNoticeKind {
  /// It goes once the PC is connected.
  waiting,
  unsupported,
  tooMany,
  uploaded,
  uploadedPartly,
  pasted,
  downloaded,
  failedUp,
  failedDown,
  noPicker,
  noApp,
}

/// One message of the platform about files; it shows for a moment.
@immutable
class FileNotice {
  const FileNotice(this.kind, {this.name = '', this.error, this.saved = 0, this.count = 0, this.id});

  final FileNoticeKind kind;
  final String name;
  final String? error;
  final int saved;
  final int count;

  /// The row of a finished download, for Open and Share.
  final int? id;

  String get title => switch (kind) {
        FileNoticeKind.waiting => 'Files will send when the PC is connected',
        FileNoticeKind.unsupported => "This PC's BubblePlay host can't receive files yet",
        FileNoticeKind.tooMany => 'Only the first 64 files are sent; $count left out',
        FileNoticeKind.uploaded when saved == 1 => 'Saved on the PC · on the PC clipboard',
        FileNoticeKind.uploaded => '$saved files saved on the PC · on the PC clipboard',
        FileNoticeKind.uploadedPartly => '$saved of $count files saved on the PC',
        FileNoticeKind.pasted => 'Pasted on the PC',
        FileNoticeKind.downloaded => 'Saved $name to Downloads',
        FileNoticeKind.failedUp => "Couldn't send $name",
        FileNoticeKind.failedDown => "Couldn't download $name",
        FileNoticeKind.noPicker => 'No file picker on this phone',
        FileNoticeKind.noApp => 'No app on this phone can open it',
      };

  String? get message => switch (kind) {
        FileNoticeKind.failedUp => describeFileError(error, FileDirection.up),
        FileNoticeKind.failedDown => describeFileError(error),
        _ => null,
      };
}

/// Files on a phone: the platform has the picker, the uploads, the downloads and who may open
/// them. Dart asks, and draws the rows of the snapshot. Null where the app picks paths itself.
abstract interface class SessionFiles {
  Stream<FileNotice> get notices;

  /// Asks for files in the phone's picker and sends them to the PC.
  Future<void> pick();

  /// Opens the finished download [id] in another app.
  Future<void> open(int id);

  /// Shares the finished download [id].
  Future<void> share(int id);
}

/// The Android side of [SessionFiles]: `bubbleplay/files` (`PhoneShare.kt`).
class MethodSessionFiles implements SessionFiles {
  MethodSessionFiles() {
    _channel.setMethodCallHandler(_call);
  }

  static const _channel = MethodChannel('bubbleplay/files');
  final _notices = StreamController<FileNotice>.broadcast();

  @override
  Stream<FileNotice> get notices => _notices.stream;

  Future<Object?> _call(MethodCall call) async {
    final at = call.arguments;
    if (call.method != 'notice' || at is! Map) return null;
    _notices.add(
      FileNotice(
        FileNoticeKind.values.byName(at['kind']! as String),
        name: at['name'] as String? ?? '',
        error: at['error'] as String?,
        saved: at['saved'] as int? ?? 0,
        count: at['count'] as int? ?? 0,
        id: at['id'] as int?,
      ),
    );
    return null;
  }

  @override
  Future<void> pick() => _channel.invokeMethod<void>('pick');

  @override
  Future<void> open(int id) => _channel.invokeMethod<void>('open', {'id': id});

  @override
  Future<void> share(int id) => _channel.invokeMethod<void>('share', {'id': id});
}

/// Open and Share of the finished download [id], answered by [files].
class SavedFileActions extends StatelessWidget {
  const SavedFileActions({super.key, required this.files, required this.id, this.done});

  final SessionFiles files;
  final int id;

  /// Called after either.
  final VoidCallback? done;

  void _run(Future<void> asked) {
    unawaited(asked.catchError((_) {}));
    done?.call();
  }

  @override
  Widget build(BuildContext context) => Actions(
        actions: {
          OpenSavedIntent: IntentAction<OpenSavedIntent>((intent, context) => _run(files.open(id))),
          ShareSavedIntent: IntentAction<ShareSavedIntent>((intent, context) => _run(files.share(id))),
        },
        child: const Wrap(
          spacing: Space.xs,
          children: [
            Button.quiet(label: 'Open', intent: OpenSavedIntent()),
            Button.quiet(label: 'Share', intent: ShareSavedIntent()),
          ],
        ),
      );
}

/// Shows the platform's file notices over [navigator], the newest in place of the one before.
class FileNotices {
  FileNotices(this.files, this.navigator) {
    _notices = files.notices.listen(_show);
  }

  final SessionFiles files;
  final GlobalKey<NavigatorState> navigator;
  late final StreamSubscription<FileNotice> _notices;
  ToastHandle? _toast;

  void _show(FileNotice notice) {
    final context = navigator.currentContext;
    if (context == null) return;
    _toast?.dismiss();
    _toast = showToast(
      context,
      // Twice as long when there is something to tap, as in the native app.
      duration: notice.id == null ? Motion.toast : Motion.toast * 2,
      margin: const EdgeInsets.fromLTRB(Space.md, Space.xxxl, Space.md, 0),
      builder: (context, progress) => ToastCard(
        title: notice.title,
        message: notice.message,
        progress: progress,
        content: switch (notice.id) {
          final id? => SavedFileActions(files: files, id: id, done: () => _toast?.dismiss()),
          null => null,
        },
      ),
    );
  }

  void dispose() => unawaited(_notices.cancel());
}
