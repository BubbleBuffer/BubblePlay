# BubblePlay icon

The icon is the screen cat with a mouse cursor on the end of its tail, on a blue tile (`#A8C4E4`). The master, the standard and the export tool for all the family's app icons live in BubbleBufferDesign, `iconography/app-icons/`. The files below are generated there with `python rollout.py bubbleplay <this repo>`; don't edit them by hand.

- `bubbleplay-icon.svg`: the icon on the 108-unit Android canvas. The visible square is the central 72 units.
- `out/bubbleplay-tile.svg` and `worker/public/favicon.svg`, `favicon-32.png`: the visible icon with rounded corners.
- `out/bubbleplay-tight.svg`: the cat alone.
- `out/bubbleplay.ico`: 16 to 256 px. Icon resource 1 (the exe and Start-menu icon) in both binaries, and the Flutter app's Windows icon.
- `out/bubbleplay-tray.ico` and `out/bubbleplay-tray-dark.ico`: 16 to 48 px, the cat alone. The dark one has a light rim so it stands out on a dark taskbar. Icon resources 2 and 3 in the tray binary.
- `android/app/src/main/res/` and `app/android/app/src/main/res/`: launcher icons, adaptive layers and the monochrome layer for themed icons.

`host/build.rs` compiles the ICO files with the Windows SDK's `rc.exe` (MSVC; override its path with `RC`).
