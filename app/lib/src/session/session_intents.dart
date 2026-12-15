import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

/// Opens or closes the strip of session controls.
class ToggleStripIntent extends Intent {
  const ToggleStripIntent();
}

/// Opens the display picker.
class PickDisplayIntent extends Intent {
  const PickDisplayIntent();
}

/// Picks the monitor with this selector in the display picker.
class SelectDisplayIntent extends ValueIntent {
  const SelectDisplayIntent(this.selector);

  final String selector;

  @override
  List<Object?> get props => [selector];
}

/// Turns the stream's sound on or off here; unavailable while there is no player to mute.
class ToggleAudioIntent extends Intent {
  const ToggleAudioIntent();
}

/// Fills the screen with the session, or gives the window back (Windows).
class ToggleFullscreenIntent extends Intent {
  const ToggleFullscreenIntent();
}

/// Opens the session's settings.
class OpenSessionSettingsIntent extends Intent {
  const OpenSessionSettingsIntent();
}

/// Shows or hides the stream metrics.
class ToggleDiagnosticsIntent extends Intent {
  const ToggleDiagnosticsIntent();
}
