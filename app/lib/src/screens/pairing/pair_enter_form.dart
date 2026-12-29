import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../../app.dart';
import '../../app_controller.dart';
import '../../app_intents.dart';
import '../../model/model.dart';
import '../../pairing/pairing_link.dart';
import '../../pairing/relay_address.dart';
import '../focus_field.dart';

/// Sends the pairing request typed or pasted into the form.
class _SubmitPairingIntent extends Intent {
  const _SubmitPairingIntent();
}

/// Reads the pairing link from the clipboard into the form.
class _PasteLinkIntent extends Intent {
  const _PasteLinkIntent();
}

/// Add a PC: a pairing link read into the PC ID, the one-time code and the relay, or the three
/// typed by hand. Whatever a link filled in stays editable. [initialRelay] is the relay of the PC
/// used last.
class PairEnterForm extends StatefulWidget {
  const PairEnterForm({
    super.key,
    this.error,
    this.errorKind = PairErrorKind.other,
    this.initialRelay = '',
  });

  final String? error;

  /// Why the last attempt failed; what the form keeps and focuses follows this, not the text.
  final PairErrorKind errorKind;
  final String initialRelay;

  @override
  State<PairEnterForm> createState() => _PairEnterFormState();
}

class _PairEnterFormState extends State<PairEnterForm> {
  final _link = TextEditingController();
  final _pcId = TextEditingController();
  final _code = TextEditingController();
  late final _relay = TextEditingController(text: widget.initialRelay);

  /// Set once a link was read, until the link text changes again.
  bool _linkRead = false;

  /// What is wrong with the link, or with the relay when Pair was pressed.
  String? _linkError;
  String? _relayError;

  // After a failed attempt the form comes back with what was typed; the wrong part gets the focus.
  bool _draftChecked = false;
  bool _focusCode = false;

  // The two fields stand side by side or below each other; turning the phone moves them, focus included.
  final _idSlot = GlobalKey();
  final _codeSlot = GlobalKey();

