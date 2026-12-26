// Shake to report a problem (Android). [ShakeService] feeds bb-ui's shake rule from an
// accelerometer stream, only while the app is in the foreground, and stops it on dispose.

import 'dart:async';

import 'package:bb_app/bb_app.dart' show ShakeDetector;
import 'package:flutter/widgets.dart';

/// One accelerometer reading, gravity included, in m/s^2.
class ShakeSample {
  const ShakeSample(this.x, this.y, this.z, this.time);

  final double x;
  final double y;
  final double z;
  final DateTime time;
}

/// Listens to [samples] while the app is resumed. Null [samples] (not Android, no sensor) makes
/// it do nothing. Call [dispose] to stop for good.
class ShakeService with WidgetsBindingObserver {
  ShakeService({
    required this.samples,
    required this.onShake,
    this.allowed = _always,
    WidgetsBinding? binding,
  }) : _binding = binding ?? WidgetsBinding.instance {
    _binding.addObserver(this);
    _foreground = _binding.lifecycleState == null || _binding.lifecycleState == AppLifecycleState.resumed;
    _sync();
  }

  static bool _always() => true;

  /// Opens the accelerometer stream; called each time listening starts.
  final Stream<ShakeSample> Function()? samples;

  /// Called on a shake while [allowed] is true.
  final void Function() onShake;

  /// False while a shake must be ignored (a remote session is showing).
  final bool Function() allowed;

  final WidgetsBinding _binding;
  final _detector = ShakeDetector();
  StreamSubscription<ShakeSample>? _subscription;
  bool _foreground = true;
  bool _disposed = false;

  /// True while the sensor stream is being listened to.
  bool get listening => _subscription != null;

  void _add(ShakeSample s) {
    if (!_detector.add(s.x, s.y, s.z, s.time) || _disposed || !allowed()) return;
    onShake();
  }

  void _sync() {
    final open = samples;
    if (_foreground && !_disposed && open != null) {
      _subscription ??= open().listen(_add, onError: (Object _) {});
    } else {
      _subscription?.cancel();
      _subscription = null;
      _detector.reset();
    }
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    _foreground = state == AppLifecycleState.resumed;
    _sync();
  }

  void dispose() {
    _disposed = true;
    _binding.removeObserver(this);
    _sync();
  }
}
