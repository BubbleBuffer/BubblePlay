import 'package:flutter/widgets.dart';

/// Gives the first text field below [root] the focus; with [key], the first one below the widget
/// that carries that key. Used once after the first frame where a kit panel's own focus has won
/// over a field's `autofocus`. Returns whether a field was found.
bool focusFirstField(Element root, {Key? key}) {
  var found = false;
  void field(Element element) {
    if (found) return;
    final widget = element.widget;
    if (widget is EditableText) {
      widget.focusNode.requestFocus();
      found = true;
      return;
    }
    element.visitChildren(field);
  }

  void search(Element element) {
    if (found) return;
    if (key == null || element.widget.key == key) {
      field(element);
      return;
    }
    element.visitChildren(search);
  }

  root.visitChildren(search);
  return found;
}
