import 'json_util.dart';

/// The part of the desktop the picture on screen is while the PC sends a crop (sharp zoom):
/// fractions of the desktop, and the desktop's size in pixels.
class SharpCrop {
  const SharpCrop({
    required this.x,
    required this.y,
    required this.w,
    required this.h,
    required this.desktopWidth,
    required this.desktopHeight,
  });

  factory SharpCrop.fromJson(Object? json) {
    final map = jsonMap(json);
    return SharpCrop(
      x: jsonDouble(jsonField(map, 'x')),
      y: jsonDouble(jsonField(map, 'y')),
      w: jsonDouble(jsonField(map, 'w')),
      h: jsonDouble(jsonField(map, 'h')),
      desktopWidth: jsonInt(jsonField(map, 'desktop_w')),
      desktopHeight: jsonInt(jsonField(map, 'desktop_h')),
    );
  }

  final double x;
  final double y;
  final double w;
  final double h;
  final int desktopWidth;
  final int desktopHeight;

  Object? toJson() => <String, Object?>{
        'desktop_h': desktopHeight,
        'desktop_w': desktopWidth,
        'h': h,
        'w': w,
        'x': x,
        'y': y,
      };
}

/// Where the PC's cursor is, as fractions of the desktop.
class CursorAt {
  const CursorAt({required this.x, required this.y});

  factory CursorAt.fromJson(Object? json) {
    final map = jsonMap(json);
    return CursorAt(
      x: jsonDouble(jsonField(map, 'x')),
      y: jsonDouble(jsonField(map, 'y')),
    );
  }

  final double x;
  final double y;

  Object? toJson() => <String, Object?>{'x': x, 'y': y};
}
