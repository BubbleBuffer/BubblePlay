# Device access: unattended or ask first

Each paired device has an access setting, chosen by the PC's owner: **Unattended** (the device connects without asking, as every device did before) or **Ask first** (the PC shows a popup each time and the device waits for the owner's answer). The host enforces it; the relay and the viewers are never trusted for it.

## The setting

- Stored per device in the trusted list (`trusted-devices.json`) as `access`: `"open"` or `"ask"`. A missing field reads as `open`; the host writes the field only for `ask`, so a list with no ask devices is byte-compatible with older hosts. An unreadable or unknown value reads as `ask`.
- New pairings start as `open`. Existing devices stay `open` until the owner changes them.
- The switch sits with each device in the Devices window (Win32) and in the Flutter app's device list. It is the devices pipe command `setAccess {id, access}`; the pipe's `list` rows carry `access`.
- A change applies from the next connection. A running session is not cut.

## The gate (host)

- Identity comes first: the signed handshake must verify (`Established`). Then, before anything else, the host decides admission per connection:
  - `open` device: admitted at once.
  - `ask` device, viewer without the `approval-v1` capability: the session ends with the existing ctl error `cap-missing` ("PC refused the session" in older viewers). It is never let in.
  - `ask` device, viewer with `approval-v1`: admitted at once only when the viewer's first ctl `caps` carries the current resume token; otherwise the PC shows the popup and the connection waits.
- Nothing a waiting device sends in `caps` is applied before the owner allowed it, not its name and not its capabilities (the first `caps` is applied on admission). The popup shows the name as stored on the PC.
- Until admitted, the host drops every endpoint message except `ping`, `pong`, `bye` and `caps`: no `offer`, `ice`, `answer`, media start (WebRTC or WSS), input, clipboard, files, previews, window list, log upload or monitor list. `viewer_epoch()` and `viewer_has_cap()` answer nothing, so the epoch-scoped media and file sockets on the relay are refused as well. This one check sits in `HostProtocol::consume`, which every transport passes through.

## Messages (ctl, relay unchanged)

The relay forwards ctl kinds it does not know (`^[a-z0-9-]{1,32}$`), so no relay change is needed.

- PC caps gain `approval-v1`; a viewer that supports the flow lists `approval-v1` in its caps.
- Host to viewer, kind `approval`, sent once the viewer's first `caps` has arrived, only to viewers that offered `approval-v1`:
  - `{"type":"approval","state":"allowed"}` (also for `open` devices, so the viewer has one rule); after an owner Allow it carries `"resume":"<token>"`.
  - `{"type":"approval","state":"waiting","seconds":30}`, later followed by `allowed`, `denied` or `timeout`.
  - `denied` and `timeout` carry `retryInSecs`; the host ends the session after sending them.
- Viewer to host: the first ctl `caps` may carry `"resume":"<token>"`. Cancel is the ordinary `bye` and a closed socket.
- A viewer that sees PC cap `approval-v1` holds back its offer, media start and input until `allowed`.

## Popup

A small topmost native window in the host process (`host/src/access_prompt.rs`; works with the BubblePlay window closed): the heading "<name> wants to connect", the device's ID below it (the same text the Devices list shows), a countdown that reads as the time left to answer ("Closes in 0:27"), **Allow** and **Deny**. The name is a device-supplied string, so the popup shows it as one clean line: line breaks, control characters and bidi/format characters are dropped, and it is measured with the real font and cut with an ellipsis to the room beside "wants to connect". It is drawn in its own clipped rectangle, so it can neither push the buttons out nor reorder or imitate other text in the popup. The buttons are owner-drawn in BubblePlay's colours (the plain system buttons ignore the dark theme); the focused button wears a strong ring, and **Deny** is the default button and has it: Enter, Esc and the close button all deny. The layout is checked at 100, 150 and 200 percent scaling. The popup is shown without taking the foreground, so typing in the owner's current window is never swallowed; a click on it activates it. There is one popup per device: a second request for the same device refreshes it. Several devices at once get one popup each, stacked upward from the bottom-right corner of the work area (a new column to the left when a column is full), so none covers another. It follows the Devices window's colours and fonts, in light and dark (the system "apps" theme) and in high contrast.

