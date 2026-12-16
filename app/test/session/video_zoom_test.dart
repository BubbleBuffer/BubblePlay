import 'package:bubbleplay_app/src/session/video_zoom.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const area = Size(800, 600);

  test('the wheel zooms in steps of a tenth between 1 and 4 around the pointer', () {
    final zoom = VideoZoom();
    zoom.wheel(const Offset(400, 300), area, zoomIn: false);
    expect(zoom.zoom, 1, reason: 'never smaller than the picture');
    for (var i = 0; i < 100; i++) {
      zoom.wheel(const Offset(200, 150), area, zoomIn: true);
    }
    expect(zoom.zoom, 4);
    // The point under the pointer stays under it, up to the edge of the picture.
    final under = (const Offset(200, 150) - zoom.offset) / zoom.zoom;
    expect(under.dx, closeTo(200, 1e-6));
    expect(under.dy, closeTo(150, 1e-6));
  });

  test('the picture keeps covering the area and reset returns to the normal size', () {
    final zoom = VideoZoom()..setZoom(2, Offset.zero, area);
    expect(zoom.offset, Offset.zero);
    zoom.setZoom(2.5, const Offset(800, 600), area);
    expect(zoom.offset.dx, greaterThanOrEqualTo(area.width * (1 - zoom.zoom)));
    expect(zoom.chip, '2.5× · Reset');
    zoom.reset();
    expect(zoom.zoomed, isFalse);
    expect(zoom.offset, Offset.zero);
  });

  test('the picture, not the area, bounds the view: no bar slides in beside a narrow picture', () {
    const picture = Size(400, 600);
    final zoom = VideoZoom()..setZoom(2, const Offset(400, 300), area, picture: picture);
    zoom.centerOn(const Offset(0, 0.5), area, picture);
    // At 2x the picture is as wide as the area: its left edge must sit at the area's left edge.
    expect(zoom.offset.dx, -400);
    zoom.centerOn(const Offset(1, 0.5), area, picture);
    expect(zoom.offset.dx, -400, reason: 'and so must its right edge');
  });
}
