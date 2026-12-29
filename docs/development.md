# Development

Run development commands below from the repository root. For the public product and installation guide, start at [the documentation index](README.md).

## Repository map

| Path | What to change here |
| --- | --- |
| [`host/`](../host) | Rust Windows capture/encoding, input, clipboard, files, tray and optional admin-input helper; the retired LocalSystem service path was removed |
| [`relay-rs/`](../relay-rs/README.md) | The relay: signaling, authentication, static assets, Cloudflare Worker and Docker definitions |
| [`worker/public/`](../worker/public) | Browser receiver served by the relay; no frontend bundler |
| [`app/`](../app) | Flutter app for Windows and Android: Dart UI, Windows core under `app/rust/`, Android Kotlin core under `app/android/` |
| [`fixtures/`](../fixtures) | Shared packet and feature contracts; update affected language implementations together |
| [`tools/`](../tools/README.md) | Repository checks, release packaging and dependency notices |
| [`worker/`](../worker/README.md) | Browser receiver (`worker/public/`) and its tests; the stream lab was removed at CUT-1 |
| [`branding/`](../branding) | Editable branding source |
| [`docs/`](README.md) | Current public guides, architecture and release status |

Generated reports, captures and packages belong under ignored `artifacts/`; Rust and Android build caches remain in their module build directories. Historical local troubleshooting is archived outside the public documentation.

Start with the affected module's checks. Changes to packet semantics should include the shared fixture and both sides of the exchange. Keep credentials, local deployment logs, captures and benchmark outputs outside public documentation. See [architecture](architecture/README.md) for runtime entry points and [release status](release-status.md) for checks requiring a real environment.

## Relay and release checks

The relay is in `relay-rs/`, the only relay in the repository. It serves the browser assets from `worker/public/`; Windows capture and encoding remain in the Rust host. Run its tests from `relay-rs/` as CI does (`cargo test --locked --workspace`), then follow [its setup guide](../relay-rs/README.md) for a separate development instance. Never reuse production credentials for fixtures.

Every job of the Checks and App workflows runs on a GitHub-hosted runner (`ubuntu-latest` or `windows-latest`), for pushes and for pull requests including forks: the repository is public, so no self-hosted runner may run code from a pull request. The workflows grant a read-only token (`permissions: contents: read`), use no secrets, and do not use `pull_request_target`. The `changes` job (`tools/ci-changes.mjs`) skips the jobs a change cannot affect.

The CI definition covers browser checks on Node 22/24, synthetic Windows packaging/setup checks in both PowerShell versions, the relay-rs tests, clippy, fmt and wasm32 builds and a container build, the host's and the Windows client's Rust tests, clippy and fmt on a hosted Windows runner, the Android app's Kotlin unit tests and lint on a hosted Ubuntu runner, and the Flutter app's analysis, golden tests, debug APK and Kotlin host-API tests on a hosted Ubuntu runner. Checks runs `:app:testDebugUnitTest :app:lintDebug`; the App workflow builds the debug APK (`flutter build apk --debug`) and runs `:app:testDebugUnitTest`.

The phone APK workflow (`flutter-apk.yml`) also runs on a hosted Ubuntu runner. It starts only from a manual `workflow_dispatch` or after a successful push run of Checks on `master` of `BubbleBuffer/BubblePlay`, never from a pull request, and builds the shrunk release APK for arm64 with `--target-platform android-arm64` and `--split-debug-info`. It uploads the unsigned release APK as a workflow artifact named `bubbleplay-flutter-apk-<sha>-<build number>` and its debug symbols as `bubbleplay-flutter-apk-<sha>-<build number>-symbols`. It holds no signing key and no secret. The owner publishes a build by pulling that artifact with `gh run download` on their own machine (checking repository, branch, success and commit) and handing it to the publish host, which signs it with the release key it holds; nothing in GitHub reaches the home server. The host job links against generated NVENC/NVDEC import libraries without an NVIDIA driver, so it does not establish an NVENC encode or a physical desktop-stream test: those need the Windows/NVIDIA build environment and explicit runtime evidence.

From the root, run the release tooling checks separately:

```powershell
node --test tools/tests/*.test.mjs
./tools/tests/package-release.test.ps1
./host/scripts/test-setup-credentials.ps1
```