The host answers the timeout itself: the popup closes when the 30 seconds end, on `AccessEnded` (the viewer cancelled, the connection was lost or another answer came) and after Allow or Deny. Only Allow and Deny send a command. Allow sends `AccessAllow(id)`, Deny sends `AccessDeny(id)`, each once. After Deny or no answer the same device is answered `denied`/`timeout` at once for 15 seconds without a popup, so repeated attempts do not stack popups or take the focus.

The Devices window lists an **Ask first** check box in every device row. It shows the device's current setting and sends `SetAccess(id, ask|open)`; the host answers with a fresh list.

## Reconnects

On Allow the host mints a random 128-bit resume token and binds it, in memory only, to the device ID and public key. It travels only inside the encrypted ctl channel. The viewer keeps it for its automatic reconnects of the same session and sends it in the first `caps`. The host accepts it while the session is live and for 60 seconds after it dropped, then forgets it. Each accepted resume rotates the token. A `bye` (the viewer leaving on purpose), a revoke, a Deny or no answer, any change of the device's access setting, a host restart or a different device ends the token. A new connection from the user (no token) asks again.

### When the PC's own relay connection drops

A relay restart or any other cut of the PC's connection to the relay makes the host open a new protocol state for the next connection. The resume token and the cool-down are handed over to it (in memory only, kept in the channel pair that the host and the Devices window share), so the approval survives under the same limits:

- The 60 seconds count from the first cut. A reconnect does not restart the clock, and repeated cuts do not extend it.
- The token is still bound to the device ID and public key, and the device must still be paired and set to ask when the new connection opens. Everything above that ends the token still ends it, including a revoke or a setting change that arrives while the relay is away (the command waits for the new connection and is applied before any viewer message).
- An unanswered request does not survive: its popup closes with the connection and the device is asked again.
- The cool-down survives, so a cut of the relay cannot make the popup appear again and again.
- The relay learns nothing new and has no say: the token travels only inside the encrypted ctl channel and the host checks it against its own state.

## Windows viewer

`client-win` lists `approval-v1` in its first ctl `caps` (not in `auth-hello`) and keeps the token in memory (`net/approval.rs`, `net/session/approval.rs`). After the PC's caps it waits for `approval` before the offer, media start, input or anything else leaves: `waiting` stretches the wait to the PC's seconds plus a 10 s grace, so no connect timer fails first. `denied` and `timeout` end the session at once without a reconnect, and the app shows them as `Flow::Approval` with `Outcome::Denied` or `Outcome::TimedOut` (panel "Not allowed" / "No answer", each with Try again). While the PC waits the app shows `Outcome::Waiting` with Cancel; Cancel and any other user stop send `bye`. The app state shape is unchanged.

## Revoke

Unchanged: a revoked device is removed and its live session ends.

## Accepted limits

- On the lock screen, or with nobody signed in, the popup cannot be seen or answered (the host runs in the user's session), so the request ends as no answer.
- The popup is topmost but does not take the focus, so typing is never swallowed by it. Over an exclusive fullscreen app it may stay hidden and then ends as no answer.
- A session that is already admitted can click Allow for another device's popup, because it can send input to the desktop.
- The pipe commands `accessAllow` and `accessDeny` exist only in end-to-end test builds (feature `test-hooks`); a shipped build has no way to answer a request except the popup, and the release package check fails if the binaries name them.

## Storage, uninstall and downgrade

- The setting is the `access` field of `%LOCALAPPDATA%\BubblePlay\trusted-devices.json` (DPAPI-protected, written only by the host).
- Uninstalling with "keep data" (the default; a silent uninstall also keeps it) leaves `%LOCALAPPDATA%\BubblePlay` alone, so the file and the settings stay; only `/REMOVEDATA` deletes it ([installer and updates](../installer-and-updates.md)).
- A host from before this change refuses a list that contains `access` (the entries reject unknown fields). It reports "not a valid trusted device list; the file was left unchanged" and the device-key host does not open the list (it takes no viewers); the file is not replaced or emptied. Updating again restores it. The field disappears once no device is set to ask.
