import { sessionSandbox } from "./helpers/session-context.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { ClipboardReceiver, clipboardPackets } from "../public/input.js";
import { RemoteClipboardWriter, freshnessFlags, pasteHostClipboard } from "../public/remote-clipboard.js";
import { CopyOrder, watchCopies, filesContent } from "../public/clipboard-order.js";

const tick = () => new Promise(resolve => setImmediate(resolve));
const receiver = readFileSync(new URL("../public/receiver.js", import.meta.url), "utf8");

function writerHarness(autoCopy = true) {
  const calls = [], completions = [], pending = [];
  const writer = new RemoteClipboardWriter({ autoCopy, onPending: value => pending.push(value), clipboard: {
    writeText: value => { calls.push(value); return new Promise(resolve => completions.push(resolve)); },
  } });
  return { writer, calls, completions, pending };
}

test("manual mode keeps only the latest PC snapshot armed across focus until a click", async () => {
  const { writer, calls, completions, pending } = writerHarness(false);
  writer.receive("old", true); writer.receive("latest", true);
  writer.writeAutomatically(false); writer.writeAutomatically(true);
  assert.deepEqual(calls, []);
  assert.equal(writer.pending, "latest"); assert.equal(pending.at(-1), true);
  writer.write(); assert.deepEqual(calls, ["latest"]);
  completions.shift()(); await tick();
  assert.equal(writer.pending, null); assert.equal(pending.at(-1), false);
});

test("the later copy wins by time, whichever side made it and whatever it holds", () => {
  const run = (options, steps) => {
    let clock = 0;
    const order = new CopyOrder({ now: () => clock, ...options });
    let last;
    for (const step of steps) { clock += 100; last = step(order) ?? last; }
    return last;
  };
  const paste = text => order => order.judge(text), wait = order => { order.now = (now => () => now() + 5000)(order.now); };
  const key = order => order.pcCopyKey(), notice = order => order.pcCopied(), here = order => order.copiedHere();
  const back = order => order.returned(), files = order => order.pcOffered({ source: "clipboard", items: [{}] }), reports = order => { order.hostReports = true; };
  const events = { changeEvents: true };
  const PC = { newer: false, fresh: false }, HERE = { newer: true, fresh: true }, REPEAT = { newer: true, fresh: false };
  const table = [
    ["nothing copied on the PC", {}, [paste("a")], HERE],
    ["old text, then a file copied on the PC with Ctrl+C", {}, [key, paste("a")], PC],
    ["same, after the text was pasted once", {}, [paste("a"), key, paste("a")], PC],
    ["same, the PC announces the file late", {}, [key, wait, files, paste("a")], PC],
    ["a PC copy reported without a key, such as a folder from a menu", events, [reports, notice, paste("a")], PC],
    ["text copied in another application after the PC's copy", events, [key, back, here, paste("b")], HERE],
    ["only switched applications, copied nothing", events, [key, back, paste("a")], PC],
    ["the same before the first click in the page", events, [notice, order => order.returned(false), paste("a")], HERE],
    ["a large file announced after a newer copy here", events, [key, here, files, paste("b")], HERE],
    ["no change events: new text after coming back", {}, [paste("a"), key, back, paste("b")], HERE],
    ["no change events: old text after coming back", {}, [paste("a"), key, back, paste("a")], PC],
    ["Ctrl+C that copied nothing on the PC", events, [reports, here, key, wait, paste("a")], HERE],
    ["Ctrl+C right before Ctrl+V, the PC's report still on its way", events, [reports, here, key, paste("a")], PC],
    ["the PC's own text coming back", events, [order => order.pcCopied("x\r\ny"), here, paste("x\ny")], PC],
    ["pasting the same text twice", {}, [paste("a"), paste("a")], REPEAT],
  ];
  for (const [name, options, steps, expected] of table) assert.deepEqual(run(options, steps), expected, name);
  assert.equal(filesContent([{ name: "image.png", size: 5, lastModified: 1 }]), filesContent([{ name: "image.png", size: 5, lastModified: 2 }]));
  assert.deepEqual([freshnessFlags(true, true), freshnessFlags(false, true), freshnessFlags(true, false)], [2, 4, 0]);
  assert.equal(clipboardPackets("hi", 1, { flags: 4 })[0][1], 1 | 4, "flags travel next to the paste bit");
});

