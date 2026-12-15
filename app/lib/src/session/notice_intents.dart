import 'package:flutter/widgets.dart';

/// Deny on the secure-desktop notice: asks the PC to close the prompt. Unavailable while the
/// PC has not answered the last request.
class DenyPromptIntent extends Intent {
  const DenyPromptIntent();
}

/// Puts the picture back to its normal size (the strip's "Reset zoom").
class ResetZoomIntent extends Intent {
  const ResetZoomIntent();
}
