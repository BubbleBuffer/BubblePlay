import 'dart:async';

import 'package:flutter/widgets.dart';

import 'stream_channel.dart';

/// Reports to the platform where the session chrome sits over the video.
///
/// The chrome (tab, strip, panels, notices) shares the window with the video. On Windows the
/// native capture takes the mouse for the remote PC wherever the video is, so it must know which
/// parts of the video the app's own controls cover: a click there stays with Flutter. Wrap each
/// piece of chrome in a [ChromeRegion] below one [ChromeScope]; the scope sends the rectangles
/// after any frame that changed them.
class ChromeScope extends StatefulWidget {
  const ChromeScope({
    super.key,
    required this.stream,
    required this.enabled,
    required this.child,
  });

  final StreamChannel stream;

  /// Only Windows needs the rectangles (its capture shares the window with the chrome).
  final bool enabled;
  final Widget child;

  @override
  State<ChromeScope> createState() => _ChromeScopeState();
}

class _ChromeScopeState extends State<ChromeScope> {
  final _regions = <_ChromeRegionState>{};
  List<Rect> _reported = const [];
  bool _disposed = false;
  ModalRoute<dynamic>? _route;

  @override
  void initState() {
    super.initState();
    _afterFrame();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _route = ModalRoute.of(context);
  }

  @override
  void dispose() {
    _disposed = true;
    if (widget.enabled && _reported.isNotEmpty) {
      unawaited(widget.stream.setChromeRects(const []).catchError((_) {}));
    }
    super.dispose();
  }

  /// Checks the rectangles after every frame: layout can move a region without rebuilding it.
  void _afterFrame() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_disposed) return;
      if (widget.enabled) _report();
      _afterFrame();
    });
  }

  void _report() {
    final ratio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1;
    // A dialog, panel or menu route above the session covers the whole window: every click
    // belongs to it, and the remote PC must neither get the click nor the keys that follow.
    final covered = _route != null && !_route!.isCurrent;
    final size = MediaQuery.maybeSizeOf(context);
    final rects = <Rect>[
      if (covered && size != null)
        Rect.fromLTWH(0, 0, size.width * ratio, size.height * ratio)
      else
        for (final region in _regions) ?region.rect(ratio),
    ];
    if (_sameRects(rects, _reported)) return;
    _reported = rects;
    unawaited(widget.stream.setChromeRects(rects).catchError((_) {}));
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

bool _sameRects(List<Rect> a, List<Rect> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

/// A piece of session chrome: pointer input over it is the app's, never the remote PC's.
class ChromeRegion extends StatefulWidget {
  const ChromeRegion({super.key, required this.child});

  final Widget child;

  @override
  State<ChromeRegion> createState() => _ChromeRegionState();
}

class _ChromeRegionState extends State<ChromeRegion> {
  _ChromeScopeState? _scope;

  @override
  void initState() {
    super.initState();
    _scope = context.findAncestorStateOfType<_ChromeScopeState>();
    _scope?._regions.add(this);
  }

  @override
  void dispose() {
    _scope?._regions.remove(this);
    super.dispose();
  }

  /// Where the child sits, in physical pixels of the window; null before it has a layout.
  Rect? rect(double ratio) {
    final box = context.findRenderObject();
    if (box is! RenderBox || !box.attached || !box.hasSize) return null;
    // Two opposite corners, so a transform above the child (a scaling FittedBox) counts.
    final corner = box.localToGlobal(Offset.zero);
    final far = box.localToGlobal(box.size.bottomRight(Offset.zero));
    return Rect.fromPoints(corner * ratio, far * ratio);
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
