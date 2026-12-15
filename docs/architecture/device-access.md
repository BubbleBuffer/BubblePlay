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

A small topmost native window in the host process (works with the BubblePlay window closed): the device's name, **Allow**, **Deny** and a countdown of 30 seconds. **Deny** is the default button and has the focus. No answer in 30 seconds counts as Deny (`timeout`). The popup closes when the viewer cancels or the connection is lost. After Deny or no answer the same device is answered `denied`/`timeout` at once for 15 seconds without a popup, so repeated attempts do not stack popups or take the focus.

## Reconnects

On Allow the host mints a random 128-bit resume token and binds it, in memory only, to the device ID and public key. It travels only inside the encrypted ctl channel. The viewer keeps it for its automatic reconnects of the same session and sends it in the first `caps`. The host accepts it while the session is live and for 60 seconds after it dropped, then forgets it. Each accepted resume rotates the token. A `bye` (the viewer leaving on purpose), a revoke, a host restart or a different device ends the token. A new connection from the user (no token) asks again.

## Revoke

Unchanged: a revoked device is removed and its live session ends.
