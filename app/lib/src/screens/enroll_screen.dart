import 'dart:convert';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app.dart';
import '../app_intents.dart';
import '../app_tokens.dart';
import '../model/model.dart';
import 'key_export.dart';
import 'key_removal.dart';

/// The file this device stores its own key in. Its passphrase prompt is the unlock step, not an
/// import from another device.
const String ownKeyFileName = 'device-key.bpkey';

/// The name an exported key file is saved under.
const String exportedKeyFileName = 'bubbleplay-device-key.bpkey';

/// First run and key unlock: create a key, import a key file, enter a passphrase.
class EnrollScreen extends StatelessWidget {
  const EnrollScreen({super.key, required this.state, required this.step});

  final AppState state;
  final EnrollStep step;

  @override
  Widget build(BuildContext context) {
    final thisDevice = state.thisDevice;
    return switch (step) {
      Choose() => const _Choose(),
      Created() => _Created(
        deviceId: thisDevice.id,
        keyPath: thisDevice.keyPath,
      ),
      ImportUnlock(:final fileName, :final error) => _Unlock(
        fileName: fileName,
        error: error,
      ),
      ImportRefused(:final fileName, :final reason) => _Refused(
        fileName: fileName,
        reason: reason,
      ),
    };
  }
}

/// Picks a key file to import (see [importKeyFile]).
class ImportKeyFileIntent extends Intent {
  const ImportKeyFileIntent();
}

/// Reads a key file the person picks and hands its text to the core. Nothing is sent when the
/// person cancels the dialog.
Future<void> importKeyFile(BuildContext context) async {
  final env = AppScope.of(context);
  final file = await env.files.pick();
  if (file == null) return;
  final text = utf8.decode(await file.readAll(), allowMalformed: true);
  await env.controller.act(ImportKeyText(fileName: file.name, text: text));
}

/// The centred column every step sits in: 440 px on desktop, the full width with 16 px sides on a
/// phone.
class _StepPage extends StatelessWidget {
  const _StepPage({required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final compact = context.sizeClass.isCompact;
    final page = Center(
      child: SingleChildScrollView(
        padding: EdgeInsets.symmetric(
          horizontal: compact ? Layout.gutter : 0,
          vertical: compact ? Space.xl : Space.xxl,
        ),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: AppSizes.stepPage),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: children,
          ),
        ),
      ),
    );
    return Actions(
      actions: {
        ImportKeyFileIntent: IntentAction<ImportKeyFileIntent>(
          (intent, context) => importKeyFile(context),
        ),
      },
      child: compact ? SafeArea(child: page) : page,
    );
  }
}

/// No key yet: create one or import one from another device.
class _Choose extends StatelessWidget {
  const _Choose();

  @override
  Widget build(BuildContext context) {
    return _StepPage(
      children: [
        const SectionHeader(
          'Set up this device',
          subtitle:
              'This device needs a key: a new one, or a key file from another device.',
        ),
        const Gap(Space.xl),
        const Button.primary(
          label: 'Create',
          semanticLabel: 'Create key',
          intent: ActIntent(CreateKey()),
        ),
        const Gap(Space.sm),
        const Button.secondary(
          label: 'Import',
          semanticLabel: 'Import key file',
          intent: ImportKeyFileIntent(),
        ),
      ],
    );
  }
}

/// A new key was made: show its device ID, where it is stored, and how to keep a copy.
class _Created extends StatefulWidget {
  const _Created({required this.deviceId, required this.keyPath});

  final String deviceId;
  final String keyPath;

  @override
  State<_Created> createState() => _CreatedState();
}

class _CreatedState extends State<_Created> {
  /// Set once a key file was written, so the person knows the export happened.
  bool _saved = false;

  Future<void> _export() async {
    final saved = await exportKeyFile(context);
    if (!mounted) return;
    if (saved) setState(() => _saved = true);
  }

  @override
  Widget build(BuildContext context) {
    // A narrow window shows the ID and path smaller so they fit on one line.
    final compact = context.sizeClass.isCompact;
    return Actions(
      actions: {
        ExportKeyIntent: IntentAction<ExportKeyIntent>(
          (intent, context) => _export(),
        ),
      },
      child: _StepPage(
        children: [
          const SectionHeader(
            'Key created',
            subtitle: 'A copy of the key restores this device later.',
          ),
          const Gap(Space.xl),
          SectionLabel('Device ID'),
          const Gap(Space.sm),
          FittedBox(
            fit: BoxFit.scaleDown,
            alignment: Alignment.centerLeft,
            child: CodeDisplay(
              widget.deviceId,
              groups: const [4, 4, 4, 4],
              size: compact ? CodeDisplaySize.medium : CodeDisplaySize.large,
            ),
          ),
          const Gap(Space.xl),
          const SectionLabel('Stored at', icon: Ico.folder),
          const Gap(Space.sm),
          CopyableText(
            widget.keyPath,
            type: compact ? context.type.codeSmall : null,
          ),
          if (_saved) ...[
            const Gap(Space.xl),
            const NoticeBanner(
              kind: NoticeKind.info,
              message: 'Key file saved.',
            ),
          ],
          const Gap(Space.xl),
          const Button.primary(
            label: 'Continue',
            intent: ActIntent(CancelFlow()),
          ),
          const Gap(Space.sm),
          const Button.secondary(
            label: 'Export',
            semanticLabel: 'Export key',
            icon: Ico.copy,
            intent: ExportKeyIntent(),
          ),
        ],
      ),
    );
  }
}

