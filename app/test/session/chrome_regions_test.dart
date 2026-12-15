import 'package:bubbleplay_app/src/session/chrome_regions.dart';
import 'package:bubbleplay_app/src/session/stream_channel.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

class _Recording extends NoStreamChannel {
  _Recording();
  final sent = <List<Rect>>[];

  @override
  Future<void> setChromeRects(List<Rect> rects) async => sent.add(rects);
}

Widget _scope(_Recording stream, {required double barLeft, bool bar = true}) => Directionality(
      textDirection: TextDirection.ltr,
      child: MediaQuery(
        data: const MediaQueryData(devicePixelRatio: 2),
        child: ChromeScope(
          stream: stream,
          enabled: true,
          child: Stack(
            children: [
              if (bar)
                Positioned(
                  left: barLeft,
                  top: 10,
                  child: const ChromeRegion(child: SizedBox(width: 100, height: 20)),
                ),
            ],
          ),
        ),
      ),
    );

void main() {
  testWidgets('the chrome rectangles reach the platform in physical pixels and follow the layout',
      (tester) async {
    final stream = _Recording();
    await tester.pumpWidget(_scope(stream, barLeft: 50));
    await tester.pump();
    expect(stream.sent.last, [const Rect.fromLTWH(100, 20, 200, 40)]);

    await tester.pumpWidget(_scope(stream, barLeft: 70));
    await tester.pump();
    expect(stream.sent.last, [const Rect.fromLTWH(140, 20, 200, 40)]);

    // The chrome goes: nothing is left over the video.
    await tester.pumpWidget(_scope(stream, barLeft: 70, bar: false));
    await tester.pump();
    expect(stream.sent.last, isEmpty);
  });

  testWidgets('a dialog over the session turns the whole window into chrome until it closes',
      (tester) async {
    final stream = _Recording();
    await tester.pumpWidget(MediaQuery(
      data: const MediaQueryData(devicePixelRatio: 2, size: Size(400, 300)),
      child: Directionality(
        textDirection: TextDirection.ltr,
        child: Navigator(
          onGenerateRoute: (_) => PageRouteBuilder<void>(
            pageBuilder: (_, _, _) => ChromeScope(
              stream: stream,
              enabled: true,
              child: const Stack(children: [
                Positioned(left: 50, top: 10, child: ChromeRegion(child: SizedBox(width: 100, height: 20))),
              ]),
            ),
          ),
        ),
      ),
    ));
    await tester.pump();
    expect(stream.sent.last, [const Rect.fromLTWH(100, 20, 200, 40)]);

    final navigator = tester.state<NavigatorState>(find.byType(Navigator));
    navigator.push(PageRouteBuilder<void>(
      opaque: false,
      pageBuilder: (_, _, _) => const SizedBox(),
    ));
    await tester.pumpAndSettle();
    expect(stream.sent.last, [const Rect.fromLTWH(0, 0, 800, 600)]);

    navigator.pop();
    await tester.pumpAndSettle();
    expect(stream.sent.last, [const Rect.fromLTWH(100, 20, 200, 40)]);
  });
}