`tools/package-release.ps1` packages only explicit public files and verifies every ZIP entry. Supply `docs/windows-quickstart.md`, `docs/THIRD-PARTY-NOTICES.md` and the root LICENSE. `-PublicRelease` requires that license; source provenance must reflect uncommitted changes. Review the exact binaries and manifest before publishing. `-AppDir` is mandatory (the package workflow builds the Flutter Windows app from `app/` and passes it): the ZIP carries the app's executable, root DLLs and `data` tree, all listed in the manifest; the workflow bundles the VC++ runtime DLLs beside the app and fails if the manifest lacks the app. The script also writes `SHA256SUMS` (`sha256sum` format, one line per release ZIP in the output folder) beside the ZIP: publish it with the ZIP, and check a download with `sha256sum -c SHA256SUMS` (Git Bash, Linux, macOS) or by comparing `(Get-FileHash BubblePlay-<version>-windows-x64.zip).Hash` with its line, in lowercase. The ZIP's `release-manifest.json` carries the hash of every file inside. Binaries are not code-signed yet, so the hashes only prove the download matches what was published; get them from the release page, not from the same place as the ZIP.

`tools/generate-notices.mjs` reads an existing locked Windows Cargo metadata snapshot and cached dependency licenses offline. It retains full license/notice texts and fails if provenance/texts are missing. The exact upstream exceptions live in `tools/third-party/notice-overrides.json`.

Windows desktop streaming uses the Rust capture/encode host, the relay and a Chromium receiver. See [relay setup](../relay-rs/README.md). The stream lab was removed at CUT-1 with the JavaScript Worker relay it drove.

## Cursor translation

The host sends semantic cursor types: arrow, text, hand, crosshair, move,
directional resize, wait, progress, forbidden, help, upward arrow and hidden.
The browser uses native CSS cursors; Android uses system mouse pointer icons.
Touch and captured-pointer modes draw the corresponding cursor glyph at the
locally predicted position. Unknown/custom cursor images fall back to an arrow.
In browser Work mode, a hidden host cursor also falls back to an arrow so the
local pointer stays usable. Game mode uses browser pointer lock to hide it.
The local tray host temporarily enables Windows Mouse Keys when a viewer is
connected and no mouse device is installed, allowing Windows to expose cursor
shapes. It preserves existing Mouse Keys preferences and restores its change
on disconnect or tray shutdown. Numeric-keypad behavior follows those
preferences while the session is active. An ownership record lets the tray
clean up after a host crash and the next host recover after an abrupt tray exit.
Temporary activation or cleanup failures get two spaced recovery attempts.

The existing 8-byte position packet (type 128) stays unchanged. Type 129 is a
2-byte reliable packet `[129, kind]`, with IDs and client mappings specified in
[`fixtures/cursor-types.json`](../fixtures/cursor-types.json). Cursor changes are
sampled independently of remote movement, replayed on sync/reconnect, and use
one latest pending type rather than an accumulating queue. The browser selects
RTC control while it is open and signaling otherwise to avoid duplicate updates
arriving out of order. Older clients ignore the new packet; older hosts keep the
client's default arrow.

The optional privileged capture backend (LocalSystem broker, transport and
Agent, privileged IPC) was removed in October 2026; the tray's admin input
agent protocol is unaffected.

## Development checks

Use Node 22 or newer and stable Rust for Windows MSVC. Install Visual Studio C++
build tools and the NVIDIA Video Codec SDK, or generate local import libraries
with `host/scripts/make-nvenc-stubs.ps1` (requires the NVIDIA driver and lib.exe).
Set `NVIDIA_VIDEO_CODEC_SDK_PATH` to a real SDK to override `host/sdk-stub`.
Keep the trailing `/` on `sdk-stub/` in `host/.cargo/config.toml`: without it rust-lld drops `/OUT` and writes `*.rcgu.o.rcgu.exe` files into `host/`.
Cargo reads `host/.cargo/config.toml` (SDK path, `+crt-static`) from the working directory, not from the manifest's, so build release binaries from `host/` (the package workflow and `update-tray.ps1 -Build` do); the package workflow fails if a packaged exe imports `VCRUNTIME140.dll` or `MSVCP140.dll`.
Run `cargo fetch --locked --manifest-path host/Cargo.toml` and install the locked
Worker dependencies with `npm --prefix worker ci` once during setup.

From the repository root:

```powershell
node tools/check.mjs          # all deterministic checks, offline Rust resolution
node tools/check.mjs client   # Node tests and all JavaScript/inline-script syntax
node tools/check.mjs host     # Rust tests and checks across all targets
node tools/check.mjs syntax   # syntax only
node tools/check.mjs lint     # lint gates: file length, suppressions, ESLint (shrink-only baselines in tools/lint/)
```

