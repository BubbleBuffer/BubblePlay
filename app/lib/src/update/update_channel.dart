import 'package:flutter/foundation.dart';

/// Where the tray's update check stands, as the tray reports it (`update\state.json`).
enum UpdatePhase { unavailable, idle, checking, ready, blocked, error }

@immutable
class UpdateState {
  const UpdateState({
    this.phase = UpdatePhase.unavailable,
    this.available,
    this.autoCheck = true,
  });

  final UpdatePhase phase;

  /// The version waiting to be installed, when there is one.
  final String? available;

  /// Whether the tray looks for updates by itself.
  final bool autoCheck;

  /// An update is downloaded and checked; the person can install it.
  bool get offered => phase == UpdatePhase.ready || phase == UpdatePhase.blocked;

  /// The tray's own report; anything unreadable or unexpected is "unavailable" (no control is shown).
  static UpdateState parse(Object? json) {
    if (json is! Map<String, Object?>) return const UpdateState();
    final phase = UpdatePhase.values.asNameMap()[json['status']];
    if (phase == null) return const UpdateState();
    final available = json['available'];
    final autoCheck = json['autoCheck'];
    return UpdateState(
      phase: phase,
      available: available is String && available.length <= 64 ? available : null,
      autoCheck: autoCheck is bool ? autoCheck : true,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is UpdateState &&
      other.phase == phase &&
      other.available == available &&
      other.autoCheck == autoCheck;

  @override
  int get hashCode => Object.hash(phase, available, autoCheck);
}

/// The app's side of the update: what to show, and the two things the person can ask for. The tray decides and
/// does everything else; the app only asks.
abstract interface class UpdateChannel {
  ValueListenable<UpdateState> get state;

  /// "Update ready" was pressed: the tray installs, with the usual administrator prompt.
  Future<void> apply();

  /// The Settings switch.
  Future<void> setAutoCheck(bool on);

  void dispose();
}
