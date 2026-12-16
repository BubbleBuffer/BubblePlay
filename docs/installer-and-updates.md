# Installer and updates

BubblePlay for Windows installs from one file, `BubblePlay-Setup-<version>.exe`, and updates itself from GitHub Releases after a click. Neither is a public release yet: the first release needs the owner's signing key (see [Releasing](#releasing)).

## Installing

Run the installer. By default it installs for the current user and never asks for administrator rights: install, update, uninstall and sign-in start all run as the normal user, and the program files go to `%LocalAppData%\Programs\BubblePlay`. It needs no PowerShell.

- **Admin mode** is the one choice in setup (a checkbox, off by default; `/ADMINMODE` silently). On, setup is the protected install described below: program files in `%ProgramFiles%\BubblePlay`, the admin helper and its tasks, one administrator prompt, and Admin mode switched on. It is what lets a remote user work with administrator windows and prompts on the PC. Without it, a remote user who reaches such a window sees "This window needs Admin mode - turn it on at the PC" and the input is not sent.
- **Switching later:** one switch, "Admin mode", in the app's Settings on the PC (and the tray menu entry), or the installer run again with `/ADMINMODE` or `/NOADMINMODE`. On from a per-user install is one prompt and a move to Program Files; off is one prompt that removes the protected part and moves back. Pairings, keys, settings and autostart stay either way. A declined prompt leaves everything as it was and running. There are never two installs side by side: one autostart entry, one host, one entry in Apps & Features.
- **Changed default:** until now every install was the protected one. A silent install without a switch is now per-user; add `/ADMINMODE` for the old behaviour. An existing Program Files install, including one made with the scripts, keeps its mode on update; `/NOADMINMODE` moves it to the user folder.
- **Scripts:** `setup-tray.ps1` takes `-PerUser` and `-AdminMode`. Without either an existing install keeps its mode and a first script install is protected, as before; the installer always passes one.

- **First install:** asks for the relay address and the registration token. The address may be typed as `relay.example`, `https://relay.example` or `wss://relay.example/host-ws`; the token is typed into a masked field. Tick "viewer only" to skip both and only view other PCs. The token travels to setup in the installer's own environment and is never on a command line, in a log, a receipt or a temporary file.
- **Upgrade:** asks nothing and keeps the configuration, device key and pairings, including from an install made with the older scripts.
- **A failed or cancelled install** leaves the previous version working: files are replaced as a unit and rolled back.
- **Silent install:** `BubblePlay-Setup-<version>.exe /VERYSILENT /RELAY=<address>` with the token in the environment variable `BUBBLEPLAY_SETUP_TOKEN`; without `/RELAY` it installs viewer only. `/NOLAUNCH` does not start the tray afterwards.
- **Windows may warn** (SmartScreen) because the installer is not signed with a code-signing certificate. BubblePlay does not work around it. Compare the file's SHA-256 with `SHA256SUMS` on the release page. `tools/build-installer.ps1` runs the command in `BUBBLEPLAY_AUTHENTICODE_COMMAND` on the installer when it is set, so a certificate can be added without changing the build.

The installer is a thin wrapper: it unpacks the release package and runs the same `setup-tray.ps1` as before, so all ACL, task and verification checks apply unchanged. It carries the SHA-256 of the package's `release-manifest.json`, and setup refuses a package that differs. Program files live in `%LocalAppData%\Programs\BubblePlay` (per-user) or `%ProgramFiles%\BubblePlay` (Admin mode); the installer's own uninstaller sits in `%LocalAppData%\Programs\BubblePlay Setup`.
The package is unpacked into a fresh folder under the user's own BubblePlay data folder, created with access for only the user, SYSTEM and Administrators and with inheritance off, and removed when the installer ends (success, failure or cancel). It is not unpacked under `%TEMP%`, because a temp folder can grant another account the right to change files in it, and when the installer runs without administrator rights the unpacked files inherit that entry, which setup's package-folder check (unchanged) refuses. CI checks that no unpacked file carries an entry for any account besides the user, SYSTEM and Administrators.

### The per-user layout

