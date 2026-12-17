// Which copy is the newest: the one on this computer or the one on the PC. Every copy gets a time
// from this page's clock when it becomes known; Ctrl/Cmd+V then pastes the later one, in any format.
// A copy on the PC is known from the PC's messages and from Ctrl+C/X sent to it. A copy here is
// known from `clipboardchange` (also raised on return for a copy made in another application) or,
// without it, from content not seen before after the page was left and entered again.
const UNCONFIRMED_COPY_MS = 1000;

export class CopyOrder {
  constructor({ changeEvents = false, now = () => performance.now() } = {}) {
    this.changeEvents = changeEvents; // this browser reports copies made on this computer
    this.now = now;
    this.hostReports = false; // the PC reports each of its copies, files and folders included
    this.pcAt = -Infinity;
    this.pcKeyAt = null; // Ctrl+C/X went to the PC, its copy not reported yet
    this.hereAt = 0;
    this.returnedAt = 0;
    this.seen = null; // what the last paste carried, and when it was first seen
    this.seenAt = 0;
    this.hostText = null;
  }
  pcCopied(text = null) {
    if (text !== null) this.hostText = text;
    this.pcAt = this.now(); this.pcKeyAt = null;
  }
  /** Files are announced only after they were read in full: the key press is the better time. */
  pcOffered({ source, items }) {
    if (this.hostReports || source !== "clipboard" || !items.length) return;
    this.pcAt = Math.max(this.pcAt, this.pcKeyAt ?? this.now()); this.pcKeyAt = null;
  }
  pcCopyKey() { this.pcKeyAt = this.now(); }
  copiedHere() { this.hereAt = this.now(); }
  /** The page is in front again. Before its first click (`clicked`) no copy here is reported: assume one. */
  returned(clicked = true) { this.returnedAt = this.now(); if (!clicked) this.copiedHere(); }
  lastPcCopy() {
    const key = this.pcKeyAt;
    const counts = key !== null && !(this.hostReports && this.now() - key > UNCONFIRMED_COPY_MS);
    return counts ? Math.max(this.pcAt, key) : this.pcAt;
  }
  /**
   * For a paste of `content` from this computer's clipboard. `newer`: it was copied after the PC's
   * last known copy. `fresh`: it is also a copy no earlier paste carried, so it beats a PC copy
   * this page was never told about.
   */
  judge(content) {
    const unseen = content !== this.seen, pc = this.lastPcCopy();
    const firstSeen = this.seenAt;
    this.seen = content;
    if (unseen || this.hereAt > firstSeen) this.seenAt = this.now();
    if (this.hostText !== null && plainLines(content) === plainLines(this.hostText)) return { newer: false, fresh: false };
    const at = this.changeEvents ? this.hereAt : Math.max(this.hereAt, unseen ? this.returnedAt : firstSeen);
    const newer = at > pc;
    return { newer, fresh: newer && (unseen || this.hereAt > firstSeen) };
  }
}

/** The order of copies for this page; `writing` says the page itself is writing to `clipboard`. */
export function watchCopies(clipboard, writing) {
  const order = new CopyOrder({ changeEvents: Boolean(clipboard && "onclipboardchange" in clipboard) });
  clipboard?.addEventListener?.("clipboardchange", () => { if (!writing()) order.copiedHere(); });
  return order;
}

function plainLines(text) { return text.replaceAll("\r\n", "\n"); }

/** Stands for pasted files. The browser dates a bare image at the paste, so its date says nothing. */
export function filesContent(files) {
  const date = file => /^image\.\w+$/i.test(file.name) ? "" : file.lastModified;
  return `files:${files.map(file => [file.name, file.size, date(file)].join("/")).join("|")}`;
}
