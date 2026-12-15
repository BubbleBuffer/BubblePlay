import 'dart:convert';
import 'dart:ffi' as ffi;

/// Sends one command line to the tray's update pipe (`docs/installer-and-updates.md`). The tray accepts it only
/// from the installed `bubbleplay_app.exe`: it checks this process, not a file or a password. True when the line
/// was written. Windows only; the plain Win32 calls keep this free of extra packages.
bool sendToUpdatePipe(String pipeName, String line) {
  final kernel = ffi.DynamicLibrary.open('kernel32.dll');
  final getHeap = kernel.lookupFunction<ffi.IntPtr Function(), int Function()>('GetProcessHeap');
  final heapAlloc = kernel.lookupFunction<
    ffi.IntPtr Function(ffi.IntPtr, ffi.Uint32, ffi.IntPtr),
    int Function(int, int, int)
  >('HeapAlloc');
  final heapFree = kernel.lookupFunction<
    ffi.Int32 Function(ffi.IntPtr, ffi.Uint32, ffi.IntPtr),
    int Function(int, int, int)
  >('HeapFree');
  final createFile = kernel.lookupFunction<
    ffi.IntPtr Function(ffi.IntPtr, ffi.Uint32, ffi.Uint32, ffi.IntPtr, ffi.Uint32, ffi.Uint32, ffi.IntPtr),
    int Function(int, int, int, int, int, int, int)
  >('CreateFileW');
  final writeFile = kernel.lookupFunction<
    ffi.Int32 Function(ffi.IntPtr, ffi.IntPtr, ffi.Uint32, ffi.IntPtr, ffi.IntPtr),
    int Function(int, int, int, int, int)
  >('WriteFile');
  final closeHandle = kernel.lookupFunction<ffi.Int32 Function(ffi.IntPtr), int Function(int)>('CloseHandle');

  final name = pipeName.codeUnits;
  final data = utf8.encode('$line\n');
  final nameBytes = (name.length + 1) * 2;
  final dataOffset = (nameBytes + 7) & ~7;
  final writtenOffset = (dataOffset + data.length + 7) & ~7;
  final total = writtenOffset + 8;
  final heap = getHeap();
  const heapZeroMemory = 0x8;
  final block = heapAlloc(heap, heapZeroMemory, total);
  if (block == 0) return false;
  try {
    ffi.Pointer<ffi.Uint16>.fromAddress(block).asTypedList(name.length + 1).setAll(0, name);
    ffi.Pointer<ffi.Uint8>.fromAddress(block + dataOffset).asTypedList(data.length).setAll(0, data);
    const genericWrite = 0x40000000;
    const shareReadWrite = 3;
    const openExisting = 3;
    final handle = createFile(block, genericWrite, shareReadWrite, 0, openExisting, 0, 0);
    if (handle == -1 || handle == 0) return false;
    try {
      final ok = writeFile(handle, block + dataOffset, data.length, block + writtenOffset, 0);
      return ok != 0;
    } finally {
      closeHandle(handle);
    }
  } finally {
    heapFree(heap, 0, block);
  }
}