In CI the file-length and suppression gates run on every pull request and master push (the `gates` job of the Checks workflow), not only when the files of a job's area changed.

The checker uses the current Node executable directly. Missing dependencies fail the offline check rather than triggering installation.

## Relay deployment

`node tools/deploy-relay.mjs --config <wrangler.prod.toml>` builds the relay Worker bundle with the pinned
`worker-build`, stamps `relay-rs/worker/build/BUILD_INFO.json` with the commit, refuses a dirty tree or a bundle
older than HEAD, and runs a `wrangler deploy --dry-run`. `--deploy` publishes with the commit as the
`BUILD_COMMIT` var and the deployment message. `--skip-build` uses the bundle already in `relay-rs/worker/build`,
for example the `relay-worker-bundle` artifact of the CI run for the same commit (uploaded by master and manual runs, not by pull requests). `--plan` prints the steps only.
The production config is an input and stays untracked.

## Desktop tray deployment

BubblePlay is a per-user app. `bubbleplay_tray.exe` runs as the signed-in user
and always supervises `bubbleplay-host.exe --mode serve --worker <url>` as that
user (local DXGI capture + SendInput). The relay token reaches the host only as
`BUBBLEPLAY_TOKEN` environment variable.

- Install: `%ProgramFiles%\BubblePlay` (host, tray, admin agent, secure helper,
  `setup-tray.ps1`, `uninstall-tray.ps1`), HKCU Run autostart and a Start-menu
  shortcut. The one-file installer and the update check are described in
  [Installer and updates](installer-and-updates.md); the elevation step runs
  only files that were hashed before the prompt (`host/scripts/setup-stage.ps1`).
- Config: `%LOCALAPPDATA%\BubblePlay\host.json` (`worker`, `tokenDpapiHex`,
  optional `monitor`; secrets CurrentUser DPAPI) and
  `tray.json` (`startAtLogin`). The Admin-mode switch is not in it; it is the HKLM policy
  described under Admin mode below.
- Logs: JSON lines, one file per UTC day, in `%LOCALAPPDATA%\BubblePlay\logs`
  (`host-YYYY-MM-DD.jsonl`, `tray-YYYY-MM-DD.jsonl`), kept 7 days (20 MiB and
  20 files per source at most); the elevated agent logs to
  `%ProgramFiles%\BubblePlay\agent\logs\agent-YYYY-MM-DD.jsonl` and the secure
  helper to `helper-YYYY-MM-DD.jsonl` in its protected install log folder.
- Setup, from a normal PowerShell: `host/scripts/setup-tray.ps1` (use
  `-WhatIf` first). The user part needs no admin rights. Everything
  machine-wide runs in one elevated child (one UAC prompt, only when needed):
  install the admin agent and its `\BubblePlay\AdminAgent` task, remove the old
  `\BubblePlay\ElevatedHost` task and `%ProgramFiles%\BubblePlay\elevated`,
  delete the old services and QoS policies, and migrate
  `%ProgramData%\BubblePlay\transport.json` into `host.json` when no
  `host.json` exists. Old service binaries in `%ProgramFiles%\BubblePlay` are
  deleted only if they match `installed-hashes.json`; ProgramData is left as
  is. `-SkipAgent` installs no agent; `-AgentOnly` does just the agent part.
- Updates: `host/scripts/update-tray.ps1 [-Build]` runs the new release's
  `setup-tray.ps1`. All program files live in `%ProgramFiles%\BubblePlay`, so
  every update is one UAC prompt. That prompt comes first, while the old host
  still runs, so a remote user can confirm it; the tray is stopped only
  afterwards. If the prompt is declined or times out, nothing changes. The
  parent first checks the package folder (`Assert-TrustedPackageSources`: no
  UNC or non-NTFS volume, nothing writable by others in the files, their
  folders or the folders above) and copies the package into a private
  `%LOCALAPPDATA%\BubblePlay\setup-<id>` folder (only the user, SYSTEM and
  Administrators); the elevated child runs from that copy and checks the
  folder again. A flat package must carry `release-manifest.json`. The
  child stages and verifies the new files, then swaps them in one by one and writes
  `install-incomplete.json` into the install folder first. If a swap fails, the old
  files are put back; a file that cannot be put back is collected and
  reported (the restore tries every file), and the marker keeps the reason. The
  marker is removed only after every step, the agent included; until then the tray,
  the admin agent and the secure helper refuse to start
  (`host/src/install_guard.rs`), and the parent does not restart the tray. A
  failed update can therefore leave an install that does not run until setup is rerun, never
  one that runs half copied. The helper code is in `setup-package.ps1`. A legacy per-user install under
  `%LOCALAPPDATA%\Programs\BubblePlay` is migrated: setup verifies the protected
  copy, keeps config, pairing and device keys (they stay in
  `%LOCALAPPDATA%\BubblePlay`), and removes the old program folder, its Run
  entry and scheduled tasks. `setup-tray.ps1 -AgentOnly` repairs the helpers
  from the protected copy only; a missing source fails before the prompt.
