import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter/widgets.dart';

import '../session/stream_channel.dart';
import '../session/video_zoom.dart';

/// The session picture: the platform's native video as a Flutter `Texture`, centred at the
/// stream's aspect ratio, with the input Android needs forwarded from here.
///
/// Until the platform has a picture it shows [waiting]. The video itself never passes through
/// Dart; this widget only asks for the texture id, reports where the picture sits (Windows
/// captures the keyboard and mouse on the window and needs the rectangle), and on Android sends
/// touch to the platform.
class StreamVideo extends StatefulWidget {
  const StreamVideo({
    super.key,
    required this.stream,
    required this.resolution,
    required this.forwardPointer,
    required this.waiting,
    this.zoom,
    this.captured = false,
    this.pollInterval = const Duration(milliseconds: 500),
  });

  final StreamChannel stream;

  /// The stream size as the model reports it, for example `1920x1080`; empty until known.
  final String resolution;

  /// Send pointer events to the platform (Android); Windows reads them natively.
  final bool forwardPointer;

  /// What to show until there is a picture.
  final String waiting;

  /// The picture's zoom, driven by Ctrl and the mouse wheel (Windows); null shows it at its size.
  final VideoZoom? zoom;

  /// The input capture is running. It keeps every wheel turn that is not Ctrl and wheel for itself,
  /// so a wheel turn that reaches the picture then is the zoom's even though the key is not seen.
  final bool captured;

  final Duration pollInterval;

  @override
  State<StreamVideo> createState() => _StreamVideoState();
}

class _StreamVideoState extends State<StreamVideo> {
  final GlobalKey _box = GlobalKey();
  int? _texture;
  Timer? _poll;
  Rect? _reported;
  bool _frameQueued = false;
  double _ratio = 1;

  @override
  void initState() {
    super.initState();
    _ask();
    _poll = Timer.periodic(widget.pollInterval, (_) => _ask());
  }

  @override
  void dispose() {
    _poll?.cancel();
    // The picture is gone: let the platform stop clipping and mapping for it.
    unawaited(widget.stream.setVideoRect(0, 0, 0, 0, _ratio).catchError((_) {}));
    super.dispose();
  }

  Future<void> _ask() async {
    int? id;
    try {
      id = await widget.stream.textureId();
    } catch (_) {
      id = null;
    }
    if (!mounted || id == _texture) return;
    setState(() => _texture = id);
  }

  /// Aspect ratio of the stream, or null while unknown.
  double? get _aspect {
    final match = RegExp(r'(\d+)\D+(\d+)').firstMatch(widget.resolution);
    if (match == null) return null;
    final w = int.parse(match.group(1)!);
    final h = int.parse(match.group(2)!);
    return w > 0 && h > 0 ? w / h : null;
  }

  void _queueReport() {
    if (_frameQueued) return;
    _frameQueued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) => _reportRect());
  }

  void _reportRect() {
    _frameQueued = false;
    if (!mounted) return;
    final box = _box.currentContext?.findRenderObject();
    if (box is! RenderBox || !box.hasSize) return;
    final ratio = MediaQuery.devicePixelRatioOf(context);
    // The corners, not the size: a zoomed picture is larger than its box.
    final rect = Rect.fromPoints(
      box.localToGlobal(Offset.zero) * ratio,
      box.localToGlobal(box.size.bottomRight(Offset.zero)) * ratio,
    );
    if (rect == _reported) return;
    _reported = rect;
    _ratio = ratio;
    unawaited(
      widget.stream
          .setVideoRect(rect.left, rect.top, rect.width, rect.height, ratio)
          .catchError((_) {}),
    );
  }

  /// Ctrl and the wheel zoom, as in the web viewer; the capture hands such a turn over unread.
  void _wheel(PointerSignalEvent event) {
    final zoom = widget.zoom;
    final area = context.size;
    if (zoom == null || area == null) return;
    if (event is PointerScrollEvent) {
      if (!widget.captured && !HardwareKeyboard.instance.isControlPressed) return;
      if (event.scrollDelta.dy == 0) return;
      zoom.wheel(event.localPosition, area, zoomIn: event.scrollDelta.dy < 0);
    } else if (event is PointerScaleEvent) {
      zoom.setZoom(zoom.zoom * event.scale, event.localPosition, area);
    }
  }

  void _pointer(String kind, PointerEvent event, {Offset scroll = Offset.zero}) {
    final box = _box.currentContext?.findRenderObject();
    final area = box is RenderBox && box.hasSize ? box.size : Size.zero;
    unawaited(
      widget.stream
          .pointer(
            StreamPointer(
              kind: kind,
              id: event.pointer,
              x: event.localPosition.dx,
              y: event.localPosition.dy,
              areaWidth: area.width,
              areaHeight: area.height,
              buttons: event.buttons,
              dx: scroll.dx,
              dy: scroll.dy,
              timeMs: event.timeStamp.inMilliseconds,
            ),
          )
          .catchError((_) {}),
    );
  }

  @override
  Widget build(BuildContext context) {
    _queueReport();
    final texture = _texture;
    if (texture == null) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(Space.xl),
          child: Text(
            widget.waiting,
            textAlign: TextAlign.center,
            style: ts(context.type.ui, AppColors.darkTheme.textSecondary),
          ),
        ),
      );
    }
    Widget video = Texture(textureId: texture, filterQuality: FilterQuality.medium);
    if (widget.forwardPointer) {
      video = Listener(
        behavior: HitTestBehavior.opaque,
        onPointerDown: (e) => _pointer('down', e),
        onPointerMove: (e) => _pointer('move', e),
        onPointerUp: (e) => _pointer('up', e),
        onPointerCancel: (e) => _pointer('cancel', e),
        onPointerSignal: (e) {
          if (e is PointerScrollEvent) _pointer('scroll', e, scroll: e.scrollDelta);
        },
        child: video,
      );
    }
    final aspect = _aspect;
    final picture = Center(
      child: aspect == null
          ? SizedBox.expand(key: _box, child: video)
          : AspectRatio(key: _box, aspectRatio: aspect, child: video),
    );
    final zoom = widget.zoom;
    if (zoom == null) return picture;
    return Listener(
      behavior: HitTestBehavior.translucent,
      onPointerSignal: _wheel,
      child: ClipRect(
        child: ListenableBuilder(
          listenable: zoom,
          builder: (context, child) {
            // The rectangle the platform maps the pointer through moves with the picture.
            _queueReport();
            return Transform(
              transform: zoom.matrix,
              alignment: Alignment.topLeft,
              child: child,
            );
          },
          child: picture,
        ),
      ),
    );
  }
}
