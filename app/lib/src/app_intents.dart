import 'dart:convert';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/widgets.dart' show Intent;

import 'model/model.dart' as model;

/// What a control in the app asks for. A control carries an Intent; the `Actions` placed in
/// [BubblePlayApp] (for the commands the controller answers) or beside the code that owns the
/// state (for the rest) run it. A control without an enabled Action draws itself disabled.

/// Sends an [model.Action] to the core through the controller. Two are the same action when
/// their wire forms are equal.
class ActIntent extends ValueIntent {
  const ActIntent(this.action);

  final model.Action action;

  @override
  List<Object?> get props => [jsonEncode(action.toJson())];
}

/// Clears the "That did not work" banner.
class DismissErrorIntent extends Intent {
  const DismissErrorIntent();
}

/// Reads a fresh snapshot after the core did not answer.
class RefreshCoreIntent extends Intent {
  const RefreshCoreIntent();
}