- Uninstall: Settings > Apps > BubblePlay, or `uninstall-tray.ps1` in the
  install folder. It removes the agent and old elevated leftovers first (one
  UAC prompt, only if present), then the per-user install. `%LOCALAPPDATA%\BubblePlay`
  is kept unless `-RemoveData` is given.
- No automatic host rollback: the unelevated tray cannot write to Program
  Files, so it neither restores a previous host nor offers "Roll back host"
  there. To go back, run `setup-tray.ps1` from the older trusted release. The
  tray's rollback code stays for portable per-user layouts.
- Admin mode (tray menu, default off) runs the admin input agent
  (`bubbleplay_admin_agent.exe`) through the on-demand `\BubblePlay\AdminAgent`
  task. The agent is a small elevated pipe server that only calls SendInput.
  The host sends it validated input records over a local named pipe, so input
  reaches elevated windows. The secure desktop (UAC prompts, lock screen) is
  not captured without the optional secure-desktop helper. The host keeps
  the viewer session and signaling/media transports alive, suspends input,
  and probes DDA recovery every 500 ms on the previously selected monitor.
  Recovery starts a new generation with a keyframe. See
  [the secure-desktop contract](architecture/secure-desktop.md); live UAC/lock
  qualification is still pending.
- The tray owns agent startup and checks the host's current viewer demand
  independently of INFO logging and "viewer session started/ended" log edges.
  With Admin mode on and an active viewer, an agent that does not answer
  triggers an idempotent `\BubblePlay\AdminAgent` task attempt; retries are
  at least 5 s apart. A session-scoped, host-owned event publishes demand and
  survives tray reconnection without replaying log edges. Launch/probe failures
  remain visible in logs and the additive `detail` field of the `input-status` `ctl` kind (task
  query/launch codes, task result, or hello failure), and the
  host retains its protected-target reason `admin-unavailable` (an `input-status` `ctl` kind)
  until the agent answers. Trust and protocol checks still apply.
  The tray keeps a running agent for 30 s after the last session ends (a
  reconnect or page reload within that time keeps it running); this idle
  grace does not launch or retry an unavailable agent without an active
  viewer. It stops the agent when the grace expires, Admin mode is turned
  off, or the tray goes away. A host exit counts as the session ending.
  While the agent is unavailable, user-level targets still receive input;
  known protected targets remain blocked instead of falling back to local
  injection.
- Agent versioning: the pipe protocol is versioned (`host/src/admin_agent`).
  Missing installations or incompatible versions offer "Admin agent needs
  update (one admin prompt)", which reruns `setup-tray.ps1 -AgentOnly`
  elevated. Runtime launch failures do not suppress subsequent bounded
  retries while Admin mode and viewer demand remain active. A hello with no
  reply within 10 s is retried once on a new connection; if it still gets no
  reply, the tray status reads "admin agent not responding" and it keeps
  retrying instead of offering the update prompt.
- Secure desktop: `setup-tray.ps1 -IncludeAgent` / `-AgentOnly` installs the
  admin agent and SYSTEM secure helper together in the same elevated child.
  The tray starts `\BubblePlay\SecureDesktop` for every viewer session,
  independently of Admin mode. The helper supplies secure BGRA frames to the
  user host's encoder and exits on host disconnect (or after 30 seconds with
  no host). It sends no normal-desktop frames. Its separate version handshake
  drives the tray's "Secure desktop helper needs update" action.
  Admin mode off permits view plus parameterless UAC deny; on adds mouse,
  keyboard and Unicode text. Policy is the HKLM `AdminMode` registry value bound
  to the console user's SID (`tray.json` grants nothing); it is read at each
  request, fails off, and is enforced again inside the helper.
  See the architecture page and fixture for active secure states and deny
  results. Protected capture/input and task launch remain unverified live.
