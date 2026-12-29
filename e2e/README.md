# End-to-end tests

Real BubblePlay on one Windows machine: our own relay on 127.0.0.1 (generated test token), the real host (own config and key folder), and the real Flutter app (a profile build with `bb_agent`). The UI is driven the way a user does it: bb-ui journeys for screens, real `SendInput` for keys, clicks and the wheel.

Why: unit tests and mocks were green while the first live session showed clicks going to the remote PC, lost key presses and a dead wheel. These tests exercise the whole path.

## Run it

CI: the `E2E` workflow runs on pull requests that touch `app/`, `client-win/`, `host/`, `relay-rs/`, `crates/` or `e2e/`, and on master. It builds the relay, host and app, then runs one `windows-latest` job per suite. The check to require is the final job `E2E result`: it runs on every pull request, is green when both suites passed or the change needs none (the `changes` job, `tools/ci-changes.mjs`), and red on a failure, a cancellation or an unexpected skip; the two suite names alone report nothing when the suites are skipped. Logs and screenshots are uploaded as `e2e-out-<suite>` (7 days), after `e2e/lib/redact.ps1` removed the generated tokens and keys.

A test machine (the Windows test VMs): put `e2e-relay`, `e2e-host` and `e2e-app` build folders in one kit folder (the workflow's artifacts have this shape), then

```powershell
$env:E2E_TEST_MACHINE = '1'
./e2e/run.ps1 -Kit <kit folder> [-Suite pairing|session|all] [-Out <folder>]
```

It never runs on a developer PC: it refuses to start when BubblePlay is installed or running, unless the machine is a GitHub runner or `E2E_TEST_MACHINE=1`. It waits by checking state (never by sleeping), starts only its own processes, stops only those, and keeps all data in a temporary folder.

Build flags: host `--features test-hooks,test-input-sink`, app cargokit `--features test-hooks,soft-decode`, run with `BUBBLEPLAY_SOFT_DECODE=1`. None of these exist in a release build; `package.yml` scans the release binaries for their marker names and fails if one is found.

## What the suites prove

| Suite | Test | Proves |
| --- | --- | --- |
| pairing | first run, pair by link or typed code, Deny, wrong or expired code, unreachable relay, restart, Revoke, Forget, Rename, Online and gone again, ask-first access, Escape, reopen | the main screen and pairing work against a real host and relay; reopening the app finds the running host again |
| session | connect | a picture arrives and the session says Connected |
| session | keys | 30 real key presses arrive on the host once each and in order |
| session | click and wheel | the desktop is set to 1920x1080 after the host started (the host must follow a size change); a click lands at the same relative place on the PC; the wheel arrives |
| session | clicks while zoomed | the PC shows a coded pattern (`tools/pattern-window.ps1`); with Ctrl and the wheel the picture zooms to 2x and 4x and the host sends a crop; at the centre, near two opposite corners and right after a pan the click's point on the PC is compared with the place the viewer's own pixels showed under the pointer (`lib/picture.ps1`); a click at 1x after zooming out too. The picture is read until two readings agree before the click, and a window that is mostly black fails as "black", apart from a click that lands in the wrong place. The case ends as skipped, never as passed, when no crop is shown (see the night run below); the night run on a PC with a GPU passed it on 2026-12-16 (46 of 46 clicks) |
| session | Settings | Settings, its dropdown, close and Escape react locally; nothing reaches the PC |
| session | Leave | back to the main screen, the PC is remembered |
| session | recovery | keys still arrive once and in order while the decoder fails every 40th access unit |
| e2ee | sealed media and files | a recording tap between the host, the viewer and the relay (`tools/tap.mjs`, checked by `tools/check-recording.mjs`) shows that with sealing on the relay carries only sealed records: the open record, then video and audio records with rising counters, constant-size audio, no cleartext header. The tap then changes the traffic toward the viewer (one byte, a replayed record, two swapped, an unsealed message, records of an earlier session, a reused open record) and the app must name the failed check, close the socket, recover, and end the session at the third refusal. Files each way arrive intact; the relay sees no content run, name or size and every DONE is 32 zero bytes; a changed chunk or a cut-off transfer stops with nothing kept |
| compat-oldhost, compat-oldapp | the alpha.4 build against this one | this app against the alpha.4 host, and the alpha.4 app against this host: picture, sound (a host test tone, `BUBBLEPLAY_TEST_AUDIO_TONE`, because the runner has no sound device) and a file each way work, and the relay carries everything unsealed. The old builds are made from the alpha.4 source in the workflow |
| latency | delay, sealed and not sealed | how long a colour change on the PC takes to show in the viewer window's pixels (`tools/flash-window.ps1`), with the media sealed and not (a host built from the same source without the announcement); p50, p95 and the count are in `delay.txt` |
| web-sealed, web-oldhost, web-oldviewer | the web viewer in Chrome | headless Chrome over DevTools (`lib/web.ps1`, `tools/web-driver.mjs`) with a device key made in the job and paired through the host's Devices pipe: picture, sound (the browser's audio counters) and a file each way (`sealed` also 130 files at once each way; `oldhost` also the refusal of more than 64), the browser's Encryption row (diagnostics report) and what the relay could read (recording check). `sealed`: this viewer and host, also over WebRTC; `oldhost`: this viewer, the alpha.4 host; `oldviewer`: the alpha.4 viewer (no Encryption row), this host |