`setup-peruser.ps1` is the per-user half of setup. The package goes through the same checks as the protected install: files are checked and hashed while they are copied into a private staging folder, compared with the release inventory and the installer's manifest hash, and hashed again right before the staged folder is renamed into place. The admin agent and the secure helper are not installed. Nothing in this layout is ever started elevated, and the admin agent, the secure helper and the tasks refuse any image outside Program Files, so a program in the user's own folder cannot gain administrator rights through them.

Switching from Admin mode to per-user stages the new folder first, then asks for the one prompt that runs the protected uninstall script, then swaps the folder in; a declined prompt changes nothing (Admin mode is off by then, the protected install stays). Switching to Admin mode from a per-user install does not trust anything in the user folder: the tray downloads the signed release (same signature, hash, size and GitHub-only address checks as an update; the running version is accepted, an older one is not) and starts its installer with `/ADMINMODE`.

Without the protected part there is no secure-desktop capture, no elevated agent and no automatic Admin mode; the tray reports Admin mode as off. The host opens one UDP socket on an ephemeral port (`0.0.0.0:0`) and no listener. **Not verified:** whether Windows shows its own first-start firewall prompt for a program in the user folder (allowing it needs administrator rights, so a per-user install cannot promise a prompt-free first start), and whether the direct connection works when it is declined or never answered. The host also sends first to the peer, which normally lets the replies of that flow through a stateful firewall; the viewer falls back to the relay after a few seconds when no direct path forms. The live check on the test VMs decides.

**Switching from Settings needs a release to download.** The Settings switch (per-user to Admin mode) downloads the signed release, so it does nothing in a trial package that has no published release, or offline: the switch stays where it is, Settings says "Admin mode was not switched: no release could be downloaded", and the running install is untouched. Running the same setup file again with the Admin mode checkbox changed (or `/ADMINMODE`, `/NOADMINMODE`) switches the mode without any download. The signature, hash and version checks are never loosened for this.

## Uninstalling

Apps & Features (or the Start menu entry) removes the program, tasks and shortcuts. It asks whether to keep the configuration and keys; keeping them is the default (silent uninstall keeps them, `/REMOVEDATA` deletes them). When data is kept, the uninstaller records whether autostart was on, and the next install restores exactly that and clears the record. If all data was removed, the next install is a fresh install.

Admin mode (the protected setting under `HKLM\SOFTWARE\BubblePlay`) is removed by the uninstaller and comes back off after a reinstall; it is never restored from user-writable data. The sign-in task and the helper tasks are recreated by every install.

## Updates

The tray checks about 90 seconds after it starts and then about every 24 hours (retry after an hour on failure). It reads `update-manifest.json` from the repository's release downloads over HTTPS, not the rate-limited API, and sends nothing about the user or the PC. When a newer release exists it downloads the installer in the background, verifies it, and offers "Update to <version>" in the tray menu (the app shows the same state). One click starts the installer, which asks for the normal Windows prompt and restarts BubblePlay.

- An update never starts during a session, as host or as viewer, and never without the click. Setup asks again after the administrator prompt, right before it stops any process: a session that began in between stops the update without a change, and the offer stays.
- Switching Admin mode off asks again too. The prompt of the removal can stay open for minutes, so the protected uninstaller (`-RefuseIfSessionActive`, passed only by this switch; a plain uninstall during a session still works) checks for a session once elevated, before it removes any task, policy or file. An older protected uninstaller that lacks the switch is covered by a check in setup right before the prompt. The result in both cases: the install is unchanged and Admin mode is off. The per-user files are only swapped in after a last check, unless the protected part is already gone (then setup finishes). Switching Admin mode on from Settings checks right before the installer starts; if a session began meanwhile, nothing starts and Settings says so.
- **Switch it off:** tray menu, More, "Check for updates automatically", or the same switch in the app's Settings. "Check for updates now" runs a check on demand.
- Updates are not routed through the elevated agent or a scheduled task: the installer asks for permission itself.
- **Who may ask the tray:** the tray menu click, or the app's "Update ready" button and Settings switch over a named pipe that only the current user can open. Before it reads a byte, the tray checks that the process on the other end is the installed `bubbleplay_app.exe` beside it, in the protected Program Files folder or in the user's own install folder. In the user's folder a program of the same user could pass that check, so what it can ask for there is limited to verified updates and the Admin mode switch, and nothing from that folder ever runs elevated. No file in the user's folders starts or changes an install.
- A downloaded installer that does not match the signed manifest (size or hash) is deleted together with its manifest, and is never offered.