/// Unlocks the key file with the passphrase typed so far.
class UnlockKeyIntent extends Intent {
  const UnlockKeyIntent();
}

/// A key file with a passphrase: the device's own stored key, or one imported from elsewhere.
class _Unlock extends StatefulWidget {
  const _Unlock({required this.fileName, this.error});

  final String fileName;
  final String? error;

  @override
  State<_Unlock> createState() => _UnlockState();
}

class _UnlockState extends State<_Unlock> {
  /// The only place the passphrase lives: it is never copied into state, a log or a Text.
  final TextEditingController _passphrase = TextEditingController();

  @override
  void initState() {
    super.initState();
    _passphrase.addListener(_changed);
  }

  @override
  void didUpdateWidget(_Unlock oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.fileName != widget.fileName) _passphrase.clear();
  }

  @override
  void dispose() {
    _passphrase.removeListener(_changed);
    _passphrase.dispose();
    super.dispose();
  }

  void _changed() => setState(() {});

  void _submit() {
    final text = _passphrase.text;
    if (text.isEmpty) return;
    final controller = AppScope.of(context).controller;
    _passphrase.clear();
    controller.act(UnlockImport(passphrase: text));
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final own = widget.fileName == ownKeyFileName;
    final error = widget.error;
    return Actions(
      actions: {
        UnlockKeyIntent: IntentAction<UnlockKeyIntent>(
          (intent, context) => _submit(),
          enabled: (intent) => _passphrase.text.isNotEmpty,
        ),
      },
      child: _StepPage(
        children: [
          SectionHeader(
            own ? 'Unlock your key' : 'Import key file',
            subtitle: own ? null : '${widget.fileName} is protected with a passphrase.',
          ),
          const Gap(Space.xl),
          if (error != null) ...[
            NoticeBanner(kind: NoticeKind.danger, message: error),
            const Gap(Space.lg),
          ],
          Field(
            controller: _passphrase,
            autofocus: true,
            obscured: true,
            placeholder: 'Passphrase',
            onSubmitted: (_) => _submit(),
          ),
          const Gap(Space.sm),
          Text(
            'The passphrase is only used on this device.',
            style: ts(
              context.type.uiSmall,
              colors.textTertiary,
              weight: Weight.regular,
            ),
          ),
          const Gap(Space.xl),
          const Button.primary(label: 'Unlock', intent: UnlockKeyIntent()),
          if (!own) ...[
            const Gap(Space.sm),
            const Button.secondary(
              label: 'Cancel',
              intent: ActIntent(CancelFlow()),
            ),
          ] else if (AppScope.of(context).passphrase != null) ...[
            const Gap(Space.sm),
            const RemoveKeyButton(), // for a passphrase that is lost
          ],
        ],
      ),
    );
  }
}

/// The file is not a usable key: say which file and why, and offer another one.
class _Refused extends StatelessWidget {
  const _Refused({required this.fileName, required this.reason});

  final String fileName;
  final String reason;

  @override
  Widget build(BuildContext context) {
    // The stored key could not be opened: it stays until it opens again or the person removes it.
    if (fileName == ownKeyFileName && AppScope.of(context).passphrase != null) {
      return _StepPage(
        children: [
          const SectionHeader("This device's key"),
          const Gap(Space.xl),
          NoticeBanner(kind: NoticeKind.danger, message: reason),
          const Gap(Space.xl),
          const Button.primary(label: 'Retry', intent: ActIntent(CancelFlow())),
          const Gap(Space.sm),
          const RemoveKeyButton(),
        ],
      );
    }
    return _StepPage(
      children: [
        const SectionHeader('Key file not accepted'),
        const Gap(Space.xl),
        NoticeBanner(kind: NoticeKind.danger, title: fileName, message: reason),
        const Gap(Space.xl),
        const Button.primary(
          label: 'Choose another',
          semanticLabel: 'Choose another file',
          intent: ImportKeyFileIntent(),
        ),
        const Gap(Space.sm),
        const Button.secondary(label: 'Back', intent: ActIntent(CancelFlow())),
      ],
    );
  }
}
