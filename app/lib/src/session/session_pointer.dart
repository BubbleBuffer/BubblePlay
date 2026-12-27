import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'cursor_shape.dart';

/// How a finger points: like a laptop's touchpad, or by touching the spot itself.
enum TouchMode {
  trackpad('Trackpad'),
  direct('Direct touch');

  const TouchMode(this.label);

  final String label;
}

/// The person's choices for pointing. The platform keeps them, the touch mode for each PC.
@immutable
class PointerSettings {
  const PointerSettings({this.mode = TouchMode.trackpad, this.speed = 5, this.tapToClick = true});

  /// The slowest and the fastest [speed].
  static const minSpeed = 1, maxSpeed = 9;

  final TouchMode mode;
  final int speed;
  final bool tapToClick;

  PointerSettings copyWith({TouchMode? mode, int? speed, bool? tapToClick}) => PointerSettings(
        mode: mode ?? this.mode,
        speed: speed ?? this.speed,
        tapToClick: tapToClick ?? this.tapToClick,
      );
}

/// Where the picture and the PC's cursor are. A picture point is at `point * zoom + offset`, in
/// logical pixels of the video area; [cursor] is a fraction of the picture.
@immutable
class PointerView {
  const PointerView({
    this.zoom = 1,
    this.offset = Offset.zero,
    this.cursor = const Offset(.5, .5),
    this.shown = false,
    this.shape = CursorShape.arrow,
  });

  /// The closest the picture zooms.
  static const maxZoom = 4.0;

  final double zoom;
  final Offset offset;
  final Offset cursor;
  final bool shown;
  final CursorShape shape;

  bool get zoomed => zoom > 1;
}

/// Pointing from a phone. The platform turns touches into the PC's mouse and owns the zoom and the
/// cursor, because all of them follow from the same gestures; Dart draws what [view] says. Where
/// the platform reads the mouse itself there is no [SessionPointer].
abstract interface class SessionPointer {
  ValueListenable<PointerSettings> get settings;
  ValueListenable<PointerView> get view;

  Future<void> setMode(TouchMode mode);
  Future<void> setSpeed(int speed);
  Future<void> setTapToClick(bool on);

  /// The size of the video area, before the first touch in it.
  Future<void> setArea(Size size);

  Future<void> zoomBy(double factor);
  Future<void> resetZoom();
}

/// The Android side of [SessionPointer]: `bubbleplay/pointer` (`PointerRouter.kt`).
class MethodSessionPointer implements SessionPointer {
  MethodSessionPointer() {
    _channel.setMethodCallHandler(_call);
  }

  static const _channel = MethodChannel('bubbleplay/pointer');
  final _settings = ValueNotifier(const PointerSettings());
  final _view = ValueNotifier(const PointerView());

  @override
  ValueListenable<PointerSettings> get settings => _settings;
  @override
  ValueListenable<PointerView> get view => _view;

  Future<Object?> _call(MethodCall call) async {
    final at = call.arguments;
    if (at is! Map) return null;
    double number(String name) => (at[name]! as num).toDouble();
    if (call.method == 'settings') {
      _settings.value = PointerSettings(
        mode: at['direct'] == true ? TouchMode.direct : TouchMode.trackpad,
        speed: at['speed']! as int,
        tapToClick: at['tapToClick'] == true,
      );
    } else if (call.method == 'view') {
      _view.value = PointerView(
        zoom: number('zoom'),
        offset: Offset(number('x'), number('y')),
        cursor: Offset(number('cursorX'), number('cursorY')),
        shown: at['shown'] == true,
        shape: CursorShape.fromWire(at['kind']! as int),
      );
    }
    return null;
  }

  Future<void> _set(String method, Object value) =>
      _channel.invokeMethod<void>(method, {'value': value});

  @override
  Future<void> setMode(TouchMode mode) => _set('direct', mode == TouchMode.direct);

  @override
  Future<void> setSpeed(int speed) => _set('speed', speed);

  @override
  Future<void> setTapToClick(bool on) => _set('tapToClick', on);

  @override
  Future<void> setArea(Size size) =>
      _channel.invokeMethod<void>('area', {'width': size.width, 'height': size.height});

  @override
  Future<void> zoomBy(double factor) => _set('zoomBy', factor);

  @override
  Future<void> resetZoom() => _channel.invokeMethod<void>('resetZoom');
}
