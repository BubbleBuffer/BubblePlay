part of 'action.dart';

/// The variants that act on the running session; throws on an unknown name.
Action sessionAction(JsonVariant variant) {
  switch (variant.name) {
    case 'DenySecurePrompt':
      return const DenySecurePrompt();
    case 'SetZoomView':
      {
        final map = jsonMap(variant.value);
        return SetZoomView(
          zoom: jsonDouble(jsonField(map, 'zoom')),
          x: jsonDouble(jsonField(map, 'x')),
          y: jsonDouble(jsonField(map, 'y')),
          w: jsonDouble(jsonField(map, 'w')),
          h: jsonDouble(jsonField(map, 'h')),
        );
      }
  }
  throw FormatException('Unknown Action variant: ${variant.name}');
}

/// Deny: ask the PC to close the prompt on the secure desktop.
class DenySecurePrompt extends Action {
  const DenySecurePrompt();

  @override
  Object? toJson() => 'DenySecurePrompt';
}

/// How far the picture is zoomed (1 or more) and the part of the desktop in view, as fractions of
/// the desktop; the PC sends just that part while the picture is zoomed in.
class SetZoomView extends Action {
  const SetZoomView({
    required this.zoom,
    required this.x,
    required this.y,
    required this.w,
    required this.h,
  });

  final double zoom;
  final double x;
  final double y;
  final double w;
  final double h;

  @override
  Object? toJson() => <String, Object?>{
        'SetZoomView': <String, Object?>{'h': h, 'w': w, 'x': x, 'y': y, 'zoom': zoom},
      };
}
