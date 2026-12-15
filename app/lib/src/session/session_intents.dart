import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../model/model.dart' show Shortcut;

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

/// Opens the Shortcuts menu.
class OpenShortcutsIntent extends Intent {
  const OpenShortcutsIntent();
}

/// Opens the Files panel.
class OpenFilesIntent extends Intent {
  const OpenFilesIntent();
}

/// Asks for files in the system file dialog and sends them to the PC.
class ChooseFilesIntent extends Intent {
  const ChooseFilesIntent();
}

/// Sends one chord of the Shortcuts menu and closes the menu.
class SendShortcutIntent extends ValueIntent {
  const SendShortcutIntent(this.shortcut);

  final Shortcut shortcut;

  @override
  List<Object?> get props => [shortcut.wire];
}
