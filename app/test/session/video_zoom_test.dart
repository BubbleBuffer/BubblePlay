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

  group('while the PC sends a crop, only what the crop covers is drawn', () {
    const picture = Size(800, 600);
    // The part of the picture in view, in the picture's pixels, for what is drawn.
    Rect inView(({double zoom, Offset offset}) s) =>
        Rect.fromLTWH(-s.offset.dx / s.zoom, -s.offset.dy / s.zoom, area.width / s.zoom, area.height / s.zoom);
    const crop = Rect.fromLTWH(0.2, 0.2, 0.6, 0.6); // 160..640 by 120..480 of the picture

    test('a view that moved beyond the crop stops at its edge, and the PC is still asked for the view', () {
      final zoom = VideoZoom()..setZoom(2, const Offset(400, 300), area, picture: picture);
      zoom.centerOn(const Offset(0.95, 0.95), area, picture);
      final wanted = zoom.visible(area, picture);
      expect(wanted.right, greaterThan(0.8), reason: 'the view the PC is asked for has left the crop');
      final shown = zoom.shown(area, picture, crop);
      expect(shown.zoom, 2);
      final seen = inView(shown);
      expect(seen.right, closeTo(640, 1e-6));
      expect(seen.bottom, closeTo(480, 1e-6));
      expect(seen.left, greaterThanOrEqualTo(160));
    });

    test('a view wider than the crop is drawn larger, until the crop covers it', () {
      final zoom = VideoZoom()..setZoom(1.5, const Offset(400, 300), area, picture: picture);
      final shown = zoom.shown(area, picture, const Rect.fromLTWH(0.25, 0.25, 0.5, 0.5));
      expect(shown.zoom, closeTo(2, 1e-9), reason: 'the area is 800 wide, the crop 400: the zoom that fits');
      final seen = inView(shown);
      expect(seen.left, greaterThanOrEqualTo(200 - 1e-6));
      expect(seen.right, lessThanOrEqualTo(600 + 1e-6));
      expect(seen.top, greaterThanOrEqualTo(150 - 1e-6));
      expect(seen.bottom, lessThanOrEqualTo(450 + 1e-6));
    });

    test('a view inside the crop, or no crop, is drawn as wanted', () {
      final zoom = VideoZoom()..setZoom(2, const Offset(400, 300), area, picture: picture);
      expect(zoom.shown(area, picture, null), (zoom: zoom.zoom, offset: zoom.offset));
      expect(zoom.shown(area, picture, const Rect.fromLTWH(0, 0, 1, 1)), (zoom: zoom.zoom, offset: zoom.offset));
    });
  });
}
