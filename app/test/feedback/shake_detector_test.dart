import 'dart:async';

import 'package:bubbleplay_app/src/feedback/shake_detector.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

final _t0 = DateTime.utc(2026, 11, 2, 12);

ShakeSample _jolt(int ms) => ShakeSample(20, 15, 12, _t0.add(Duration(milliseconds: ms)));

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  group('ShakeService', () {
    testWidgets('listens only in the foreground, honours allowed and stops on dispose', (tester) async {
      var opened = 0;
      var cancelled = 0;
      late StreamController<ShakeSample> controller;
      Stream<ShakeSample> open() {
        opened++;
        controller = StreamController<ShakeSample>(onCancel: () => cancelled++);
        return controller.stream;
      }

      var shakes = 0;
      var allowed = true;
      final service = ShakeService(
        samples: open,
        onShake: () => shakes++,
        allowed: () => allowed,
      );
      expect(service.listening, isTrue);
      expect(opened, 1);

      Future<void> shake(int base) async {
        for (final ms in [0, 300, 600]) {
          controller.add(_jolt(base + ms));
        }
        await tester.pump();
      }

      await shake(0);
      expect(shakes, 1);

      allowed = false; // a remote session is showing
      await shake(5000);
      expect(shakes, 1);
      allowed = true;

      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
      expect(service.listening, isFalse);
      expect(cancelled, 1);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      expect(service.listening, isTrue);
      expect(opened, 2);
      await shake(10000);
      expect(shakes, 2);

      service.dispose();
      expect(service.listening, isFalse);
      expect(cancelled, 2);
    });

    test('without a stream it does nothing', () {
      final service = ShakeService(samples: null, onShake: () => fail('no shake'));
      expect(service.listening, isFalse);
      service.dispose();
    });
  });
}
