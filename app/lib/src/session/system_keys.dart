import 'dart:ffi' as ffi;
import 'dart:io' show Platform;

int Function(int)? _asyncKeyState;

/// Whether Ctrl is down in the system, whichever window has the keyboard focus. Flutter's own
/// keyboard state knows Ctrl only while this window is focused, and the wheel reaches the window
/// under the pointer, so a Ctrl and wheel turn over an unfocused picture is seen only here. Windows
/// only (plain Win32, no extra package); false anywhere else or when the call is not there.
bool systemControlDown() {
  if (!Platform.isWindows) return false;
  try {
    final state = _asyncKeyState ??= ffi.DynamicLibrary.open('user32.dll')
        .lookupFunction<ffi.Int16 Function(ffi.Int32), int Function(int)>('GetAsyncKeyState');
    return state(0x11) < 0;
  } catch (_) {
    return false;
  }
}

/// What the picture asks for Ctrl; the tests put their own.
bool Function() controlDown = systemControlDown;
