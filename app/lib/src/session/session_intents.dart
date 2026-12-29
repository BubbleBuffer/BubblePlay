import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../model/model.dart' show Shortcut;
import 'session_keys.dart' show Modifier;
import 'session_pointer.dart' show TouchMode;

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

/// Fills the screen with the session, or gives it back.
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

/// Opens a downloaded file in another app (Android).
class OpenSavedIntent extends Intent {
  const OpenSavedIntent();
}

/// Shares a downloaded file (Android).
class ShareSavedIntent extends Intent {
  const ShareSavedIntent();
}

/// Downloads what the PC offers; the session echoes that it started.
class TakeOfferIntent extends Intent {
  const TakeOfferIntent();
}

/// Copies the PC's pending clipboard here; the session echoes once it lands.
class CopyClipboardIntent extends Intent {
  const CopyClipboardIntent();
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

/// Sends the chord at this place of the phone's Shortcuts menu and closes the menu.
class SendChordIntent extends ValueIntent {
  const SendChordIntent(this.index);

  final int index;

  @override
  List<Object?> get props => [index];
}

/// Opens the phone's keyboard over the session, or puts it away.
class ShowKeyboardIntent extends ValueIntent {
  const ShowKeyboardIntent(this.show);

  final bool show;

  @override
  List<Object?> get props => [show];
}

/// Sets a modifier of the key bar: off, on for the next key, or held down on the PC.
class SetModifierIntent extends ValueIntent {
  const SetModifierIntent(this.modifier, this.latch);

  final Modifier modifier;
  final KeyLatch latch;

  @override
  List<Object?> get props => [modifier, latch];
}

/// Points like a touchpad, or by touching the spot itself.
class SetTouchModeIntent extends ValueIntent {
  const SetTouchModeIntent(this.mode);

  final TouchMode mode;

  @override
  List<Object?> get props => [mode];
}

/// How far the cursor moves for a finger's movement in trackpad mode, 1 to 9.
class SetPointerSpeedIntent extends ValueIntent {
  const SetPointerSpeedIntent(this.speed);

  final int speed;

  @override
  List<Object?> get props => [speed];
}

/// Whether a tap clicks in trackpad mode.
class SetTapToClickIntent extends ValueIntent {
  const SetTapToClickIntent(this.on);

  final bool on;

  @override
  List<Object?> get props => [on];
}

/// Pastes the text on the phone's clipboard on the PC.
class PastePhoneClipboardIntent extends Intent {
  const PastePhoneClipboardIntent();
}