  /// Another app's pairing link filled the form: the person checks it and presses Pair.
  bool _filled = false;
  late final ValueNotifier<PairDraft?> _incoming;
  bool _focusRelay = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_draftChecked) return;
    _draftChecked = true;
    final controller = AppScope.of(context).controller;
    _incoming = controller.incomingLink..addListener(_fill);
    if (_incoming.value != null) {
      controller.pairDraft = null;
      _fill();
      return;
    }
    final draft = controller.pairDraft;
    final error = widget.error;
    if (draft == null || error == null) {
      controller.pairDraft = null;
      return;
    }
    _pcId.text = draft.pcId;
    _relay.text = draft.relay;
    switch (widget.errorKind) {
      case PairErrorKind.codeRefused:
        _focusCode = true;
      case PairErrorKind.relayUnreachable:
        _code.text = draft.code;
        _focusRelay = true;
      case PairErrorKind.other:
        _code.text = draft.code;
    }
    // The panel around the form holds the focus after the first frame, so the wrong field asks for it
    // once, then.
    if (_focusCode || _focusRelay) {
      final key = ValueKey(_focusCode ? 'pair.code' : 'pair.relay');
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) focusFirstField(context as Element, key: key);
      });
    }
  }

  /// Puts the parts of another app's pairing link in the fields, over what was there. It never pairs.
  void _fill() {
    final parts = _incoming.value;
    if (parts == null) return;
    _incoming.value = null;
    setState(() {
      _filled = _linkRead = true;
      _linkError = _relayError = null;
      _link.clear();
      _pcId.text = parts.pcId;
      _code.text = parts.code;
      _relay.text = parts.relay;
    });
  }

  @override
  void dispose() {
    _incoming.removeListener(_fill);
    _link.dispose();
    _pcId.dispose();
    _code.dispose();
    _relay.dispose();
    super.dispose();
  }

  bool get _ready =>
      codeCharacters(_pcId.text, pcIdGroups).length == 16 &&
      codeCharacters(_code.text, codeGroups).length == 10 &&
      _relay.text.trim().isNotEmpty;

  /// Reads [text] as a pairing link and fills the fields from it. A link that cannot be read
  /// leaves the fields as they are.
  void _linkChanged(String text) {
    final trimmed = text.trim();
    if (trimmed.isEmpty) {
      setState(() {
        _linkRead = false;
        _linkError = null;
      });
      return;
    }
    final result = parsePairingLink(trimmed);
    final link = result.link;
    setState(() {
      _linkRead = link != null;
      _linkError = result.error;
      _relayError = null;
      if (link != null) {
        _pcId.text = link.pcId;
        _code.text = link.code;
        if (link.relay case final relay?) _relay.text = relayDisplay(relay);
      }
    });
  }

  Future<void> _paste() async {
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    if (!mounted) return;
    final text = data?.text ?? '';
    _link.text = text;
    if (text.trim().isEmpty) {
      setState(() {
        _linkRead = false;
        _linkError = 'The clipboard holds no pairing link.';
      });
      return;
    }
    _linkChanged(text);
  }

  void _submit() {
    if (!_ready) return;
    final relay = normaliseRelay(_relay.text);
    final origin = relay.origin;
    if (origin == null) {
      setState(() => _relayError = relay.error);
      return;
    }
    setState(() => _relayError = null);
    AppScope.of(context).controller.pairDraft = PairDraft(
      pcId: _pcId.text,
      code: _code.text,
      relay: _relay.text,
    );
    // The fields are what is sent, so what the person corrected after a paste is what counts.
    unawaited(
      AppScope.of(context).controller.act(
        SubmitPairing(
          pcId: formatCode(_pcId.text, pcIdGroups),
          code: formatCode(_code.text, codeGroups),
          relay: origin,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final error = widget.error;
    final stacked =
        context.sizeClass.isCompact ||
        MediaQuery.textScalerOf(context).scale(1) > 1.3;
    final idField = _labelled(
      key: _idSlot,
      'PC ID',
      Semantics(
        identifier: 'pair.pc-id',
        child: CodeField(
          key: const ValueKey('pair.pc-id'),
          controller: _pcId,
          groups: pcIdGroups,
          placeholder: 'XXXX-XXXX-XXXX-XXXX',
          semanticLabel: 'PC ID',
        ),
      ),
    );
    final codeField = _labelled(
      key: _codeSlot,
      'One-time code',
      Semantics(
        identifier: 'pair.code',
        child: CodeField(
          key: const ValueKey('pair.code'),
          controller: _code,
          groups: codeGroups,
          placeholder: 'XXXXX-XXXXX',
          semanticLabel: 'One-time code',
          autofocus: _focusCode,
        ),
      ),
    );
    // The Paste button reads the clipboard when it is pressed, so a link copied after the form opened works.
    return Actions(
      actions: {
        _PasteLinkIntent: IntentAction<_PasteLinkIntent>(
          (intent, context) => unawaited(_paste()),
        ),
      },
      child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          children: [
            const Expanded(child: SectionLabel('Pairing link')),
            if (_linkRead)
              const StatusPill('Link read', kind: StatusKind.online),
          ],
        ),
        const Gap(Space.xs),
        Row(
          children: [
            Expanded(
              child: Semantics(
                identifier: 'pair.link',
                child: Field(
                  key: const ValueKey('pair.link'),
                  controller: _link,
                  mono: true,
                  autofocus: !_focusCode && !_focusRelay && !_filled,
                  placeholder: 'Paste the pairing link',
                  onChanged: _linkChanged,
                ),
              ),
            ),
            const Gap(Space.xs),
            IntrinsicWidth(
              child: Button.quiet(
                label: 'Paste',
                key: const ValueKey('pair.paste'),
                icon: Ico.clipboardPaste,
                intent: const _PasteLinkIntent(),
              ),
            ),
          ],
        ),
        if (_linkError case final message?) ...[
          const Gap(Space.md),
          NoticeBanner(
            kind: NoticeKind.danger,
            title: 'Link not read',
            message: message,
          ),
        ],
        const Gap(Space.lg),
        const _OrByHand(),
        const Gap(Space.lg),
        if (stacked) ...[
          idField,
          const Gap(Space.md),
          codeField,
        ] else
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(flex: 3, child: idField),
              const Gap(Space.md),
              Expanded(flex: 2, child: codeField),
            ],
          ),
        const Gap(Space.md),
        _labelled(
          'Relay',
          Semantics(
            identifier: 'pair.relay',
            child: Field(
              key: const ValueKey('pair.relay'),
              controller: _relay,
              mono: true,
              autofocus: _focusRelay,
              placeholder: 'relay.example',
              onChanged: (_) => setState(() => _relayError = null),
              onSubmitted: (_) => _submit(),
            ),
          ),
        ),
        if (_relayError ?? error case final message?) ...[
          const Gap(Space.lg),
          NoticeBanner(
            kind: NoticeKind.danger,
            title: _relayError == null
                ? 'Pairing did not start'
                : 'Relay address',
            message: message,
          ),
        ],
        const Gap(Space.xl),
        _buttons(),
      ],
    ),
    );
  }

  Widget _labelled(String label, Widget field, {Key? key}) => Column(
    key: key,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [SectionLabel(label), const Gap(Space.xs), field],
  );

  /// Pair stays disabled (no enabled Action) until the ID, the code and the relay are in.
  Widget _buttons() => ListenableBuilder(
    listenable: Listenable.merge([_pcId, _code, _relay]),
    builder: (context, _) => Actions(
      actions: {
        _SubmitPairingIntent: IntentAction<_SubmitPairingIntent>(
          (intent, context) => _submit(),
          enabled: (intent) => _ready,
        ),
      },
      child: Row(
        children: [
          const Expanded(
            child: Button.primary(
              key: ValueKey('pair.submit'),
              label: 'Pair',
              intent: _SubmitPairingIntent(),
              expand: true,
            ),
          ),
          if (!context.sizeClass.isCompact) ...[
            const Gap(Space.sm),
            const Button.secondary(
              key: ValueKey('pair.cancel'),
              label: 'Cancel',
              intent: ActIntent(CancelFlow()),
            ),
          ],
        ],
      ),
    ),
  );
}

/// "or by hand", between the link and the fields.
class _OrByHand extends StatelessWidget {
  const _OrByHand();

  @override
  Widget build(BuildContext context) => Row(
    children: [
      const Expanded(child: HLine()),
      const Gap(Space.md),
      Text(
        'or by hand',
        style: ts(context.type.uiSmall, context.colors.textTertiary),
      ),
      const Gap(Space.md),
      const Expanded(child: HLine()),
    ],
  );
}
