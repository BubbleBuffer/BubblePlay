import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../app_tokens.dart';

/// The last frame of a session that is coming back.
@immutable
class FrozenPicture {
  const FrozenPicture(this.image, {this.waiting = true});

  final ImageProvider image;

  /// The session reconnects; false once it says what is wrong instead.
  final bool waiting;
}

/// What stands over the video while there is no live picture (Android). The platform decides when.
abstract interface class StreamCovers {
  ValueListenable<FrozenPicture?> get frozen;

  /// The monitor the PC just switched to, until its first live frame.
  ValueListenable<ImageProvider?> get preview;
}

/// The Android side of [StreamCovers]: `bubbleplay/covers` (`StreamCovers.kt`).
class MethodStreamCovers implements StreamCovers {
  MethodStreamCovers() {
    _channel.setMethodCallHandler(_call);
  }

  static const _channel = MethodChannel('bubbleplay/covers');
  final _frozen = _Cover<FrozenPicture>();
  final _preview = _Cover<ImageProvider>();

  @override
  ValueListenable<FrozenPicture?> get frozen => _frozen.shown;
  @override
  ValueListenable<ImageProvider?> get preview => _preview.shown;

  Future<Object?> _call(MethodCall call) async {
    final at = call.arguments;
    if (at is! Map) return null;
    final jpeg = at['jpeg'] as Uint8List?;
    if (call.method == 'frozen') {
      _frozen.set(jpeg, (image) => FrozenPicture(image, waiting: at['waiting'] == true));
    } else if (call.method == 'preview') {
      _preview.set(jpeg, (image) => image);
    }
    return null;
  }
}

/// One picture at a time. It shows once it is decoded, so it never starts black, and leaves no copy
/// in the image cache when it goes.
class _Cover<T extends Object> {
  final shown = ValueNotifier<T?>(null);
  MemoryImage? _image;
  ImageStream? _stream;
  ImageStreamListener? _listener;

  void set(Uint8List? jpeg, T Function(ImageProvider image) make) {
    if (_listener case final listener?) _stream?.removeListener(listener);
    if (_image case final image?) unawaited(image.evict());
    _image = _stream = _listener = null;
    if (jpeg == null) {
      shown.value = null;
      return;
    }
    final image = _image = MemoryImage(jpeg);
    final listener = _listener = ImageStreamListener(
      (info, _) {
        info.dispose();
        if (_image == image) shown.value = make(image);
      },
      onError: (_, _) {
        if (_image == image) shown.value = null;
      },
    );
    _stream = image.resolve(ImageConfiguration.empty)..addListener(listener);
  }
}

/// The covers over the picture, of its size: they follow its zoom.
class CoverPictures extends StatelessWidget {
  const CoverPictures({super.key, required this.covers, required this.picture});

  final StreamCovers covers;
  final Widget picture;

  @override
  Widget build(BuildContext context) => Stack(
        fit: StackFit.expand,
        children: [
          picture,
          _FadesOut(value: covers.preview, child: _image),
          _FadesOut(
            value: covers.frozen,
            child: (frozen) => ColorFiltered(
              // Darker than a live one.
              colorFilter: ColorFilter.mode(videoBackdrop.withValues(alpha: Alpha.wash), BlendMode.srcATop),
              child: _image(frozen.image),
            ),
          ),
        ],
      );

  static Widget _image(ImageProvider image) =>
      Image(image: image, fit: BoxFit.fill, gaplessPlayback: true, filterQuality: FilterQuality.medium);
}

/// "Reconnecting" in the middle of the last frame, whatever the zoom.
class CoverLabel extends StatelessWidget {
  const CoverLabel({super.key, required this.covers});

  final StreamCovers covers;

  @override
  Widget build(BuildContext context) => IgnorePointer(
        child: _FadesOut(
          value: covers.frozen,
          child: (frozen) => Center(
            child: frozen.waiting
                ? Text('Reconnecting\u2026', style: ts(context.type.ui, AppColors.darkTheme.textPrimary))
                : null,
          ),
        ),
      );
}

/// Shows [value] at once and fades it out when it goes.
class _FadesOut<T extends Object> extends StatelessWidget {
  const _FadesOut({required this.value, required this.child});

  final ValueListenable<T?> value;
  final Widget Function(T value) child;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
        valueListenable: value,
        builder: (context, now, _) => AnimatedSwitcher(
          duration: Duration.zero,
          reverseDuration: Motion.of(context).fast,
          layoutBuilder: (current, previous) => Stack(fit: StackFit.expand, children: [...previous, ?current]),
          child: now == null
              ? const SizedBox.expand(key: ValueKey('gone'))
              : KeyedSubtree(key: const ValueKey('shown'), child: child(now)),
        ),
      );
}
