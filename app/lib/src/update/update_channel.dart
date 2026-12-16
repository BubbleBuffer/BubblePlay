import 'package:flutter/foundation.dart';

/// Where the tray's update check stands, as the tray reports it (`update\state.json`).
enum UpdatePhase { unavailable, idle, checking, ready, blocked, error }

@immutable
class UpdateState {
  const UpdateState({
    this.phase = UpdatePhase.unavailable,
    this.available,
    this.autoCheck = true,
    this.adminMode,
    this.adminPending = false,
    this.adminFailed = false,
    this.adminFailedReason,
  });

  final UpdatePhase phase;

  /// The version waiting to be installed, when there is one.
  final String? available;

  /// Whether the tray looks for updates by itself.
  final bool autoCheck;

  /// Admin mode is on at this PC; null when the tray does not report it.
  final bool? adminMode;

  /// Admin mode is being switched (the person is at a prompt, or a download is under way).
  final bool adminPending;

  /// The last Admin mode request could not be carried out (no release to download, offline); nothing changed.
  final bool adminFailed;

  /// Why: `release` (nothing to download), `session` (a session is active) or `installer` (one is running).
  final String? adminFailedReason;

  UpdateState copyWith({bool? autoCheck, bool? adminMode, bool? adminPending, bool? adminFailed}) => UpdateState(
    phase: phase,
    available: available,
    autoCheck: autoCheck ?? this.autoCheck,
    adminMode: adminMode ?? this.adminMode,
    adminPending: adminPending ?? this.adminPending,
    adminFailed: adminFailed ?? this.adminFailed,
    adminFailedReason: adminFailedReason,
  );

  /// An update is downloaded and checked; the person can install it.
  bool get offered => phase == UpdatePhase.ready || phase == UpdatePhase.blocked;

  /// The tray's own report; anything unreadable or unexpected is "unavailable" (no control is shown).
  static UpdateState parse(Object? json) {
    if (json is! Map<String, Object?>) return const UpdateState();
    final phase = UpdatePhase.values.asNameMap()[json['status']];
    if (phase == null) return const UpdateState();
    final available = json['available'];
    final autoCheck = json['autoCheck'];
    final adminMode = json['adminMode'];
    final adminPending = json['adminPending'];
    final adminFailed = json['adminFailed'];
    final adminFailedReason = json['adminFailedReason'];
    return UpdateState(
      phase: phase,
      available: available is String && available.length <= 64 ? available : null,
      autoCheck: autoCheck is bool ? autoCheck : true,
      adminMode: adminMode is bool ? adminMode : null,
      adminPending: adminPending is bool && adminPending,
      adminFailed: adminFailed is bool && adminFailed,
      adminFailedReason: adminFailedReason is String && adminFailedReason.length <= 16 ? adminFailedReason : null,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is UpdateState &&
      other.phase == phase &&
      other.available == available &&
      other.autoCheck == autoCheck &&
      other.adminMode == adminMode &&
      other.adminPending == adminPending &&
      other.adminFailed == adminFailed &&
      other.adminFailedReason == adminFailedReason;

  @override
  int get hashCode => Object.hash(phase, available, autoCheck, adminMode, adminPending, adminFailed, adminFailedReason);
}

/// The app's side of the update: what to show, and the two things the person can ask for. The tray decides and
/// does everything else; the app only asks.
abstract interface class UpdateChannel {
  ValueListenable<UpdateState> get state;

  /// "Update ready" was pressed: the tray installs, with the usual administrator prompt.
  Future<void> apply();

  /// The Settings switch.
  Future<void> setAutoCheck(bool on);

  /// The Admin mode switch: the tray (with the setup's one prompt) moves between the per-user and the protected install.
  Future<void> setAdminMode(bool on);

  void dispose();
}