test("turning automatic copying off suppresses a newer snapshot queued behind an active write", async () => {
  const { writer, calls, completions } = writerHarness();
  writer.receive("submitted", true); writer.receive("queued", true);
  writer.setAutomatic(false, true);
  completions.shift()(); await tick();
  assert.deepEqual(calls, ["submitted"]); assert.equal(writer.pending, "queued");
  writer.write(); assert.deepEqual(calls, ["submitted", "queued"]);
  completions.shift()(); await tick();
});

test("new PC content in manual mode does not flush when an older automatic write finishes", async () => {
  const { writer, calls, completions } = writerHarness();
  writer.receive("submitted", true); writer.setAutomatic(false, true); writer.receive("new", true);
  completions.shift()(); await tick();
  assert.deepEqual(calls, ["submitted"]); assert.equal(writer.pending, "new");
  writer.setAutomatic(true, true); assert.deepEqual(calls, ["submitted", "new"]);
  completions.shift()(); await tick();
});

test("blur defers a queued automatic write until focus returns", async () => {
  const { writer, calls, completions } = writerHarness();
  writer.receive("submitted", true); writer.receive("queued", true); writer.writeAutomatically(false);
  completions.shift()(); await tick();
  assert.deepEqual(calls, ["submitted"]);
  writer.writeAutomatically(true); assert.deepEqual(calls, ["submitted", "queued"]);
  completions.shift()(); await tick();
});

test("local paste discards a deferred PC snapshot and prevents its queued write", async () => {
  const { writer, calls, completions, pending } = writerHarness();
  writer.receive("submitted", true); writer.receive("queued", true); writer.discardPending();
  completions.shift()(); await tick(); writer.writeAutomatically(true); writer.write();
  assert.deepEqual(calls, ["submitted"]); assert.equal(writer.pending, null);
  assert.equal(writer.latest, null); assert.equal(pending.at(-1), false);
});

function receiverHarness({ autoCopy = false, clipboard = {}, compare = async () => true } = {}) {
  const documentEvents = new Map(), windowEvents = new Map(), sent = [], flags = [], uploads = [], button = { hidden: true }, setting = {};
  const context = {
    ClipboardReceiver, RemoteClipboardWriter, watchCopies, filesContent, freshnessFlags, pasteHostClipboard, sameClipboardImage: compare,
    navigator: { clipboard }, globalThis: {}, settings: { clipboardAutoCopy: autoCopy },
    document: { hasFocus: () => true, getElementById: id => id === "setting-clipboard-auto-copy" ? setting : button,
      addEventListener: (name, handler) => documentEvents.set(name, handler) },
    window: { addEventListener: (name, handler) => windowEvents.set(name, handler) },
    desktopKind: "default", inputReady: true, mediaEpoch: 1, inputSurface: { focus() {} }, held: new Set(),
    keyboardActive: () => true, keyDescriptor: () => true,
    input: { physicalKey: (...args) => sent.push(args), clipboard: (text, id, options) => { sent.push(text); flags.push(options.flags); return true; } },
    fileTransferAvailable: () => true, filesFromPaste: event => event.files ?? [],
    fileClient: { upload: (...args) => uploads.push(args) },
    setTimeout, clearTimeout, persistSettings: () => { context.saved = { ...context.settings }; },
  };
  const clipboardBlock = receiver.slice(receiver.indexOf("let hostInputCapabilities ="), receiver.indexOf("// ---- file transfer (hook 5/5)"));
  const keydownStart = receiver.indexOf('document.addEventListener("keydown", (e) => {', receiver.indexOf("function keyboardActive()"));
  const keydownBlock = receiver.slice(keydownStart, receiver.indexOf('document.addEventListener("keyup",', keydownStart));
  const settingStart = receiver.indexOf('const clipboardAutoCopySwitch =');
  const settingBlock = receiver.slice(settingStart, receiver.indexOf('const scrollSpeedSelect =', settingStart));
  runInNewContext(`${clipboardBlock}\n${keydownBlock}\n${settingBlock}\nthis.writer = remoteClipboardWriter; this.receive = receiveRemoteClipboard; this.order = copyOrder; applyInputCapabilities({ protocol: 1, clipboard: true, recency: true });`, sessionSandbox(context));
  const key = (key = "v", modifier = "ctrlKey") => {
    let prevented = false;
    documentEvents.get("keydown")({ key, code: `Key${key.toUpperCase()}`, [modifier]: true, preventDefault() { prevented = true; } });
    return prevented;
  };
  const paste = (text = "local", files = []) => documentEvents.get("paste")({ files, clipboardData: { files, getData: () => text }, preventDefault() {} });
  return { context, writer: context.writer, receive: context.receive, key, paste, documentEvents, windowEvents, sent, flags, uploads, button, setting };
}

