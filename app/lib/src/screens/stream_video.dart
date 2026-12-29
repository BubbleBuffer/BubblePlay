import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter/widgets.dart';

import '../model/view_parts.dart';
import '../session/pointer_surface.dart';
import '../session/session_pointer.dart';
import '../session/stream_channel.dart';
import '../session/stream_covers.dart';
import '../session/system_keys.dart';
import '../session/video_zoom.dart';

/// The session picture: the platform's native video as a Flutter `Texture`, centred at the
/// stream's aspect ratio, with the input Android needs forwarded from here.
///
/// Until the platform has a picture it shows [waiting], and while [waitingOverPicture] it keeps
/// [waiting] over an existing picture. The video itself never passes through Dart; this widget
/// only asks for the texture id, reports where the picture sits (Windows captures the keyboard and
/// mouse on the window and needs the rectangle), and on Android puts it in a [PointerSurface].
class StreamVideo extends StatefulWidget {
  const StreamVideo({
    super.key,
    required this.stream,
    required this.resolution,
    required this.waiting,
    this.waitingOverPicture = false,
    this.pointer,
    this.covers,
    this.zoom,
    this.captured = false,
    this.crop,
    this.follow = false,
    this.onView,
    this.pollInterval = const Duration(milliseconds: 500),
  });

  final StreamChannel stream;

  /// The stream size as the model reports it, for example `1920x1080`; empty until known.
  final String resolution;

  /// Points, zooms and draws the PC's cursor from the touches here (Android); null where the
  /// platform reads the mouse itself (Windows).
  final SessionPointer? pointer;

  /// What stands over the video while it is not live (Android); null has nothing.
  final StreamCovers? covers;

  /// What to show until there is a picture; null shows nothing.
  final String? waiting;

  /// [waiting] also stands over a picture that is already there (a first connection).
  final bool waitingOverPicture;

  /// The picture's zoom, driven by Ctrl and the mouse wheel (Windows); null shows it at its size.
  final VideoZoom? zoom;

  /// The input capture is running. It keeps every wheel turn that is not Ctrl and wheel for itself,
  /// so a wheel turn that reaches the picture then is the zoom's even though the key is not seen.
  final bool captured;

  /// The picture is this part of the desktop (the PC sends only what is in view); null is all of it.
  final SharpCrop? crop;

  /// The zoomed view follows the PC's cursor ([StreamChannel.cursor]) at the rate its samples
  /// arrive, one move per display frame, without rebuilding anything but the picture.
  final bool follow;

  /// Told the zoom and the part of the desktop in view (fractions of the desktop) whenever they
  /// change, so the PC can send just that part.
  final void Function(double zoom, Rect visible)? onView;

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
  (double, Rect)? _view;
  Timer? _viewHold;
  bool _viewDirty = false;
  StreamSubscription<Offset>? _cursorSub;
  bool _following = false;
  Offset? _at;
  bool _moveQueued = false;

  @override
  void initState() {
    super.initState();
    _cursorSub = widget.stream.cursor.listen(_cursorAt);
    widget.zoom?.addListener(_syncFollow);
    _syncFollow();
    _ask();
    _poll = Timer.periodic(widget.pollInterval, (_) => _ask());
  }

  @override
  void dispose() {
    _poll?.cancel();
    _viewHold?.cancel();
    unawaited(_cursorSub?.cancel());
    widget.zoom?.removeListener(_syncFollow);
    if (_following) unawaited(widget.stream.followCursor(false).catchError((_) {}));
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

  @override
  void didUpdateWidget(StreamVideo old) {
    super.didUpdateWidget(old);
    if (old.zoom != widget.zoom) {
      old.zoom?.removeListener(_syncFollow);
      widget.zoom?.addListener(_syncFollow);
    }
    _syncFollow();
  }

  /// The platform sends the cursor only while the view is zoomed and follows it.
  void _syncFollow() {
    final want = widget.follow && (widget.zoom?.zoomed ?? false);
    if (want == _following) return;
    _following = want;
    unawaited(widget.stream.followCursor(want).catchError((_) {}));
  }

  /// A cursor sample: keeps the newest and moves the view once, at the start of the next frame.
  void _cursorAt(Offset at) {
    _at = at;
    if (_moveQueued || !_following) return;
    _moveQueued = true;
    WidgetsBinding.instance.scheduleFrameCallback((_) {
      _moveQueued = false;
      _follow();
    });
  }

  void _follow() {
    final at = _at;
    final zoom = widget.zoom;
    final area = mounted ? context.size : null;
    final picture = _box.currentContext?.size;
    if (!_following || at == null || zoom == null || area == null || picture == null) return;
    zoom.centerOn(at, area, picture);
  }

  /// Aspect ratio of the picture, or null while unknown: the whole desktop's while the PC sends a
  /// crop, whose frames have another shape.
  double? get _aspect {
    final crop = widget.crop;
    if (crop != null && crop.desktopWidth > 0 && crop.desktopHeight > 0) {
      return crop.desktopWidth / crop.desktopHeight;
    }
    final match = RegExp(r'(\d+)\D+(\d+)').firstMatch(widget.resolution);
    if (match == null) return null;
    final w = int.parse(match.group(1)!);
    final h = int.parse(match.group(2)!);
    return w > 0 && h > 0 ? w / h : null;
  }

  /// The size of a laid-out box (the one of the last layout while building), or null.
  static Size? _sizeOf(RenderObject? box) => box is RenderBox && box.hasSize ? box.size : null;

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
    _reportView(box);
    if (rect == _reported) return;
    _reported = rect;
    _ratio = ratio;
    unawaited(
      widget.stream
          .setVideoRect(rect.left, rect.top, rect.width, rect.height, ratio)
          .catchError((_) {}),
    );
  }

