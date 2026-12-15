# Clipboard

The PC and a viewer share clipboard text in both directions, and the PC also sends images to viewers that support them. The most recent copy wins: client text never replaces a PC copy that is newer than the client's own copy.

## Rule

- Every change to the PC clipboard that the host did not make itself counts as a local copy, in any format: text, image or files, even one that is never synced to the client. The host sees it by its clipboard sequence number; its own writes (client text, file lists placed for a paste upload) are recorded by sequence number and never count.
- A local copy that the poll has not reported yet still counts when client text arrives: the host compares the current sequence number with the last one it saw before it decides.
- Client text is applied only when it is a client-side copy newer than the PC's last local copy. Applying it makes it the newest copy.
- Otherwise the text is dropped, the clipboard stays as it is, and a paste request still pastes the PC clipboard (the newest copy).
- Order is decided by events on the host, not by comparing the clocks of two machines.

## Freshness on the wire

The browser-to-host text packet (type 12, see [`input-contract.json`](../../fixtures/input-contract.json)) has these flag bits: `1` paste, `2` the sender says this text is a copy made since the PC last saw it (fresh), `4` it says it is text it already had (stale: a repeat, or the PC's own text coming back). The host advertises `recency: true` in `input-capabilities`; a client sets bits 2 or 4 only when it saw that, because older hosts reject unknown bits.

| PC state since the last client text | fresh | stale | no bit (older client) |
| --- | --- | --- | --- |
| no local copy | applied | applied | applied |
| local text copy | applied | kept | applied (legacy: text over text) |
| local image or files copy | applied | kept | kept |

The decision is `Recency::accepts` in [`clipboard_recency.rs`](../../host/src/clipboard_recency.rs), run on the clipboard worker thread before each write.

## Clients

- Browser viewer: text goes to the PC only on Ctrl/Cmd+V. It is fresh when it differs from the text last sent and from the text the PC last sent here; a copy or cut in the page, or a lost capability, starts over. A copy made earlier in another application that the viewer has never seen counts as fresh.
- Android: text goes to the PC only when the user taps Paste phone clipboard, so it always says fresh.
- Windows client and Flutter app: the PC's clipboard (text and PNG images) comes to this computer, with the browser's limits and gating (`net/clipboard.rs`). It is written to the Windows clipboard on its own while Auto copy is on and the app is in front, otherwise the strip's Copy remote clipboard button writes it; the secure desktop or a lost capability drops it. Nothing goes from this computer to the PC yet.
