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
  void wheel(Offset focal, Size area, {required bool zoomIn, Size? picture}) =>
      setZoom(_zoom + (zoomIn ? step : -step), focal, area, picture: picture);

  /// Sets the zoom (clamped to 1 to 4), keeping the content under [focal] where it is. The
  /// [picture] (centred in the area, as big as the area when unknown) is what has to cover it.
  void setZoom(double next, Offset focal, Size area, {Size? picture}) {
    final old = _zoom;
    _zoom = next.clamp(min, max).toDouble();
    if (_zoom == old) return;
    _offset = _zoom == 1
        ? Offset.zero
        : _covering(focal - (focal - _offset) * (_zoom / old), area, picture ?? area);
    notifyListeners();
  }

  /// Back to the normal size.
  void reset() {
    if (_zoom == 1 && _offset == Offset.zero) return;
    _zoom = 1;
    _offset = Offset.zero;
    notifyListeners();
  }

  /// The part of a picture of size [picture], centred in [area], that is in view, as fractions of
  /// the picture.
  Rect visible(Size area, Size picture) {
    final origin = _origin(area, picture);
    final view = Rect.fromLTWH(-_offset.dx / _zoom, -_offset.dy / _zoom, area.width / _zoom, area.height / _zoom);
    final shown = view.intersect(origin & picture);
    if (shown.isEmpty || picture.isEmpty) return Rect.zero;
    return Rect.fromLTRB(
      (shown.left - origin.dx) / picture.width,
      (shown.top - origin.dy) / picture.height,
      (shown.right - origin.dx) / picture.width,
      (shown.bottom - origin.dy) / picture.height,
    );
  }

  /// Moves the view so the point [at] (fractions of the picture, centred in [area]) is in the
  /// middle, as far as the picture covers the area: the web viewer's camera follows the PC's
  /// cursor this way.
  void centerOn(Offset at, Size area, Size picture) {
    if (_zoom == 1) return;
    final origin = _origin(area, picture);
    final point = origin + Offset(at.dx * picture.width, at.dy * picture.height);
    final next = _covering(Offset(area.width / 2, area.height / 2) - point * _zoom, area, picture);
    if (next == _offset) return;
    _offset = next;
    notifyListeners();
  }

  Offset _origin(Size area, Size picture) =>
      Offset((area.width - picture.width) / 2, (area.height - picture.height) / 2);

  /// The offset moved so the zoomed picture still covers [area]: its own edges bound the view, not
  /// the area's, or the bars beside a picture that does not fill the area slide into view. A
  /// picture smaller than the area at this zoom stays centred, as the web viewer's `Viewport.axis`.
  Offset _covering(Offset offset, Size area, Size picture) {
    final origin = _origin(area, picture);
    double axis(double value, double view, double start, double size) {
      final scaled = size * _zoom;
      if (scaled < view) return (view - scaled) / 2 - start * _zoom;
      return value.clamp(view - (start + size) * _zoom, -start * _zoom).toDouble();
    }

    return Offset(
      axis(offset.dx, area.width, origin.dx, picture.width),
      axis(offset.dy, area.height, origin.dy, picture.height),
    );
  }

  /// The transform for the zoomed content, anchored at its top-left corner.
  Matrix4 get matrix => Matrix4.translationValues(_offset.dx, _offset.dy, 0)
    ..scaleByDouble(_zoom, _zoom, 1, 1);

  /// The label of the strip's chip, as the web viewer writes it: "1.5× · Reset".
  String get chip => '${_zoom.toStringAsFixed(1)}× · Reset';
}
