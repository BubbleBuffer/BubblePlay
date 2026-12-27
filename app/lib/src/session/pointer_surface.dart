import 'dart:async';
import 'dart:ui' show PointerDeviceKind;

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/gestures.dart' show PointerScrollEvent, PointerSignalEvent;
import 'package:flutter/widgets.dart';

import 'cursor_shape.dart';
import 'session_pointer.dart';
import 'stream_channel.dart';

/// How far one press of the zoom chip goes.
const _zoomStep = 1.25;

/// The video on a phone: the [picture] zoomed and moved as the platform says, the PC's cursor over
/// it, the zoom while there is one, and every touch in the area sent to the platform.
class PointerSurface extends StatefulWidget {
  const PointerSurface({
    super.key,
    required this.stream,
    required this.pointer,
    required this.aspect,
    required this.picture,
  });

  final StreamChannel stream;
  final SessionPointer pointer;

  /// The aspect ratio [picture] is centred at; null while unknown, when it fills the area.
  final double? aspect;
  final Widget picture;

  @override
  State<PointerSurface> createState() => _PointerSurfaceState();
}

class _PointerSurfaceState extends State<PointerSurface> {
  /// The platform keeps the picture in its bounds: a letterboxed picture stays centred, which none
  /// of the kit's bounds describes.
  final _viewport = BbViewport(minZoom: 1, maxZoom: PointerView.maxZoom);
  Size _area = Size.zero;

  @override
  void initState() {
    super.initState();
    widget.pointer.view.addListener(_moved);
    _moved();
  }

  @override
  void didUpdateWidget(PointerSurface old) {
    super.didUpdateWidget(old);
    if (old.pointer == widget.pointer) return;
    old.pointer.view.removeListener(_moved);
    widget.pointer.view.addListener(_moved);
    _moved();
  }

  @override
  void dispose() {
    widget.pointer.view.removeListener(_moved);
    _viewport.dispose();
    super.dispose();
  }

  void _moved() {
    final view = widget.pointer.view.value;
    _viewport.jumpTo(zoom: view.zoom, offset: view.offset);
  }

  void _laidOut(Size area) {
    if (area == _area) return;
    _area = area;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _tell(widget.pointer.setArea(area));
    });
  }

  void _tell(Future<void> call) => unawaited(call.catchError((_) {}));

  void _send(String kind, PointerEvent event, {Offset scroll = Offset.zero}) => _tell(
        widget.stream.pointer(
          StreamPointer(
            kind: kind,
            id: event.pointer,
            x: event.localPosition.dx,
            y: event.localPosition.dy,
            areaWidth: _area.width,
            areaHeight: _area.height,
            mouse: event.kind == PointerDeviceKind.mouse,
            buttons: event.buttons,
            dx: scroll.dx,
            dy: scroll.dy,
            timeMs: event.timeStamp.inMilliseconds,
          ),
        ),
      );

  void _signal(PointerSignalEvent event) {
    if (event is PointerScrollEvent) _send('scroll', event, scroll: event.scrollDelta);
  }

  Rect get _picture {
    final aspect = widget.aspect;
    final size = aspect == null
        ? _area
        : applyBoxFit(BoxFit.contain, Size(aspect * _area.height, _area.height), _area).destination;
    return Alignment.center.inscribe(size, Offset.zero & _area);
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
        builder: (context, box) {
          _laidOut(box.biggest);
          return Stack(
            fit: StackFit.expand,
            children: [
              Listener(
                behavior: HitTestBehavior.opaque,
                onPointerDown: (e) => _send('down', e),
                onPointerMove: (e) => _send('move', e),
                onPointerHover: (e) => _send('move', e),
                onPointerUp: (e) => _send('up', e),
                onPointerCancel: (e) => _send('cancel', e),
                onPointerSignal: _signal,
                child: ValueListenableBuilder(
                  valueListenable: widget.pointer.view,
                  builder: (context, view, child) => MouseRegion(cursor: view.shape.system, child: child),
                  child: ClipRect(
                    child: CustomPaint(
                      foregroundPainter: _CursorPainter(
                        view: widget.pointer.view,
                        viewport: _viewport,
                        picture: _picture,
                      ),
                      child: ListenableBuilder(
                        listenable: _viewport,
                        builder: (context, child) => Transform(transform: _viewport.matrix, child: child),
                        child: widget.picture,
                      ),
                    ),
                  ),
                ),
              ),
              Positioned(
                right: Space.md,
                bottom: Space.md,
                child: ValueListenableBuilder(
                  valueListenable: widget.pointer.view,
                  builder: (context, view, _) => view.zoomed ? _chip(view.zoom) : const SizedBox.shrink(),
                ),
              ),
            ],
          );
        },
      );

  Widget _chip(double zoom) => Actions(
        actions: {
          ZoomInIntent: IntentAction<ZoomInIntent>(
            (intent, context) => _tell(widget.pointer.zoomBy(_zoomStep)),
          ),
          ZoomOutIntent: IntentAction<ZoomOutIntent>(
            (intent, context) => _tell(widget.pointer.zoomBy(1 / _zoomStep)),
          ),
          ZoomResetIntent: IntentAction<ZoomResetIntent>(
            (intent, context) => _tell(widget.pointer.resetZoom()),
          ),
        },
        child: ZoomControl(
          key: const ValueKey('session-zoom'),
          zoom: zoom,
          min: 1,
          max: PointerView.maxZoom,
          readoutLabel: 'Reset zoom',
        ),
      );
}

/// The PC's cursor over the picture: the streamed frames do not contain it.
class _CursorPainter extends CustomPainter {
  _CursorPainter({required this.view, required this.viewport, required this.picture})
      : super(repaint: Listenable.merge([view, viewport]));

  final ValueListenable<PointerView> view;
  final BbViewport viewport;

  /// Where the picture sits in the area at its normal size.
  final Rect picture;

  @override
  void paint(Canvas canvas, Size size) {
    final PointerView(:shown, :cursor, :shape) = view.value;
    if (!shown) return;
    final at = picture.topLeft + Offset(cursor.dx * picture.width, cursor.dy * picture.height);
    paintCursor(canvas, viewport.toScreen(at), shape);
  }

  @override
  bool shouldRepaint(_CursorPainter old) =>
      old.view != view || old.viewport != viewport || old.picture != picture;
}
