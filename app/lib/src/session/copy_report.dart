import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/services.dart' show Clipboard, ClipboardData;
import 'package:flutter/widgets.dart' hide Action, Flow;

/// Copies the diagnostics report to the clipboard.
class CopyReportIntent extends Intent {
  const CopyReportIntent();
}

/// The report's Copy button of Settings, Diagnostics. Its label says "Copied" for a moment, as the
/// web viewer's does, or "Not copied" when the clipboard refuses.
class CopyReportButton extends StatefulWidget {
  const CopyReportButton({super.key, required this.report});

  /// The report as it stands when the button is pressed.
  final String Function() report;

  @override
  State<CopyReportButton> createState() => _CopyReportButtonState();
}

class _CopyReportButtonState extends State<CopyReportButton> {
  String _label = _copyLabel;
  Timer? _reset;

  static const _copyLabel = 'Copy';

  @override
  void dispose() {
    _reset?.cancel();
    super.dispose();
  }

  Future<void> _copy() async {
    String label;
    try {
      await Clipboard.setData(ClipboardData(text: widget.report()));
      label = 'Copied';
    } catch (_) {
      label = 'Not copied';
    }
    if (!mounted) return;
    setState(() => _label = label);
    _reset?.cancel();
    _reset = Timer(const Duration(milliseconds: 1400), () {
      if (mounted) setState(() => _label = _copyLabel);
    });
  }

  @override
  Widget build(BuildContext context) => Actions(
        actions: {
          CopyReportIntent: IntentAction<CopyReportIntent>(
            (intent, context) => unawaited(_copy()),
          ),
        },
        child: Button.secondary(
          label: _label,
          semanticLabel: _label == _copyLabel ? 'Copy report' : null,
          intent: const CopyReportIntent(),
        ),
      );
}
