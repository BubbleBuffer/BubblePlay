import 'package:flutter/widgets.dart';

/// How far the picture is zoomed and where it sits in its area. The web viewer's `Viewport` in
/// `worker/public/input.js` is the model: zoom 1 to 4, the point under the pointer stays put,
/// and the picture always covers the area.
class VideoZoom extends ChangeNotifier {
  static const double min = 1;
  static const double max = 4;

  /// One wheel notch, as the web viewer steps it.
  static const double step = 0.1;

  double _zoom = 1;
  Offset _offset = Offset.zero;

  double get zoom => _zoom;

  /// Where the top-left corner of the area's content sits, in the area's own pixels (0 or less).
  Offset get offset => _offset;

  /// The picture is not at its normal size (the web viewer's chip shows then).
  bool get zoomed => (_zoom - 1).abs() > 0.01;

  /// One wheel notch in or out around [focal], a point in the area.
  void wheel(Offset focal, Size area, {required bool zoomIn}) =>
      setZoom(_zoom + (zoomIn ? step : -step), focal, area);

  /// Sets the zoom (clamped to 1 to 4), keeping the content under [focal] where it is.
  void setZoom(double next, Offset focal, Size area) {
    final old = _zoom;
    _zoom = next.clamp(min, max).toDouble();
    if (_zoom == old) return;
    _offset = _zoom == 1 ? Offset.zero : _covering(focal - (focal - _offset) * (_zoom / old), area);
    notifyListeners();
  }

  /// Back to the normal size.
  void reset() {
    if (_zoom == 1 && _offset == Offset.zero) return;
    _zoom = 1;
    _offset = Offset.zero;
    notifyListeners();
  }

  /// The offset moved so the zoomed content still covers [area].
  Offset _covering(Offset offset, Size area) => Offset(
        offset.dx.clamp(area.width * (1 - _zoom), 0).toDouble(),
        offset.dy.clamp(area.height * (1 - _zoom), 0).toDouble(),
      );

  /// The transform for the zoomed content, anchored at its top-left corner.
  Matrix4 get matrix => Matrix4.translationValues(_offset.dx, _offset.dy, 0)
    ..scaleByDouble(_zoom, _zoom, 1, 1);

  /// The label of the strip's chip, as the web viewer writes it: "1.5× · Reset".
  String get chip => '${_zoom.toStringAsFixed(1)}× · Reset';
}