Files, in `%LocalAppData%\BubblePlay\update`: `config.json` (the switch, written by the tray), `state.json` (what the app shows), `manifest.json` and the downloaded installer.

### What is trusted

1. The manifest is a small JSON envelope signed with ed25519 (`verify_strict`) over a fixed prefix plus the payload. The build holds up to two public keys (current and next, for rotation); an unknown key id, a bad signature, an oversized or malformed envelope, or no compiled-in key at all refuses the update.
2. The signed payload names the version, the file (`BubblePlay-Setup-<version>.exe`), its size and its SHA-256. Versions must be strict release versions, strictly newer than the running one: downgrades, equal versions and malformed versions are refused.
3. Every address, redirects included, must be HTTPS on a GitHub host (`github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com`, `github-releases.githubusercontent.com`), with no credentials or port. Each redirect is checked before it is followed.
4. The installer file is checked for size and hash after the download, when the tray starts, and again at apply time on a file handle that is held open (read sharing only) while the installer starts, so the verified bytes are the executed bytes.
5. **After that, what runs with administrator rights is bound to hashes fixed before the prompt.** The installer (and a script install or update) starts setup unelevated, which copies the package into a folder of the user and writes a manifest of the SHA-256 of every file. The administrator prompt runs a small bootstrap that is part of its own command line, together with the hash of that manifest. Elevated, the bootstrap resets `PSModulePath` and `PATH`, copies the files into a new folder below Program Files (writable by administrators and SYSTEM only), checks every file there against the manifest, refuses junctions and other reparse points, and runs setup only from that folder. Nothing in the user's folders runs elevated before that check. The package's own `release-manifest.json` is checked against what was copied, and for the installer against the hash built into it.

Not covered: the Authenticode signature (there is no code-signing certificate; see above), manifest expiry (a signed manifest does not run out) and protection rules for version tags. They are known limits.

The rules live in `crates/bp-update` (no I/O, table-driven tests in `tests/refusals.rs`); the tray side is `host/src/tray/self_update.rs`, `update_fetch.rs` and `update_menu.rs`. The viewer-session guard is a named mutex the app holds while it views a PC (`app/rust/src/session_guard.rs`).

### Tested end to end

`package.yml` runs a whole update on a disposable runner (`tools/installer/test-update-ci.ps1`): it installs version A, lets the installed tray find version B on a loopback server, download and verify it, takes the click, runs the installer and checks that B runs afterwards. It also checks that a manifest signed by an unknown key, or with a wrong signature, is refused with nothing downloaded and nothing started by a click; that a setup that fails after the click (an active host session) leaves A working and the click works again; that further clicks while the installer runs start nothing; and, after the update, that the configuration, device key and pairings are as they were, autostart is as before, Apps & Features shows B and `state.json` shows no leftover update.

How it differs from a release build, and why that is safe:

- The runner builds the tray with the cargo feature `update-test` (`host/src/tray/update_test.rs`). That build also trusts one test key and fetches from one `http://127.0.0.1:<port>` address, both named in `test-source.json` in the update folder; it takes the installed version from `release-manifest.json` (the test packages share binaries, so the baked-in version cannot tell them apart); it accepts commands on the update pipe from any process of the same user instead of only the installed app; and it starts the installer with `/SUPPRESSMSGBOXES`. The test key is made in the job and is never the release key; the release key is never used or touched by a test.
- The click goes through the update pipe, the same pipe the app uses. The check that the client is the installed app is the only part replaced (it has its own unit test).
- A release build holds none of it. `tools/check-release-binaries.ps1` looks for the build's marker string in the programs of a package. `package.yml` runs it on the release ZIP (must find nothing) and on the test packages (must find it, so the check is known to work); `release.yml` runs it on the release ZIP again before anything is signed and refuses the release on a hit. The release installer carries exactly the files of that ZIP: its payload is bound to the ZIP's `release-manifest.json`.
- `release.yml`'s sign and verify steps are one script, `tools/sign-update-manifest.ps1`, which `package.yml` runs with the test key, so that part of the release path is tested without a tag.
- **Per-user and switching:** `tools/installer/test-peruser-ci.ps1` creates a standard local user, which cannot be elevated, and installs, updates and uninstalls as that user; the setup log must hold no administrator request. Control: the same run with a CI-only copy of the per-user script that asks for administrator rights must fail on exactly that request (it counts only when the real run passed in the same harness). Setup of Admin mode run as a user other than the desktop's is refused and changes nothing. A swapped script or program in the staged package is refused in the per-user mode, then, as the runner account, a per-user install is switched to Admin mode and back with pairings kept, and an Admin mode install updates in place. The older scenarios pass `/ADMINMODE` and are unchanged otherwise.
- **Test hooks:** the shipped scripts have none: whether setup runs elevated comes from the process token alone. The CI packages for the scenarios get their hooks inserted at build time by `tools/ci-script-variant.ps1` (added lines only, the difference is printed in the log, the build fails if an insertion point is missing), and `tools/check-release-binaries.ps1` refuses the hook names and the control variant in the release ZIP. The CI copy also holds a hook that starts a session while the removal prompt is open (scenario M5). `tools/installer/test-elevation-env.ps1` checks that an elevated start of the plain scripts behaves the same with the CI variables set.
- **Not covered by CI:** the UAC prompt. The runner account is already an administrator, so the elevated phase starts without a prompt. On a real PC the prompt must appear and, when declined, leave the old version as it was (`held` is released and the offer stays). That is the owner's check on the first release.

## Releasing

The version lives in one place, the `VERSION` file at the repository root; the package, the host, the app and the installer all read it. Releases are never flagged as pre-releases, so `releases/latest` always points at the newest build, alphas included, and alphas update each other.

1. Change `VERSION`, merge to `master`.
2. Push the tag `v<VERSION>` for that commit. `release.yml` refuses a tag that differs from `v` plus `VERSION` or is not on `master`, builds the package and the installer through `package.yml` (including the install, upgrade and uninstall scenarios on a disposable runner), signs `update-manifest.json`, writes `SHA256SUMS`, and creates a **draft** release.
3. Review the draft, then publish it. Nothing is public before that.

### Signing key

The release key exists (approved by the owner on 2026-12-15). Its private half lives only in the GitHub environment `release` (secret `BP_UPDATE_SIGNING_KEY`; variables `BP_UPDATE_KEY_ID` = `release-2026-12` and `BP_UPDATE_PUBLIC_KEY`). The environment needs the owner's approval for every run and accepts only `v*` tags. The public half and the id are compiled into the host in `host/src/tray/update_keys.rs`.

- **No backup exists.** The private key was never written to disk. If the secret is lost or the environment is deleted, nothing can sign for the compiled-in key any more: installed builds then refuse every update, and each PC needs one manual install of a build that carries a new public key.
- `release.yml` checks, before signing, that the environment's key id and public key appear in `update_keys.rs`, so a release cannot be signed with a key the installed builds do not trust. It also fails closed when the secret or a variable is missing.
- Signing is its own job (`sign` in `release.yml`, environment `release`, no write access to the repository). The signing tool is built from the committed `crates/bp-update/Cargo.lock` with `--locked` in a step without the secret; the secret reaches only the step that runs the finished `bp-update-tool sign`. The draft release is created by a separate job that has `contents: write` and no access to the key.
- The Inno Setup compiler and the Flutter download are pinned by version and SHA-256 in `package.yml`.

### Rotating the key

Rotate with a spare slot, so no PC is left behind:

1. Create the next key with `tools/new-update-key.ps1 -KeyFile <path outside the repository>` and add it as a second entry in `update_keys.rs` (at most two). Ship a release signed with the current key.
2. When that release is widely installed, change the environment: secret to the next private key, `BP_UPDATE_KEY_ID` and `BP_UPDATE_PUBLIC_KEY` to the next key's id and public key. Release signed with the next key.
3. Later, remove the old entry from `update_keys.rs`.

Machines that never installed the release from step 1 need a manual install of a newer build.