- Agent security: only the admin-owned copy in `%ProgramFiles%\BubblePlay\agent`
  (protected ACL, verified by setup) runs elevated; the agent refuses to run
  elevated from anywhere else. Its pipe:
  - allows only the interactive user, SYSTEM and Administrators, gives the
    user no right to create pipe instances, and carries a medium-integrity
    label;
  - rejects remote clients and clients from other sessions, and is created
    with `FILE_FLAG_FIRST_PIPE_INSTANCE`;
  - requires a versioned hello first, validates every record, rate-limits
    clients, logs each connect, and releases held keys and buttons on
    disconnect.

  The host connects only to a server whose image is the Program Files agent.
  `--dev` (tests) works only unelevated.
- Residual risk: while Admin mode is on, any process of the same user in the
  same session can connect to the agent pipe and drive elevated windows. The
  agent identifies no particular client; it checks the policy and the client's
  session. It does not only run while a viewer is connected: the user can start
  the `\BubblePlay\AdminAgent` task directly (its ACL grants the user read and
  execute). Turn Admin mode on only when you need it, and off afterwards.
- The SYSTEM helper likewise trusts processes running as the console user:
  they can connect to its pipe, view secure frames and, while Admin mode is on,
  send protected input. They cannot change the HKLM `AdminMode` policy without
  elevation. Exact image/ACL/SYSTEM checks protect
  the host from a substituted helper; they do not isolate same-user processes.
  Secure video may reveal a consent identity or lock-screen information to the
  viewer and to a WSS relay. Logs omit frame data and typed text.

## Web session UI

- A docked strip holds every session control: a 32 px row at the top on a
  desktop browser, a 48 px bar at the bottom on touch. The stream is laid out
  beside it, never under it. Fullscreen on a desktop hides the strip; resting
  the pointer on the top edge shows a handle that brings it back.
- Monitors, Shortcuts, Files, Keys, Arrows and More open small popovers that
  close on an outside click or Esc. Settings (quality, keyboard lock, scroll
  speed, pointer mode, default monitor, Switch PC, Lock, Forget this browser, diagnostics, about) is a
  slide-over saved in `localStorage` under `bubbleplay.settings`.
- Behavior and implementation: [session UI](architecture/session-ui.md).

## File transfer

- Desktop browser to PC: drop files on the stream to hand them to the Windows
  app under the pointer through native virtual-file drag and drop. Explorer
  saves them in the target folder; compatible browser drop zones receive files.
  A small marker shows the intended spot; compatible hosts show a native hover
  while dragging, then replace that preview with the real files on release.
  Files > Send files keeps saving to `%USERPROFILE%\Downloads\BubblePlay`
  with Mark-of-the-Web and PC clipboard placement. Paste uploads still paste
  into the focused app. Mobile and older hosts keep the existing save behavior.
- PC to browser: copy files in Explorer or use Send To > BubblePlay; the
  Files icon gets a dot and its popover shows "N files from PC · Download".
  Only offered files can be read.
- Bytes use a separate `/file-ws` socket, with host downloads rate-capped below video. Contract
  and behavior: [file transfer](architecture/file-transfer.md). The isolated lab checks
  (`stream-lab-file-transfer`, `stream-lab-native-file-drop`) were removed at CUT-1.

## Runtime boundaries

- `host/src/lib.rs` owns modules shared by services, probes, and the host binary.
- Binary-owned `host_*` modules separate capture/agent adapters, encoding,
  session/profile policies, and lab telemetry from the host event loop.
- The browser page keeps the early diagnostic bootstrap; `receiver.js` starts
  the session and uses the separately testable media ACK scheduler.
- The Rust relay validates signal, file and media packets at its message boundaries (`relay-rs/core/src/protocol.rs`).
- The lab lifecycle module owns lease renewal, checkpoints, and termination;
  the measurement module owns alignment, cohort readiness, and ranking policy.
  The live runner retains browser/process orchestration and measurement I/O.

`fixtures/wss-contract.json` is checked by both Rust and JavaScript. Existing
source-contract tests remain transitional; new lifecycle tests should import
the real controller rather than extract function text.

