import 'package:bubbleplay_app/src/update/update_channel.dart';
import 'package:flutter/foundation.dart';

/// An update channel that records what the app asked for.
class FakeUpdateChannel implements UpdateChannel {
  FakeUpdateChannel([UpdateState initial = const UpdateState()]) : _state = ValueNotifier(initial);

  final ValueNotifier<UpdateState> _state;
  int applied = 0;
  final autoCheckAsks = <bool>[];
  final adminModeAsks = <bool>[];

  @override
  ValueListenable<UpdateState> get state => _state;

  set value(UpdateState next) => _state.value = next;

  @override
  Future<void> apply() async => applied++;

  @override
  Future<void> setAutoCheck(bool on) async {
    autoCheckAsks.add(on);
    _state.value = _state.value.copyWith(autoCheck: on);
  }

  @override
  Future<void> setAdminMode(bool on) async {
    adminModeAsks.add(on);
    _state.value = _state.value.copyWith(adminPending: true, adminFailed: false);
  }

  @override
  void dispose() => _state.dispose();
}
