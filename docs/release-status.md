# Release status

BubblePlay is alpha software under [AGPL-3.0-or-later](../LICENSE). Nothing has been published: there is no GitHub release and no version tag. The Windows installer and ZIP exist only as short-lived artifacts of the [package workflow](../.github/workflows/package.yml); the version they carry is in [`VERSION`](../VERSION).

One operator runs one relay (`relay-rs/`, in Docker or on Cloudflare Workers) for their own PCs and viewers; each session pairs one PC with one viewer. Viewers are the browser (desktop Chromium), the Windows app and the Android app; the Android app has the gaps listed in [Android streaming](app/android-streaming.md). The native Android app was replaced on 2026-12-28 by the Flutter app under the same id. Multi-user accounts and public command execution are outside this product.

## Available evidence

- **Checks and App workflows** (GitHub-hosted runners): tests and lints for the relay, host, Windows client core, browser viewer, Android Kotlin code and Flutter app, plus the relay container build and the Cloudflare build against a local workerd ([development](development.md#relay-and-release-checks)).
- **End-to-end workflow**: the real host, relay and Windows app on one hosted Windows machine, and the browser viewer in headless Chrome: pairing, input, decoder recovery, sealed picture, sound and files, and streaming with an alpha.4 host or viewer ([what the suites prove](../e2e/README.md#what-the-suites-prove)).
- **Package workflow**: builds the ZIP and the one-file installer with the host, tray, helpers and Windows app, then installs, upgrades, updates and removes them on a disposable machine ([installer and updates](installer-and-updates.md#tested-end-to-end)).
- **Real hardware**: NVENC and the NVIDIA Media Foundation encoder on one NVIDIA PC; software encoding on a virtual machine without a GPU ([encoders](architecture/encoders.md)).

The hosted machines have no GPU, no sound device and no real network between host and viewer, and the end-to-end host records input instead of injecting it. These runs therefore say nothing about hardware encoding and decoding, real input injection, UAC and lock-screen capture, or behavior on a slow or lossy connection ([limits](../e2e/README.md#what-it-cannot-cover)).

## Before publication

1. Complete independent operator setup on the documented Docker image (`relay-rs/Dockerfile`).
2. Connect a real Windows PC and each viewer through that relay over a real network: verify frames, sound, cursor/input, clipboard, file transfer, held large native drops, reconnects and slow-peer behavior. Test the intended WebRTC/TURN or restrictive-network routes separately.
3. Prove a clean Windows installation, update and removal on another PC, including the UAC prompt, which the hosted machines never show. Android needs its own packaged/device acceptance.
4. Publish the versioned source and downloads with hashes, notices and the signed update manifest ([releasing](installer-and-updates.md#releasing)).

The target is Windows x64. NVIDIA is the tested hardware encoder; AMD and Intel hardware encoding is experimental and untested. The Windows programs and the installer have no code-signing certificate. Secure desktops, including lock screens and UAC prompts, are captured by a SYSTEM helper that only an Admin mode install contains; approving a UAC prompt from a remote session works on a real PC, the lock screen is not confirmed yet ([secure desktop](architecture/secure-desktop.md)). See [security and privacy](security-and-privacy.md) for relay visibility and elevated-input boundaries, and the [roadmap](roadmap.md) for planned work.

Local deployment logs, owner infrastructure, benchmark artifacts and older troubleshooting records are not public setup instructions. Current guides live in [this documentation tree](README.md); acceptance records should identify the exact build, environment and checks performed.