### Host and viewer on one desktop

The host's own `SendInput` would feed the viewer's capture. With the host feature `test-input-sink` and `BUBBLEPLAY_TEST_INPUT_FILE` set, the host appends every key and mouse record as a JSON line to that file and reports it delivered instead of calling `SendInput`. The suite checks that file. Two app instances run: `host-ui` (sees the host) and `viewer` (`-NoHost`, its own data folder and pipe suffix).

### Beside an installed BubblePlay

The host built with `test-input-sink` can run on a PC where a normal BubblePlay is installed and in use (the e2e runner itself still refuses to start there; this is about the host build). While `BUBBLEPLAY_TEST_INPUT_FILE` is set it:

- never reads or writes the real clipboard, never moves the cursor (a move is recorded as `{"kind":"cursor"}` in the same file), starts no native file drop, focuses no other window, changes no MouseKeys or other accessibility setting, and does not use the admin agent;
- adds `-<BUBBLEPLAY_TEST_PIPE_SUFFIX>` to its Devices pipe name and to its admin-demand event (`-test` when the variable is unset); the app in the test sets the same variable (it reads it in a test-hooks build) to find that pipe, and the observer in `e2e/lib/pipe.ps1` uses the same name;
- keeps its data in the folders the harness gives it: `LOCALAPPDATA`, `PROGRAMDATA`, `BUBBLEPLAY_DOWNLOADS_DIR` and `BUBBLEPLAY_SENDTO_DIR` (set in `e2e/lib/host.ps1`).

`host/tests/test_isolation.rs` holds one test per guarantee (clipboard untouched, cursor not moved, two hosts with separate pipe names); the Checks workflow runs it with `--features test-input-sink`. Not covered by the switch: the owner's pairing popup windows, which the host still shows on that desktop.

### The night run (a real PC with a GPU)

The runners have no GPU, so the host cannot crop there and the zoom case ends as skipped. `e2e/night/start.ps1` runs the session cases on a real PC next to an installed, running BubblePlay, from the builds of a green master E2E run (nothing is built there; `e2e/night/get-kit.ps1` downloads them with `gh`):

    git pull; pwsh -NoProfile -File e2e/night/start.ps1            # downloads the kit of the latest green master run, runs, cleans up
    pwsh -NoProfile -File e2e/night/start.ps1 -Kit <dir> -Out <dir> -Passes 5 -IdleMinutes 10 -LimitMinutes 15

What it guarantees (`lib/guard.ps1`, `night/start.ps1`; `night/prove.ps1` proves each on a runner, started by a manual E2E run with `night` set):

- It starts only when no keyboard or mouse input happened for `-IdleMinutes` (GetLastInputInfo) and no viewer is connected to the installed host (the event the host holds for its tray while a viewer is attached).
- Before every step that takes focus or moves the pointer, and every 250 ms while it waits, it checks that nobody but itself used the keyboard or the mouse (the tick of its own last input, and the pointer where it left it) and that no remote session began. It stops at once, and the launcher ends everything.
- Real clicks and keys go only to the test app: the window under the point, and the foreground window, must belong to its process. The host side goes to the sink file.
- It changes no display, monitor, power, audio or firewall setting (`-RealPc` skips the resize; the pattern window covers the whole virtual desktop, so a screenshot of the app shows only the pattern). Screenshots are of the app's window only, in the out folder; nothing is uploaded.
- The isolation settings of "Beside an installed BubblePlay" are set by the script and checked before the host starts and before any app connects; a missing one stops the run.
- Hard limit `-LimitMinutes`. Whatever ends the run, the launcher stops every process it started (by id and start time), puts the mouse and the foreground window back (not when a person is using the PC), deletes the working folder with the host key and the tokens, and writes `result.json` and `summary.txt`. Exit codes: 0 passed, 1 failed, 2 refused to start, 3 aborted, 4 time limit, 5 ran, but a case could not show what it checks (no crop: not a pass).
- Cases: connect, keys and clicks at 1x with real focus, and the zoom click case `-Passes` times (2x and 4x at the centre and two corners, one click right after a pan, one at 1x), each click compared with the place the picture shows.

### What it cannot cover

- The host's real `SendInput` call (the sink replaces it) and the secure-desktop (UAC) input path.
- Hardware decoding and encoding: the runner has no GPU, so the app decodes in software and the host encodes with `mf-sw`.
- Audio: the runner has no audio device and the host runs with `--no-audio`.
- Real network delay and loss: everything runs over loopback.

## Add a journey or a test

- A screen sequence is a bb-ui journey in `e2e/journeys/<name>.yaml` (`tap`, `type`, `expect` with `find: {text|id}`); run it from a suite with `Run-J '<name>'`. Use ids (`#session-settings`) where the control has one; kit text fields publish none, so find them by label.
- A test is `Invoke-Test '<behaviour>' { ... }` in `e2e/suites/<suite>.ps1`. Use `Wait-BbId`/`Wait-BbContains` and the pipe observer instead of sleeping, `Send-Click`, `Send-Keys`, `Send-Wheel` (`lib/input.ps1`) for real input, and `Get-HostInput` (session suite) for what the host received. Tests are independent: a failure uploads the UI tree and a screenshot, then the next test runs.
- Keep the set small. Add a test only when it fails if the behaviour breaks; check that on a throwaway branch.
- Tokens and keys are generated per run; call `Add-Secret` for any new one so it is redacted.
