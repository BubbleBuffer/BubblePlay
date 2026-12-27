import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../app_tokens.dart';

/// The PC's cursor shapes, in the order of their wire ids (fixtures/cursor-types.json), with the
/// system cursor a physical mouse gets over the picture.
enum CursorShape {
  arrow(SystemMouseCursors.basic),
  text(SystemMouseCursors.text),
  pointer(SystemMouseCursors.click),
  crosshair(SystemMouseCursors.precise),
  move(SystemMouseCursors.allScroll),
  resizeNS(SystemMouseCursors.resizeUpDown),
  resizeEW(SystemMouseCursors.resizeLeftRight),
  resizeNESW(SystemMouseCursors.resizeUpRightDownLeft),
  resizeNWSE(SystemMouseCursors.resizeUpLeftDownRight),
  wait(SystemMouseCursors.wait),
  progress(SystemMouseCursors.progress),
  notAllowed(SystemMouseCursors.noDrop),
  help(SystemMouseCursors.help),
  upArrow(SystemMouseCursors.basic),
  hidden(SystemMouseCursors.none);

  const CursorShape(this.system);

  final MouseCursor system;

  static CursorShape fromWire(int id) => id >= 0 && id < values.length ? values[id] : arrow;
}

/// Draws [shape] with its hotspot at [at], as the native app's `CursorView` does.
///
/// It exists in Dart because the video is a Flutter texture here: the native view would lie over
/// the session's controls too. Where the cursor is and whether it shows stays the platform's.
void paintCursor(Canvas canvas, Offset at, CursorShape shape) {
  final (body, lines) = _glyph(shape);
  canvas
    ..save()
    ..translate(at.dx, at.dy)
    ..scale(CursorStyle.scale)
    ..drawPath(body, _paint(cursorInk))
    ..drawPath(body, _paint(cursorOutline, CursorStyle.outline))
    ..drawPath(lines, _paint(cursorOutline, CursorStyle.lineOutline))
    ..drawPath(lines, _paint(cursorInk, CursorStyle.line))
    ..restore();
}

Paint _paint(Color color, [double? stroke]) {
  final paint = Paint()..color = color;
  if (stroke == null) return paint;
  return paint
    ..style = PaintingStyle.stroke
    ..strokeJoin = StrokeJoin.round
    ..strokeCap = StrokeCap.round
    ..strokeWidth = stroke;
}

/// A shape as a filled body and as lines, both around the hotspot at the origin.
(Path, Path) _glyph(CursorShape shape) {
  final body = Path();
  final lines = Path();
  void line(double x1, double y1, double x2, double y2) => lines
    ..moveTo(x1, y1)
    ..lineTo(x2, y2);
  void polygon(List<Offset> points) => body.addPolygon(points, true);
  void arrow() => polygon(const [
        Offset.zero, Offset(0, 17), Offset(4.2, 13), Offset(7, 19.5), //
        Offset(9.6, 18.4), Offset(6.9, 12.2), Offset(12.5, 12.2),
      ]);
  void doubleArrow(double degrees) {
    final turn = Matrix4.rotationZ(degrees * math.pi / 180);
    final flat = Path()
      ..moveTo(-9, 0)
      ..lineTo(9, 0);
    for (final side in const [-1.0, 1.0]) {
      flat
        ..moveTo(5 * side, -4)
        ..lineTo(9 * side, 0)
        ..lineTo(5 * side, 4);
    }
    lines.addPath(flat, Offset.zero, matrix4: turn.storage);
  }

  switch (shape) {
    case CursorShape.arrow:
      arrow();
    case CursorShape.text:
      line(0, -9, 0, 9);
      line(-4, -9, 4, -9);
      line(-4, 9, 4, 9);
    case CursorShape.pointer:
      // The fingertip is the hotspot, as the arrow's tip is.
      body
        ..moveTo(-2, 11)
        ..lineTo(-2, 2)
        ..quadraticBezierTo(-2, 0, 0, 0)
        ..quadraticBezierTo(2, 0, 2, 2)
        ..lineTo(2, 8)
        ..quadraticBezierTo(4, 5, 6, 8)
        ..quadraticBezierTo(8, 6, 10, 9)
        ..quadraticBezierTo(13, 8, 13, 12)
        ..lineTo(12, 18)
        ..quadraticBezierTo(11, 21, 8, 21)
        ..lineTo(3, 21)
        ..quadraticBezierTo(1, 21, -1, 18)
        ..lineTo(-5, 13)
        ..quadraticBezierTo(-7, 10, -4, 10)
        ..close();
    case CursorShape.crosshair:
      line(-10, 0, 10, 0);
      line(0, -10, 0, 10);
    case CursorShape.move:
      doubleArrow(0);
      doubleArrow(90);
    case CursorShape.resizeNS:
      doubleArrow(90);
    case CursorShape.resizeEW:
      doubleArrow(0);
    case CursorShape.resizeNESW:
      doubleArrow(-45);
    case CursorShape.resizeNWSE:
      doubleArrow(45);
    case CursorShape.wait:
      polygon(const [
        Offset(-6, -9), Offset(6, -9), Offset(6, -6), Offset(2, 0), Offset(6, 6), //
        Offset(6, 9), Offset(-6, 9), Offset(-6, 6), Offset(-2, 0), Offset(-6, -6),
      ]);
    case CursorShape.progress:
      arrow();
      lines.addOval(Rect.fromCircle(center: const Offset(18, 6), radius: 4));
      line(18, 3, 18, 6);
      line(18, 6, 20, 7);
    case CursorShape.notAllowed:
      lines.addOval(Rect.fromCircle(center: Offset.zero, radius: 8));
      line(-5.6, -5.6, 5.6, 5.6);
    case CursorShape.help:
      arrow();
      lines
        ..moveTo(15, 3)
        ..cubicTo(15, -1, 22, -1, 22, 3)
        ..cubicTo(22, 6, 18, 5, 18, 8)
        ..addOval(Rect.fromCircle(center: const Offset(18, 11), radius: .3));
    case CursorShape.upArrow:
      polygon(const [
        Offset.zero, Offset(-6, 7), Offset(-2, 7), Offset(-2, 18), //
        Offset(2, 18), Offset(2, 7), Offset(6, 7),
      ]);
    case CursorShape.hidden:
      break;
  }
  return (body, lines);
}
