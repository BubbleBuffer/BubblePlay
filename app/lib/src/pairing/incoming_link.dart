import 'dart:async';

import 'package:bb_ui/bb_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' hide Action, Flow;

import '../app_controller.dart';
import '../model/model.dart';
import 'relay_address.dart';

/// The `bubbleplay://pair` links other apps open. The platform reads and checks them; [take] gives
/// a link once.
abstract interface class IncomingLinks {
  /// A link is waiting.
  Stream<void> get arrived;

  Future<IncomingLink?> take();
}

/// What another app's link names, or that it could not be read ([parts] is null).
class IncomingLink {
  const IncomingLink(this.parts);

  final PairDraft? parts;
}

/// The Android side of [IncomingLinks]: `bubbleplay/links` (`LinkInbox.kt`).
class MethodIncomingLinks implements IncomingLinks {
  MethodIncomingLinks() {
    _channel.setMethodCallHandler((call) async {
      if (call.method == 'arrived') _arrived.add(null);
    });
  }

  static const _channel = MethodChannel('bubbleplay/links');
  final _arrived = StreamController<void>.broadcast();

  @override
  Stream<void> get arrived => _arrived.stream;

  @override
  Future<IncomingLink?> take() async {
    final link = await _channel.invokeMapMethod<String, String>('take');
    if (link == null) return null;
    if (link case {'pcId': final pcId, 'code': final code, 'relay': final relay}) {
      return IncomingLink(PairDraft(pcId: pcId, code: code, relay: relayDisplay(relay)));
    }
    return const IncomingLink(null);
  }
}

/// Opens Add a PC with the parts of a link filled in. Anyone can send such a link, so this is all it
/// does: the person sees which PC and relay it names and presses Pair, or not. The link is held in
/// memory only and never logged, because it carries the one-time code. It waits while this device's
/// key is not unlocked yet; it never ends a session or a pairing that is running.
class LinkOpener {
  LinkOpener(this.links, this.controller, this.navigator) {
    _arrived = links.arrived.listen((_) => unawaited(_take()));
    controller.addListener(_open);
    unawaited(_take());
  }

  final IncomingLinks links;
  final AppController controller;
  final GlobalKey<NavigatorState> navigator;
  late final StreamSubscription<void> _arrived;
  PairDraft? _held;

  Future<void> _take() async {
    final IncomingLink? link;
    try {
      link = await links.take();
    } on PlatformException {
      return;
    }
    if (link == null) return;
    if (link.parts == null) return _say('That link is not a valid pairing link');
    _held = link.parts;
    _open();
  }

  void _open() {
    final parts = _held;
    final state = controller.state;
    if (parts == null || state == null || state.flow is Enroll) return;
    _held = null;
    if (state.session != null) return _say('Leave the session to open a pairing link');
    final busy = switch (state.flow) {
      PairConfirm(:final outcome) || Approval(:final outcome) => outcome is Waiting,
      _ => false,
    };
    if (busy) return _say('Another connection is waiting. The pairing link was not opened');
    navigator.currentState?.popUntil((route) => route.isFirst);
    controller.incomingLink.value = parts;
    unawaited(controller.act(const StartPairing()));
  }

  void _say(String text) {
    final context = navigator.currentContext;
    if (context == null || !context.mounted) return;
    showToast(
      context,
      margin: const EdgeInsets.fromLTRB(Space.md, Space.xxxl, Space.md, 0),
      builder: (context, progress) => ToastCard(title: text, progress: progress),
    );
  }

  void dispose() {
    unawaited(_arrived.cancel());
    controller.removeListener(_open);
  }
}
