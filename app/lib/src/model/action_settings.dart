part of 'action.dart';

/// The variants that change what the viewer keeps between sessions; throws on an unknown name.
Action settingAction(JsonVariant variant) {
  switch (variant.name) {
    case 'SetQuality':
      return SetQuality(Quality.fromJson(variant.value));
    case 'SetKeyboardLock':
      return SetKeyboardLock(jsonBool(variant.value));
    case 'SetAutoCopy':
      return SetAutoCopy(jsonBool(variant.value));
    case 'SetScrollSpeed':
      return SetScrollSpeed(ScrollSpeed.fromJson(variant.value));
    case 'SetDefaultMonitor':
      return SetDefaultMonitor(jsonStringOrNull(variant.value));
    case 'SetFollowWindow':
      return SetFollowWindow(jsonBool(variant.value));
    case 'SendShortcut':
      return SendShortcut(Shortcut.fromJson(variant.value));
    case 'CopyRemoteClipboard':
      return const CopyRemoteClipboard();
    case 'Files':
      return Files(FileAction.fromJson(variant.value));
  }
  throw FormatException('Unknown Action variant: ${variant.name}');
}

/// Change the quality preset.
class SetQuality extends Action {
  const SetQuality(this.quality);

  final Quality quality;

  @override
  Object? toJson() => <String, Object?>{'SetQuality': quality.toJson()};
}

/// Capture the system shortcuts while the window fills the screen.
class SetKeyboardLock extends Action {
  const SetKeyboardLock(this.on);

  final bool on;

  @override
  Object? toJson() => <String, Object?>{'SetKeyboardLock': on};
}

/// Copy what the PC copies to this device's clipboard.
class SetAutoCopy extends Action {
  const SetAutoCopy(this.on);

  final bool on;

  @override
  Object? toJson() => <String, Object?>{'SetAutoCopy': on};
}

/// Change how fast the wheel scrolls on the PC.
class SetScrollSpeed extends Action {
  const SetScrollSpeed(this.speed);

  final ScrollSpeed speed;

  @override
  Object? toJson() => <String, Object?>{'SetScrollSpeed': speed.toJson()};
}

/// Choose the monitor new sessions start on; null leaves it to the PC.
class SetDefaultMonitor extends Action {
  const SetDefaultMonitor(this.selector);

  final String? selector;

  @override
  Object? toJson() => <String, Object?>{'SetDefaultMonitor': selector};
}

/// Follow the window the person works in, on the PC.
class SetFollowWindow extends Action {
  const SetFollowWindow(this.on);

  final bool on;

  @override
  Object? toJson() => <String, Object?>{'SetFollowWindow': on};
}

/// Send a chord from the Shortcuts menu to the PC.
class SendShortcut extends Action {
  const SendShortcut(this.shortcut);

  final Shortcut shortcut;

  @override
  Object? toJson() => <String, Object?>{'SendShortcut': shortcut.toJson()};
}

/// Put the PC's latest clipboard on this computer's clipboard.
class CopyRemoteClipboard extends Action {
  const CopyRemoteClipboard();

  @override
  Object? toJson() => 'CopyRemoteClipboard';
}

/// The Files panel: send, download, cancel, dismiss.
class Files extends Action {
  const Files(this.action);

  final FileAction action;

  @override
  Object? toJson() => <String, Object?>{'Files': action.toJson()};
}