Candidate receiver overrides serve the local JavaScript set together. This keeps
new modules from falling through to an older deployed receiver during lab runs.
Preflight rejects a missing or unqueryable helper: live startup requires its
lease, and cleanup requires SCM access to verify shutdown, even without a
transient display.

## Stabilization acceptance

Deterministic checks do not prove Windows display/service or live decoder health.
Before further optimization, build an isolated candidate and compare it with a
same-machine baseline. Cover: WSS, WebRTC Gaming, H264 fallback,
relay/child recovery, ten-minute soak, then helper/display/QoS/browser cleanup
and idle recovery. Keep production deployment separate from candidate validation.

## Live acceptance lab (file transfer)

`tools/lab/live-acceptance.sh` runs the file-transfer v3 matrix against real
components: the CI package (`package.yml`, manual dispatch, uploads the zip and
`SHA256SUMS`) on a throwaway Windows VM, `relay-rs` in a container on the Docker
host, and a headless Chrome viewer driven by Playwright with a pre-paired device
key. Site-specific names come from `BP_LAB_*` environment variables; nothing
about the lab is committed.

Setup in short: snapshot the VM, unpack the package to `C:\bp-lab\pkg` (a host that
exits with -1073741515 is missing a DLL: check the imports of the exes), copy
`tools/lab/live/vm/*.ps1` to `C:\bp-lab`, create a viewer and a host identity with
`tools/lab/live/identities.mjs`, put the viewer in the host's trusted list with
`prepare-host.ps1`, and start the relay and the approve stub (`relay-up`). The relay
config raises `ntfy_prefix_limit` and `ntfy_publish_limit` (every lab browser shares one
address and the default allows two approvals per address and window). The host runs in
the VM's interactive session with `--encoder mf-sw`. A relay on plain `http://127.0.0.1`
is enough for the site gate: Chrome keeps the `__Host-` cookies on loopback. The gate drops
a navigation that arrives within 15 s of the previous decision for the same address, so
`matrix.mjs` retries the first navigation of each browser across that cooldown.
`matrix.mjs` tests: `upload`, `download`, `large`, `cancel`, `negative`, `ui`, `keys`,
`gate`. The drop cases open an Explorer window on `C:\bp-lab\dropdest` in the desktop
session (`drop-target.ps1`) so the native drop has a real target, and compare the dropped
files by hash. `gate` runs the stub in manual mode (`/ctl/mode?manual=1`, see
`ntfy-approve-stub.mjs`) to check that an approval admits only the browser that holds the
wait cookie; it needs `BP_LAB_DOCKER_SSH`. Revert the snapshot afterwards.

## Live test of the Flutter app (test kit)

The workflow `live-test-kit.yml` (manual dispatch on a branch) builds an operable kit: the
Flutter app with the `soft-decode` feature, a profile build that starts `bb_agent` (the agent
bridge; `main.dart` starts it only when `!kReleaseMode`), and the ids the tests click (`ValueKey`
on the main controls). The package workflow fails if the soft-decode marker is in the release
binary, so the kit never ships.

Test VMs have no GPU decoder, so the kit's app starts with `BUBBLEPLAY_SOFT_DECODE=1` (software
H.264 through Media Foundation, `client-win/src/media/soft.rs`). `BUBBLEPLAY_SOFT_DAMAGE=N` makes
the soft decoder refuse every Nth access unit, to force decoder recoveries. Without the switch the
app on such a VM says "No hardware decoder for H.264" and logs the failed check, the codec and the
adapter. Run the client and the host on test VMs against a test relay with test-only keys, never the
live relay; keep the key files out of the repository.

What a session on the kit exercises, and what to know when reading the results:

- Input goes through the native capture (`client-win/src/input/`), not Flutter: Flutter sees no
  mouse button. A zoomed view follows the PC cursor (`video_zoom.dart`), so the cursor feed holds
  its wakes while a button is down (`CursorFeed::hold`), and a click ends where it began.
- A mode change builds a new input per mode: `session-end`, then `new-epoch` on the host is by
  design, with no reconnect.
- A foreground window that needs Admin mode shows the card "This window needs Admin mode" and
  holds input until the window closes.
- Ctrl+V with files or an image on the viewer's clipboard sends them to the PC; the PC saves them
  and pastes, so the PC sees its own paste key (no scan code) and not the viewer's V.
- The host keeps one `host.lock` in its data folder while it serves. A second `--mode serve`
  waits up to 10 s for a release, then exits with code 75 (the tray's restart backoff handles it).