test("receiver Settings opt-out persists and host updates arm the chip until clicked", async () => {
  const writes = [], h = receiverHarness({ autoCopy: true, clipboard: { writeText: async text => { writes.push(text); } } });
  assert.equal(h.setting.checked, true);
  h.setting.checked = false; h.setting.onchange();
  assert.equal(h.context.saved.clipboardAutoCopy, false);
  h.receive({ protocol: 1, id: 1, index: 0, count: 1, text: "PC text" });
  h.windowEvents.get("focus")();
  assert.deepEqual(writes, []); assert.equal(h.button.hidden, false);
  h.button.onclick({ stopPropagation() {} }); await tick();
  assert.deepEqual(writes, ["PC text"]); assert.equal(h.button.hidden, true);
});

test("receiver automatic mode writes host text by default", async () => {
  const writes = [], h = receiverHarness({ autoCopy: true, clipboard: { writeText: async text => { writes.push(text); } } });
  h.receive({ protocol: 1, id: 1, index: 0, count: 1, text: "PC text" }); await tick();
  assert.deepEqual(writes, ["PC text"]); assert.equal(h.button.hidden, true);
});

test("Ctrl+V after Ctrl+C on the PC keeps the PC's copy, for local text, files and images alike", () => {
  for (const modifier of ["ctrlKey", "metaKey"]) {
    const h = receiverHarness();
    h.key("v", modifier); h.paste("old text");
    h.sent.length = h.flags.length = 0;
    h.key("c", modifier); h.sent.length = 0;
    assert.equal(h.key("v", modifier), false, "browser must raise the local paste event");
    h.paste("old text");
    assert.deepEqual([h.sent, h.flags], [["old text"], [4]], "marked as older, so the PC keeps its own");
    h.sent.length = 0; h.key("v", modifier); h.paste("", [{ name: "old.txt", size: 1, lastModified: 1 }]);
    assert.equal(h.uploads.length, 0); assert.ok(h.sent.some(([code]) => code === "KeyV"), "the PC pastes its own");
    h.documentEvents.get("copy")();
    h.key("v", modifier); h.paste("", [{ name: "new.txt", size: 1, lastModified: 1 }]);
    assert.equal(h.uploads.length, 1, "a copy made here since then goes to the PC");
  }
});

test("copy, cut and their local keyboard shortcuts invalidate pending PC snapshots", () => {
  const h = receiverHarness();
  for (const key of ["c", "x"]) {
    h.writer.receive("PC pending", true); h.key(key);
    assert.equal(h.writer.pending, null); assert.equal(h.writer.latest, null);
  }
  for (const event of ["copy", "cut"]) {
    h.writer.receive("PC pending", true); h.documentEvents.get(event)();
    assert.equal(h.writer.pending, null); assert.equal(h.button.hidden, true);
  }
});

test("a successfully copied PC image still uses native host paste when unchanged", async () => {
  const h = receiverHarness({ autoCopy: true, clipboard: { writeText: async () => {} } });
  const image = { mimeType: "image/png", data: new Uint8Array([1]) }, localFile = { type: "image/png" };
  h.writer.ClipboardItem = class {}; h.writer.clipboard.write = async () => {};
  h.writer.receive(image, true); await tick(); h.key(); h.paste("", [localFile]); await tick();
  assert.equal(h.uploads.length, 0); assert.ok(h.sent.some(([code]) => code === "KeyV"));
});

test("PC replacement during image comparison still uploads the captured local paste", async () => {
  let resolveComparison;
  const h = receiverHarness({ autoCopy: true, compare: () => new Promise(resolve => { resolveComparison = resolve; }) });
  const image = { mimeType: "image/png", data: new Uint8Array([1]) }, localFile = { type: "image/png" };
  h.writer.ClipboardItem = class {}; h.writer.clipboard.write = async () => {};
  h.writer.receive(image, true); await tick(); h.key(); h.paste("", [localFile]);
  h.writer.receive("replacement", false); resolveComparison(true); await tick();
  assert.deepEqual(h.uploads[0], [[localFile], "paste"]); assert.deepEqual(h.sent, []);
});
