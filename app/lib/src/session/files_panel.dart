import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import 'session_files.dart';
import 'session_intents.dart';

/// The Files panel, in the web viewer's places and words: the offer chip, one row per transfer
/// with its progress, and "Choose". Its state is the session's, so it follows the
/// transfers while it is open.
Future<void> openFiles(BuildContext context) => showModalPanel<void>(
      context,
      (panel) => const _FilesPanel(),
      width: AppSizes.settingsWidth,
      shrink: true,
    );

/// Asks for files and sends them to the PC: in the phone's own picker, or the system's file dialog.
Future<void> chooseFiles(BuildContext context) async {
  final env = AppScope.of(context);
  if (env.phoneFiles case final phone?) return phone.pick().catchError((_) {});
  final picked = await env.files.pickMany();
  final paths = [for (final file in picked) ?file.path];
  if (context.mounted && paths.isNotEmpty) unawaited(env.controller.act(Files(SendFiles(paths))));
}

/// "2 files from PC · 3.0 MB".
String _offerText(FileOffer offer) =>
    '${offer.count} ${offer.count == 1 ? 'file' : 'files'} from PC · ${formatBytes(offer.bytes)}';

/// The PC's offer over the picture of a phone, where the strip is usually closed.
Widget offerNotice(FileOffer offer) => NoticeBanner(
      message: _offerText(offer),
      intent: const ActIntent(Files(DismissOffer())),
      actions: const [Button.secondary(label: 'Download', intent: TakeOfferIntent())],
    );

class _FilesPanel extends StatelessWidget {
  const _FilesPanel();

  @override
  Widget build(BuildContext context) {
    final env = AppScope.of(context);
    return ListenableBuilder(
      listenable: env.controller,
      builder: (context, _) {
        final files = env.controller.state?.session?.files ?? const FilesState();
        final offer = files.offer;
        return SingleChildScrollView(
          padding: const EdgeInsets.all(Space.xl),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      'Files',
                      style: ts(context.type.h3, context.colors.textPrimary),
                    ),
                  ),
                  const Button.icon(
                    Ico.close,
                    semanticLabel: 'Close files',
                    intent: DismissIntent(),
                  ),
                ],
              ),
              const Gap(Space.md),
              if (files.status case final status?)
                Text(
                  status,
                  style: ts(context.type.uiSmall, context.colors.textPrimary),
                ),
              if (files.available) ...[
                const MenuItem(
                  label: 'Send files',
                  icon: Ico.upload,
                  intent: ChooseFilesIntent(),
                ),
                if (offer != null) _OfferChip(offer: offer),
                for (final row in files.rows) _FileRowView(row: row),
              ],
            ],
          ),
        );
      },
    );
  }
}

class _OfferChip extends StatelessWidget {
  const _OfferChip({required this.offer});

  final FileOffer offer;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: Space.xs),
      child: Row(
        children: [
          Expanded(
            child: Text(
              _offerText(offer),
              style: ts(context.type.uiSmall, context.colors.textPrimary),
            ),
          ),
          const Button.quiet(
            label: 'Download',
            intent: ActIntent(Files(DownloadFiles())),
          ),
          const Button.icon(
            Ico.close,
            semanticLabel: 'Hide the files offered by the PC',
            intent: ActIntent(Files(DismissOffer())),
          ),
        ],
      ),
    );
  }
}

class _FileRowView extends StatelessWidget {
  const _FileRowView({required this.row});

  final FileRow row;

  /// The web viewer's `statusText`.
  String get _status {
    final up = row.direction == FileDirection.up;
    switch (row.state) {
      case FileState.queued:
        return up ? 'Waiting to send' : 'Waiting to download';
      case FileState.connecting:
        return 'Connecting to the PC…';
      case FileState.active:
        return '${formatBytes(row.bytes)} of ${formatBytes(row.size)} · '
            '${up ? 'sending to PC' : 'downloading'}${row.queued > 0 ? ' · ${row.queued} more waiting' : ''}';
      case FileState.verifying:
        return up && row.purpose == FilePurpose.drop
            ? 'Waiting for the PC app to accept…'
            : 'Checking the file…';
      case FileState.done:
        if (!up) return 'Downloaded';
        return switch (row.purpose) {
          FilePurpose.drop => 'Dropped on PC',
          FilePurpose.paste => 'Saved and pasted on the PC',
          FilePurpose.save => 'Saved in Downloads\\BubblePlay',
        };
      case FileState.cancelled:
        return row.purpose == FilePurpose.drop
            ? 'File drop cancelled'
            : 'Cancelled; nothing was kept';
      case FileState.failed:
        return describeFileError(row.error, row.direction);
    }
  }

  double get _fraction {
    if (row.size <= 0) return row.state == FileState.done ? 1 : 0;
    return (row.bytes / row.size).clamp(0, 1).toDouble();
  }

  @override
  Widget build(BuildContext context) {
    final c = context.colors;
    final phone = AppScope.of(context).phoneFiles;
    final failed = row.state == FileState.failed;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: Space.xs),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  row.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: ts(context.type.uiSmall, c.textPrimary),
                ),
              ),
              if (row.state.finished)
                Button.quiet(label: 'Dismiss', intent: ActIntent(Files(DismissFile(row.id))))
              else
                Button.quiet(label: 'Cancel', intent: ActIntent(Files(CancelFile(row.id)))),
            ],
          ),
          const Gap(Space.xxs),
          if (!row.state.finished) ...[
            ProgressBar(
              value: _fraction,
              semanticLabel: '${row.name} progress',
              color: failed ? c.palette.dangerInk : null,
            ),
            const Gap(Space.xxs),
          ],
          Text(
            _status,
            style: ts(context.type.uiSmall, failed ? c.palette.dangerInk : c.textSecondary),
          ),
          if (phone != null && row.direction == FileDirection.down && row.state == FileState.done)
            SavedFileActions(files: phone, id: row.id),
        ],
      ),
    );
  }
}
