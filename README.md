<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="design/readme/bubbleplay-dark.svg">
    <img src="design/readme/bubbleplay-light.svg" alt="BubblePlay" width="388">
  </picture>
</p>

<p align="center">Stream your Windows desktop to a browser, another Windows PC or an Android phone, with native cursor shapes, keyboard and mouse input, clipboard sharing, and file transfer. Use WebRTC or WebSocket streaming through your own relay.</p>

BubblePlay is alpha software under the GNU Affero General Public License v3.0 or later (AGPL-3.0-or-later). There is no public release yet: the Windows installer and ZIP exist only as build artifacts of the [package workflow](.github/workflows/package.yml), and [release status](docs/release-status.md) lists what is left before the first one. You run your own relay: the Rust relay in a Docker container, or on Cloudflare Workers ([relay setup](relay-rs/README.md)). A new browser must be approved through an ntfy notification ([site gate](docs/architecture/device-keys.md#site-gate)); it then unlocks or creates a device key and picks your PC ([browser viewer](docs/browser-viewer.md)).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="app/test/screens/goldens/home_three_desktop_dark.png">
    <img src="app/test/screens/goldens/home_three_desktop_light.png" alt="The Windows app with sample data, showing its PC list: three paired PCs with their IDs, connection state and Connect buttons" width="100%">
  </picture>
</p>

## What it is

- **Windows host.** A per-user tray app and host capture the desktop with DXGI and encode it with NVENC, falling back to a Media Foundation hardware encoder and then to Microsoft's software encoder ([encoders](docs/architecture/encoders.md)). It runs as the signed-in user. The optional Admin mode install adds an elevated helper for input in elevated applications and a SYSTEM helper that captures UAC prompts and the lock screen.
- **WebRTC or WebSocket media.** Video goes over WebRTC (str0m on the host), directly or through a configured TURN server, or over a TLS WebSocket through the relay. The browser viewer can use either; the Windows and Android apps use the WebSocket path.
- **Your own relay.** The relay is one Rust codebase (`relay-rs`): an axum server you run in Docker, or a Cloudflare Workers build with Durable Objects. It handles signaling and serves the browser viewer.
- **Device keys, no passwords.** Every viewer holds a device key and proves it to the relay; a PC accepts a device only after pairing. Control, input and clipboard messages are encrypted end to end between viewer and PC, and so are picture, sound and files when both sides support it ([relay end-to-end encryption](docs/architecture/relay-e2ee.md)). A new browser is held at a silent site gate until you approve it through an ntfy notification.
- **Viewers.** A browser viewer for desktop Chromium, a Windows app (Flutter with a Rust core, part of the Windows package) and a native Android app; Android device acceptance is pending. The Flutter app also runs on Android, with the gaps listed in [Android streaming](docs/app/android-streaming.md).
- **Desktop interaction.** Native cursor shapes, keyboard and mouse input, text and image clipboard sharing, uploads to the PC, and downloads of files the PC offers.

<p align="center">
  <img src="design/readme/shots/android-setup.png" alt="BubblePlay on Android: first-run device key setup" width="250">
  &nbsp;
  <img src="design/readme/shots/android-pcs.png" alt="BubblePlay on Android: the PC list" width="250">
  &nbsp;
  <img src="design/readme/shots/android-pair.png" alt="BubblePlay on Android: pairing a new PC" width="250">
</p>

## Get started

The Windows host requires **Windows x64**. An NVIDIA GPU with its display driver is the hardware path that has been tested; AMD and Intel hardware encoding is experimental and untested, and a PC without a usable hardware encoder uses software encoding. View it with a desktop Chromium browser, the Windows app or the Android app.

- [Windows installation and first connection](docs/windows-quickstart.md)
- [Relay setup (Docker and Cloudflare Workers)](relay-rs/README.md)
- [Documentation](docs/README.md)
- [Flutter app for Windows and Android](docs/app/README.md)
- [Build and development checks](docs/development.md)
- [Architecture and feature contracts](docs/architecture/README.md)
- [Native Android client](android/README.md)

Docker runs the site gate and relay ([relay-rs/Dockerfile](relay-rs/Dockerfile)). Desktop capture and encoding run on the native Windows host. CI builds the relay container and runs [end-to-end tests](e2e/README.md) of the real host, relay, Windows app and browser viewer on one hosted Windows machine; acceptance of the Docker image and of a stream from a real PC over a real network remains pending.

See [release status](docs/release-status.md) for the remaining acceptance checks. Contributors can start with the [repository map and checks](docs/development.md).

## How it fits together

```mermaid
flowchart LR
  host["Windows host<br/>tray, capture, encoder"] <-- "signaling, WSS media" --> relay["Relay<br/>Docker or Workers"]
  relay <-- "signaling, WSS media, browser assets" --> viewers["Viewers<br/>browser, Windows, Android"]
  host <-. "WebRTC media (browser)" .-> viewers
  relay -. "site gate approval" .-> ntfy["ntfy"]
```

| Part | Path | What it is |
| --- | --- | --- |
| bubbleplay-host | [`host/`](host) | BubblePlay streaming host: DXGI capture, NVENC and Media Foundation encoding, str0m WebRTC, input, clipboard, files and the tray |
| bp-relay-core | [`relay-rs/core/`](relay-rs/core) | Sans-IO protocol validation, wire size limits and routing state machine for the relay |
| bp-relay-server | [`relay-rs/server/`](relay-rs/server) | Native axum and tokio shell of the relay: config, state files, subcommands, static assets |
| bp-relay-worker | [`relay-rs/worker/`](relay-rs/worker) | Cloudflare Workers adapter: Durable Objects driving the relay core over hibernating WebSockets |
| bp-device-key | [`crates/bp-device-key/`](crates/bp-device-key) | Device-key primitives: device IDs, relay proofs and the key file, encrypted when it has a passphrase |
| Browser viewer | [`worker/public/`](worker/public) | Browser receiver served by the relay, with no frontend bundler |
| BubblePlay app | [`app/`](app) | Flutter app for Windows and Android; its Windows core is [`app/rust/`](app/rust) on top of `client-win` |
| bubbleplay-client | [`client-win/`](client-win) | Rust streaming, decoding and input core of the Windows app, with a command-line tool for development |
| Native Android app | [`android/`](android) | Native Kotlin receiver, gestures, codec and APK build |

## Desktop interaction

The browser translates Windows cursor types into native local cursors. Clipboard sharing supports text and images, subject to browser permissions. Drag files onto a compatible remote Windows application to supply virtual files, or use the Files menu to upload them into `Downloads\BubblePlay`. Mobile interaction has its own client and validation scope.

Remote input acts with the permissions of the Windows user. Secure desktops, including lock screens and UAC prompts, are captured by a SYSTEM helper; approving a UAC prompt from a remote session works on a real PC, the lock screen is not confirmed yet. The Windows programs and the installer have no code-signing certificate, so Windows may warn about them.

## Privacy

TLS protects each WebSocket connection. Control, input and clipboard messages are encrypted end to end. Picture, sound and files over the relay are too when both the PC and the viewer support it; with an older host or viewer the relay can read them. The relay always sees sizes and timing, and it serves the browser viewer's code, so run it on infrastructure you trust. WebRTC media uses its own encrypted transport. See [security and privacy](docs/security-and-privacy.md) for authentication and platform boundaries.

Private command-execution companion components are excluded from the public relay and Windows package. The optional Windows admin-input helper has a separate, limited purpose.

## Build

CI pins Rust 1.97.1, Node 22 and 24, and Temurin JDK 17. The commands below are the ones it runs, from the repository root.

```sh
# Relay
(cd relay-rs && cargo test --locked --workspace --no-fail-fast)
(cd relay-rs && cargo check --locked -p bp-relay-core --target wasm32-unknown-unknown)
docker build -f relay-rs/Dockerfile .

# Browser viewer and repository checks
node tools/check.mjs client
node --test tools/tests/*.test.mjs

# Windows host and client (Windows x64)
cargo fetch --locked --manifest-path host/Cargo.toml
node tools/check.mjs host
cargo clippy --locked --offline --manifest-path host/Cargo.toml --all-targets -- -D warnings
cargo fetch --locked --manifest-path client-win/Cargo.toml
cargo test --locked --offline --manifest-path client-win/Cargo.toml

# Flutter app (Flutter 3.47.5; the Rust core and the Windows build need Windows x64)
(cd app && flutter pub get && dart analyze --fatal-infos && flutter test)
cargo test --locked --manifest-path app/rust/Cargo.toml --no-fail-fast
(cd app && flutter build windows --release)

# Native Android app (Gradle 8.14.3 wrapper, AGP 8.13.0, Kotlin 2.2.21, compileSdk 35)
(cd android && bash ./gradlew --no-daemon testDebugUnitTest lintDebug)
(cd android && bash ./gradlew --no-daemon assembleRelease)
```

The Cloudflare Workers build uses `worker-build` 0.8.7 and `wrangler` 4.148.0. See [development](docs/development.md) for the full checks and release packaging.

## Licence

BubblePlay is licensed under the [GNU Affero General Public License v3.0 or later](LICENSE) (`AGPL-3.0-or-later`). If you run a modified relay or host for other people, you must offer them its source. Third-party components retain their own licenses; see [dependency notices](docs/THIRD-PARTY-NOTICES.md).

BubblePlay is made by [BubbleBuffer](https://0xbubbuff.de).
