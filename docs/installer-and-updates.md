# Installer and updates

BubblePlay for Windows installs from one file, `BubblePlay-Setup-<version>.exe`, and updates itself from GitHub Releases after a click. Neither is a public release yet: the first release needs the owner's signing key (see [Releasing](#releasing)).

## Installing

Run the installer. It asks for one administrator confirmation (the normal Windows prompt) and needs no PowerShell.

- **First install:** asks for the relay address and the registration token. The address may be typed as `relay.example`, `https://relay.example` or `wss://relay.example/host-ws`; the token is typed into a masked field. Tick "viewer only" to skip both and only view other PCs. The token travels to setup in the installer's own environment and is never on a command line, in a log, a receipt or a temporary file.
- **Upgrade:** asks nothing and keeps the configuration, device key and pairings, including from an install made with the older scripts.
- **A failed or cancelled install** leaves the previous version working: files are replaced as a unit and rolled back.
- **Silent install:** `BubblePlay-Setup-<version>.exe /VERYSILENT /RELAY=<address>` with the token in the environment variable `BUBBLEPLAY_SETUP_TOKEN`; without `/RELAY` it installs viewer only. `/NOLAUNCH` does not start the tray afterwards.
- **Windows may warn** (SmartScreen) because the installer is not signed with a code-signing certificate. BubblePlay does not work around it. Compare the file's SHA-256 with `SHA256SUMS` on the release page. `tools/build-installer.ps1` runs the command in `BUBBLEPLAY_AUTHENTICODE_COMMAND` on the installer when it is set, so a certificate can be added without changing the build.

The installer is a thin wrapper: it unpacks the release package and runs the same `setup-tray.ps1` as before, so all ACL, task and verification checks apply unchanged. Program files live in `%ProgramFiles%\BubblePlay`; the installer's own uninstaller sits in `%LocalAppData%\Programs\BubblePlay Setup`.

## Uninstalling

Apps & Features (or the Start menu entry) removes the program, tasks and shortcuts. It asks whether to keep the configuration and keys; keeping them is the default (silent uninstall keeps them, `/REMOVEDATA` deletes them). When data is kept, the uninstaller records whether autostart was on, and the next install restores exactly that and clears the record. If all data was removed, the next install is a fresh install.

Admin mode (the protected setting under `HKLM\SOFTWARE\BubblePlay`) is removed by the uninstaller and comes back off after a reinstall; it is never restored from user-writable data. The sign-in task and the helper tasks are recreated by every install.

## Updates

The tray checks about 90 seconds after it starts and then about every 24 hours (retry after an hour on failure). It reads `update-manifest.json` from the repository's release downloads over HTTPS, not the rate-limited API, and sends nothing about the user or the PC. When a newer release exists it downloads the installer in the background, verifies it, and offers "Update to <version>" in the tray menu (the app shows the same state). One click starts the installer, which asks for the normal Windows prompt and restarts BubblePlay.

- An update never starts during a session, as host or as viewer, and never without the click.
- **Switch it off:** tray menu, More, "Check for updates automatically", or the same switch in the app's Settings. "Check for updates now" runs a check on demand.
- Updates are not routed through the elevated agent or a scheduled task: the installer asks for permission itself.

Files, in `%LocalAppData%\BubblePlay\update`: `config.json` (the switch), `state.json` (what the app shows), `request.json` (the app asks for "apply" or "check"), `manifest.json` and the downloaded installer.

### What is trusted

1. The manifest is a small JSON envelope signed with ed25519 (`verify_strict`) over a fixed prefix plus the payload. The build holds up to two public keys (current and next, for rotation); an unknown key id, a bad signature, an oversized or malformed envelope, or no compiled-in key at all refuses the update.
2. The signed payload names the version, the file (`BubblePlay-Setup-<version>.exe`), its size and its SHA-256. Versions must be strict release versions, strictly newer than the running one: downgrades, equal versions and malformed versions are refused.
3. Every address, redirects included, must be HTTPS on a GitHub host (`github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com`, `github-releases.githubusercontent.com`), with no credentials or port. Each redirect is checked before it is followed.
4. The installer file is checked for size and hash after the download and again at apply time on the file handle that is held open while the installer starts, so the verified bytes are the executed bytes.

The rules live in `crates/bp-update` (no I/O, table-driven tests in `tests/refusals.rs`); the tray side is `host/src/tray/self_update.rs`, `update_fetch.rs` and `update_menu.rs`. The viewer-session guard is a named mutex the app holds while it views a PC (`app/rust/src/session_guard.rs`).

## Releasing

The version lives in one place, the `VERSION` file at the repository root; the package, the host, the app and the installer all read it. Releases are never flagged as pre-releases, so `releases/latest` always points at the newest build, alphas included, and alphas update each other.

1. Change `VERSION`, merge to `master`.
2. Push the tag `v<VERSION>` for that commit. `release.yml` refuses a tag that differs from `v` plus `VERSION` or is not on `master`, builds the package and the installer through `package.yml` (including the install, upgrade and uninstall scenarios on a disposable runner), signs `update-manifest.json`, writes `SHA256SUMS`, and creates a **draft** release.
3. Review the draft, then publish it. Nothing is public before that.

### Signing key

Create the key on your own PC with `tools/new-update-key.ps1 -KeyFile <path outside the repository>`; it prints the public key. Then:

- Store the private key (the file's content) as the secret `BP_UPDATE_SIGNING_KEY` of the GitHub environment `release`, and put the public key and a key id into that environment's variables `BP_UPDATE_PUBLIC_KEY` and `BP_UPDATE_KEY_ID`. The workflow fails before creating anything when one is missing.
- Put the public key and the same id into `TRUSTED_KEYS` in `host/src/tray/self_update.rs`. Until then no update verifies and the updater stays off.
- Keep a backup of the private key somewhere private; the file is the only copy. To rotate: ship the next public key in a release signed with the current key, switch the secret to the next key one release later, and drop the old key from `TRUSTED_KEYS` after that.