  static bool _near(Rect a, Rect b) =>
      (a.left - b.left).abs() < 1e-4 &&
      (a.top - b.top).abs() < 1e-4 &&
      (a.right - b.right).abs() < 1e-4 &&
      (a.bottom - b.bottom).abs() < 1e-4;

  void _reportView(RenderBox picture) {
    final zoom = widget.zoom;
    final onView = widget.onView;
    final area = context.size;
    if (zoom == null || onView == null || area == null) return;
    final visible = zoom.visible(area, picture.size);
    if (visible.isEmpty) return;
    final old = _view;
    if (old != null && old.$1 == zoom.zoom && _near(old.$2, visible)) return;
    // The PC needs the view about ten times a second, not at the cursor's rate.
    if (_viewHold != null) {
      _viewDirty = true;
      return;
    }
    _view = (zoom.zoom, visible);
    onView(zoom.zoom, visible);
    _viewHold = Timer(const Duration(milliseconds: 100), () {
      _viewHold = null;
      if (!_viewDirty || !mounted) return;
      _viewDirty = false;
      _queueReport();
      WidgetsBinding.instance.scheduleFrame();
    });
  }

  /// Ctrl and the wheel zoom, as in the web viewer, over the picture whoever has the keyboard focus
  /// (Ctrl is asked of the system); the capture hands such a turn over unread.
  void _wheel(PointerSignalEvent event) {
    final zoom = widget.zoom;
    final area = context.size;
    if (zoom == null || area == null) return;
    if (event is PointerScrollEvent) {
      final ctrl = HardwareKeyboard.instance.isControlPressed || controlDown();
      if (!widget.captured && !ctrl) return;
      if (event.scrollDelta.dy == 0) return;
      zoom.wheel(
        event.localPosition,
        area,
        zoomIn: event.scrollDelta.dy < 0,
        picture: _box.currentContext?.size,
      );
    } else if (event is PointerScaleEvent) {
      zoom.setZoom(
        zoom.zoom * event.scale,
        event.localPosition,
        area,
        picture: _box.currentContext?.size,
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    _queueReport();
    final texture = _texture;
    if (texture == null) {
      final waiting = widget.waiting;
      return waiting == null ? const SizedBox.shrink() : _waitingText(context, waiting);
    }
    Widget video = Texture(textureId: texture, filterQuality: FilterQuality.medium);
    final crop = widget.crop;
    if (crop != null) {
      // The PC sent only part of the desktop: put it where it belongs in the desktop's plane.
      final frame = video;
      video = LayoutBuilder(
        builder: (context, box) => Stack(
          children: [
            Positioned(
              left: crop.x * box.maxWidth,
              top: crop.y * box.maxHeight,
              width: crop.w * box.maxWidth,
              height: crop.h * box.maxHeight,
              child: frame,
            ),
          ],
        ),
      );
    }
    if (widget.covers case final covers?) video = CoverPictures(covers: covers, picture: video);
    final aspect = _aspect;
    final picture = Center(
      child: aspect == null
          ? SizedBox.expand(key: _box, child: video)
          : AspectRatio(key: _box, aspectRatio: aspect, child: video),
    );
    final Widget shown;
    if (widget.pointer case final pointer?) {
      shown = PointerSurface(stream: widget.stream, pointer: pointer, aspect: aspect, picture: picture);
    } else if (widget.zoom case final zoom?) {
      shown = Listener(
        behavior: HitTestBehavior.translucent,
        onPointerSignal: _wheel,
        child: ClipRect(
          child: ListenableBuilder(
            listenable: zoom,
            builder: (context, child) {
              // The rectangle the platform maps the pointer through moves with the picture.
              _queueReport();
              final area = _sizeOf(this.context.findRenderObject());
              final picture = _sizeOf(_box.currentContext?.findRenderObject());
              final crop = widget.crop;
              // While the PC sends a crop, only what the crop covers can be drawn (see VideoZoom.shown).
              final drawn = area == null || picture == null || crop == null
                  ? null
                  : zoom.shown(area, picture, Rect.fromLTWH(crop.x, crop.y, crop.w, crop.h));
              return Transform(
                transform: drawn == null
                    ? zoom.matrix
                    : (Matrix4.translationValues(drawn.offset.dx, drawn.offset.dy, 0)
                      ..scaleByDouble(drawn.zoom, drawn.zoom, 1, 1)),
                alignment: Alignment.topLeft,
                child: child,
              );
            },
            child: picture,
          ),
        ),
      );
    } else {
      shown = picture;
    }
    final waiting = widget.waiting;
    if (!widget.waitingOverPicture || waiting == null) return shown;
    return Stack(
      fit: StackFit.expand,
      children: [
        shown,
        IgnorePointer(child: _waitingText(context, waiting)),
      ],
    );
  }

  Widget _waitingText(BuildContext context, String waiting) => Center(
        child: Padding(
          padding: const EdgeInsets.all(Space.xl),
          child: Text(
            waiting,
            textAlign: TextAlign.center,
            style: ts(context.type.ui, AppColors.darkTheme.textSecondary),
          ),
        ),
      );
}
