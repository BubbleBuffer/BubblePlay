// BubblePlay's own layout values: the sizes particular to this app's screens. Shared steps
// (spacing, control heights, type, colours) come from bb_tokens; bb_lints accepts raw values
// only in token files like this one.

import 'package:flutter/widgets.dart';

/// The largest system text scale the app follows.
const maxTextScale = 2.0;

/// Widths and heights of BubblePlay's own surfaces.
abstract final class AppSizes {
  /// The centred column an enrolment step sits in on a wider window.
  static const double stepPage = 440;

  /// The This PC pane beside the PC list, and the widest the PC list grows on a large window.
  static const double thisPcPane = 420, connectPane = 760;

  /// The share of the window's height a pairing or enrolment panel takes at most.
  static const double flowPaneHeight = .86;

  /// The settings panel on a wider window.
  static const double settingsWidth = 560, settingsMaxHeight = 900;

  /// The value column of a settings row (the device ID) on a wider window.
  static const double settingsValue = 240;

  /// The display picker panel's largest height on a wider window.
  static const double displayPicker = 420;

  /// The share of a phone's height below the status bar the Keys panel takes at most.
  static const double keysPanelShare = .55;

  /// The narrowest single row of Paste, Copy, Alt Tab and Shortcuts in the Keys panel with every
  /// label on one line, at text scale 1.
  static const double keysActionsRow = 344;

  /// Notices over the session video.
  static const double sessionNotice = 620;

  /// The drop veil's card in the middle, and its badge and marker beside the pointer.
  static const double dropCard = 420, dropBadge = 252, dropMarker = 18;
}

/// Behind the session video: the picture's own black, the same in both themes.
const videoBackdrop = Color(0xFF000000);

/// The PC's cursor over the picture: white with a black edge on any desktop, as in the native app.
const cursorInk = Color(0xFFFFFFFF), cursorOutline = Color(0xFF000000);

/// The strokes of the PC's cursor, in the units of its glyphs, and the size it is drawn at.
abstract final class CursorStyle {
  static const double scale = 1.1, outline = 1.2, line = 1.7, lineOutline = 3.8;
}
