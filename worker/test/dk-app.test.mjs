import test from "node:test";
import assert from "node:assert/strict";
import { createApp, normalizePairingInput, readPairingLink, sortPcs, FORGET_ENDPOINT } from "../public/dk-app.js";

const VIEWER_ID = "47Z3-3QX1-AJH6-2RKB";
const PC_ID = "77VH-7M56-8GJK-Y12J";
const SHARED_NAME = "bubblebuffer-device-key";
const PUBLIC = "A".repeat(43);
const PLAIN = JSON.stringify({ format: SHARED_NAME, id: VIEWER_ID, label: "Test", public: PUBLIC, kdf: null, aead: null });
const PROTECTED = JSON.stringify({ format: SHARED_NAME, id: VIEWER_ID, label: "Test", public: PUBLIC, kdf: { alg: "argon2id" }, aead: { alg: "aes-256-gcm" } });

function fakeGate() {
  const calls = [];
  const gate = { calls, last: name => calls.filter(call => call[0] === name).at(-1)?.[1] };
  for (const name of ["showKeyScreen", "showPcList", "showPairing", "showRefusal", "showBusy", "hide"])
    gate[name] = arg => calls.push([name, arg]);
  return gate;
}

function memoryStore({ key = null, pcs = [], unlocked = null } = {}) {
  const records = new Map(pcs.map(pc => [pc.id, { ...pc }]));
  const log = [];
  return {
    log, records,
    unlocked: () => unlocked,
    async load() { return key; },
    async save(text) { key = text; unlocked = null; },
    async clear() { log.push(["clear"]); key = null; unlocked = null; },
    async loadUnlocked() { return unlocked; },
    async saveUnlocked(record) { log.push(["saveUnlocked", record.id]); unlocked = record; },
    async clearUnlocked() { log.push(["clearUnlocked"]); unlocked = null; },
    async listPcs() { return [...records.values()]; },
    async getPc(id) { return records.get(id) ?? null; },
    async putPc(record) { records.set(record.id, record); },
    async renamePc(id, name) { log.push(["rename", id, name]); records.get(id).name = name; },
    async removePc(id) { log.push(["remove", id]); records.delete(id); },
    async touchPc(id) { log.push(["touch", id]); },
  };
}

const IDENTITY_KEY = { id: VIEWER_ID, publicKey: new Uint8Array(32), privateKey: { type: "private" } };
function fakeUnlock(calls = []) {
  return async (text, passphrase) => {
    calls.push(passphrase);
    if (JSON.parse(text).kdf && passphrase !== "right") {
      const error = new Error("authentication failed");
      error.code = passphrase === undefined ? "passphrase-required" : "authentication-failed";
      throw error;
    }
    return IDENTITY_KEY;
  };
}

function fakeLocation(href) {
  const location = { href, assigned: [], reloads: 0, assign(url) { this.assigned.push(url); }, reload() { this.reloads++; } };
  const history = { calls: [], replaceState(_state, _title, url) { this.calls.push(url); location.href = new URL(url, location.href).href; } };
  return { location, history };
}

function app({ key = PLAIN, pcs = [], href = "https://relay.test/", keyUi = null, fetch, openPairing, unlockCalls, store, unlock, unlocked } = {}) {
  const gate = fakeGate();
  store ??= memoryStore({ key, pcs, unlocked });
  const { location, history } = fakeLocation(href);
  const sessions = [];
  const pairings = [];
  const instance = createApp({
    gate, store, keyUi, location, history, unlock: unlock ?? fakeUnlock(unlockCalls),
    loadSession: async () => ({ startSession: options => sessions.push(options), endSession: () => sessions.push("ended") }),
    fetch: fetch ?? (async () => ({ ok: true })),
    reload: () => location.reload(),
    openPairing: openPairing ?? (options => { pairings.push(options); return { close() {} }; }),
  });
  return { instance, gate, store, location, history, sessions, pairings };
}

const flush = () => new Promise(resolve => setImmediate(resolve));

test("no stored key shows the setup screen, whose create/import open the existing dialogs", async () => {
  let created = 0;
  const h = app({ key: null, keyUi: { createKey: async () => { created++; return false; }, importKey: async () => false } });
  await h.instance.start();
  const screen = h.gate.last("showKeyScreen");
  assert.equal(screen.mode, "setup");
  assert.equal(typeof screen.onCreate, "function");
  assert.equal(typeof screen.onImport, "function");
  assert.equal(screen.onRemove, undefined);
  assert.equal(h.gate.last("showPcList"), undefined);
  await screen.onCreate();
  assert.equal(created, 1);
  // Cancelled: still no key, so setup again.
  assert.equal(h.gate.calls.filter(call => call[0] === "showKeyScreen").length, 2);
});

test("creating a key in setup continues to the PC list", async () => {
  const h = app({ key: null });
  const store = h.store;
  const h2 = createApp({ gate: h.gate, store, location: h.location, history: h.history, unlock: fakeUnlock(),
    keyUi: { createKey: async () => { await store.save(PLAIN); return true; }, importKey: async () => false },
    loadSession: async () => ({}) });
  await h2.start();
  await h.gate.last("showKeyScreen").onCreate();
  assert.equal(h.gate.last("showPcList").deviceId, VIEWER_ID);
});

test("protected key: wrong passphrase rejects with wrong-passphrase, then the right one unlocks", async () => {
  const unlockCalls = [];
  const h = app({ key: PROTECTED, unlockCalls });
  await h.instance.start();
  const screen = h.gate.last("showKeyScreen");
  assert.equal(screen.mode, "unlock");
  assert.equal(typeof screen.onRemove, "function");
  await assert.rejects(screen.onUnlock("wrong"), error => error.code === "wrong-passphrase");
  assert.equal(h.gate.last("showPcList"), undefined);
  assert.equal(h.instance.identity(), null);
  await screen.onUnlock("right");
  assert.deepEqual(unlockCalls, ["wrong", "right"]);
  assert.equal(h.gate.last("showPcList").deviceId, VIEWER_ID);
  assert.equal(h.instance.identity().privateKey, IDENTITY_KEY.privateKey);
});

test("plain key unlocks without asking and shows the sorted PC list", async () => {
  const pcs = [
    { id: "AAAA-AAAA-AAAA-AAAA", name: "Old", public: PUBLIC, paired: 1, lastUsed: 10 },
    { id: PC_ID, name: "Desk", public: PUBLIC, paired: 1, lastUsed: 20 },
    { id: "BBBB-BBBB-BBBB-BBBB", name: "Never", public: PUBLIC, paired: 1, lastUsed: null },
  ];
  const h = app({ pcs });
  await h.instance.start();
  assert.equal(h.gate.last("showKeyScreen"), undefined);
  const list = h.gate.last("showPcList");
  assert.equal(list.deviceId, VIEWER_ID);
  assert.deepEqual(list.pcs, [
    { id: PC_ID, name: "Desk", lastUsed: 20 },
    { id: "AAAA-AAAA-AAAA-AAAA", name: "Old", lastUsed: 10 },
    { id: "BBBB-BBBB-BBBB-BBBB", name: "Never", lastUsed: null },
  ]);
  assert.deepEqual(sortPcs(pcs).map(pc => pc.name), ["Desk", "Old", "Never"]);
  for (const name of ["onConnect", "onRename", "onRemove", "onPair", "onForgetBrowser", "onLock"]) assert.equal(typeof list[name], "function");
});

test("?pc= naming a stored PC connects directly with the unlocked identity", async () => {
  const h = app({ pcs: [{ id: PC_ID, name: "Desk", public: PUBLIC, paired: 1, lastUsed: null }], href: `https://relay.test/?pc=${PC_ID}&transport=wss` });
  await h.instance.start();
  assert.equal(h.gate.last("showPcList"), undefined);
  assert.equal(h.sessions.length, 1);
  assert.equal(h.sessions[0].pc, PC_ID);
  assert.equal(h.sessions[0].pinnedPublic, PUBLIC);
  assert.equal(h.sessions[0].gate, h.gate);
  assert.deepEqual(h.sessions[0].identity, { id: VIEWER_ID, publicRaw: IDENTITY_KEY.publicKey, privateKey: IDENTITY_KEY.privateKey });
  assert.match(h.location.href, /transport=wss/);
});

test("?pc= for an unknown PC shows the list instead", async () => {
  const h = app({ href: `https://relay.test/?pc=${PC_ID}` });
  await h.instance.start();
  assert.equal(h.sessions.length, 0);
  assert.ok(h.gate.last("showPcList"));
});

test("/pair fragment is dropped at once and pairing gets normalised values", async () => {
  const h = app({ href: "https://relay.test/pair#pc=77vh-7m56-8gjk-y12j&code=7k3qd-m9xlp" });
  await h.instance.start();
  assert.deepEqual(h.history.calls, ["/pair"]);
  assert.equal(new URL(h.location.href).hash, "");
  assert.equal(h.pairings.length, 1);
  assert.equal(h.pairings[0].pc, PC_ID);
  assert.equal(h.pairings[0].href, "https://relay.test/pair");
  assert.match(h.pairings[0].pair, /^[A-Za-z0-9_-]{43}$/);
  assert.equal(h.pairings[0].origin, "https://relay.test");
  assert.equal(h.gate.last("showPairing").state, "connecting");
  assert.equal(h.gate.last("showPairing").pcId, PC_ID);
});

test("the fragment is dropped before the key screen even when unlock is pending", async () => {
  const h = app({ key: PROTECTED, href: "https://relay.test/pair?x=1#pc=77VH-7M56-8GJK-Y12J&code=7K3QDM9X2P" });
  await h.instance.start();
  assert.deepEqual(h.history.calls, ["/pair?x=1"]);
  assert.equal(h.pairings.length, 0);
  await h.gate.last("showKeyScreen").onUnlock("right");
  assert.equal(h.pairings[0].pc, PC_ID);
});

test("an invalid pairing link shows a failed pairing screen with a way back", async () => {
  const h = app({ href: "https://relay.test/pair#pc=nope&code=7K3QDM9X2P" });
  await h.instance.start();
  const screen = h.gate.last("showPairing");
  assert.equal(screen.state, "failed");
  assert.match(screen.message, /PC ID/);
  await screen.onBack();
  assert.ok(h.gate.last("showPcList"));
  assert.equal(h.pairings.length, 0);
});

test("gate onPair normalises and rejects invalid input with a message", async () => {
  const h = app();
  await h.instance.start();
  const list = h.gate.last("showPcList");
  await assert.rejects(list.onPair({ pc: PC_ID, code: "short" }), /pairing code/);
  await list.onPair({ pc: ` ${PC_ID.toLowerCase()} `, code: "7k3qd m9x2p" });
  assert.equal(h.pairings[0].pc, PC_ID);
  assert.deepEqual(normalizePairingInput({ pc: "77vh7m568gjky12j", code: "oiL0O-12345" }), { pc: PC_ID, code: "0110012345" });
  assert.equal(readPairingLink("https://relay.test/?pc=x"), null);
});

test("pairing refusal shows the failed screen; cancel returns to the list", async () => {
  const h = app();
  await h.instance.start();
  await h.gate.last("showPcList").onPair({ pc: PC_ID, code: "7K3QDM9X2P" });
  h.pairings[0].onRefused({ code: 1008 });
  assert.equal(h.gate.last("showPairing").state, "failed");
  assert.equal(h.gate.last("showPairing").message,
    "The relay did not accept this code. Check the PC ID and code, or open a new code on the PC.");
  await h.gate.last("showPcList").onPair({ pc: PC_ID, code: "7K3QDM9X2P" });
  h.gate.last("showPairing").onCancel();
  await flush();
  h.pairings[1].onClosed({ code: 1000 });
  assert.equal(h.gate.calls.at(-1)[0], "showPcList");
});

test("pairing with a key the PC already trusts says so instead of 'not reachable'", async () => {
  const h = app();
  await h.instance.start();
  await h.gate.last("showPcList").onPair({ pc: PC_ID, code: "7K3QDM9X2P" });
  h.pairings[0].onAlreadyTrusted();
  const refusal = h.gate.last("showRefusal");
  assert.equal(refusal.title, "Already paired");
  assert.match(refusal.body, /already trusts this browser's key/);
  h.pairings[0].onClosed({ code: 1000 }, { admitted: false });
  assert.equal(h.gate.last("showRefusal"), refusal);
});

test("a relay close reason is shown and logged, and the pairing code is never logged", () => withLog(async ({ lines, secrets }) => {
  const h = app();
  await h.instance.start();
  await h.gate.last("showPcList").onPair({ pc: PC_ID, code: "7K3QDM9X2P" });
  h.pairings[0].onRefused({ code: 1008, reason: "unknown pc" });
  assert.equal(h.gate.last("showPairing").message,
    "The relay did not accept this code. Check the PC ID and code, or open a new code on the PC. Reason: unknown pc.");
  const refused = lines.find(item => item.msg === "pairing refused by the relay");
  assert.deepEqual(refused.fields, { closeCode: 1008, reason: "unknown pc" });
  assert.ok(secrets.includes("7K3QD-M9X2P") && secrets.includes("7K3QDM9X2P"), "every form of the code is registered");
  assert.ok(!JSON.stringify(lines).includes("7K3QD"));
}));

test("list rename, remove, forget and lock call the store, fetch and reload", async () => {
  const fetches = [];
  const h = app({ pcs: [{ id: PC_ID, name: "Desk", public: PUBLIC, paired: 1, lastUsed: null }],
    fetch: async (url, options) => { fetches.push([url, options]); return { ok: true }; } });
  await h.instance.start();
  await h.gate.last("showPcList").onRename(PC_ID, "Office");
  assert.deepEqual(h.store.log.at(-1), ["rename", PC_ID, "Office"]);
  assert.equal(h.gate.last("showPcList").pcs[0].name, "Office");
  await h.gate.last("showPcList").onRemove(PC_ID);
  assert.deepEqual(h.store.log.at(-1), ["remove", PC_ID]);
  assert.deepEqual(h.gate.last("showPcList").pcs, []);
  await h.gate.last("showPcList").onForgetBrowser();
  assert.deepEqual(fetches, [[FORGET_ENDPOINT, { method: "POST", credentials: "same-origin" }]]);
  assert.equal(FORGET_ENDPOINT, "/__gate/forget");
  assert.equal(h.location.reloads, 1);
  await h.gate.last("showPcList").onLock();
  assert.equal(h.location.reloads, 2);
  assert.deepEqual(h.store.log.at(-1), ["clearUnlocked"]);
});

test("a failed forget rejects for the gate and does not reload", async () => {
  const h = app({ fetch: async () => ({ ok: false, status: 503 }) });
  await h.instance.start();
  await assert.rejects(h.gate.last("showPcList").onForgetBrowser(), /could not be forgotten/);
  const h2 = app({ fetch: async () => { throw new TypeError("offline"); } });
  await h2.instance.start();
  await assert.rejects(h2.gate.last("showPcList").onForgetBrowser(), /could not be forgotten/);
  assert.equal(h.location.reloads + h2.location.reloads, 0);
});

test("connect from the list starts the session, then lock ends it before reload", async () => {
  const h = app({ pcs: [{ id: PC_ID, name: "Desk", public: PUBLIC, paired: 1, lastUsed: null }] });
  await h.instance.start();
  await h.gate.last("showPcList").onConnect(PC_ID);
  assert.equal(h.sessions[0].pc, PC_ID);
  assert.equal(new URL(h.location.href).searchParams.get("pc"), PC_ID);
  assert.equal(h.gate.last("showBusy"), "Connecting to Desk…");
  await h.instance.lock();
  assert.deepEqual(h.sessions.at(-1), "ended");
  assert.equal(h.store.unlocked(), null, "lock deletes the kept unlocked key");
  h.instance.switchPc();
  assert.deepEqual(h.location.assigned, ["https://relay.test/"]);
});

test("use a different key clears the stored key and returns to setup", async () => {
  const h = app({ key: PROTECTED });
  await h.instance.start();
  await h.gate.last("showKeyScreen").onRemove();
  assert.deepEqual(h.store.log, [["clear"]]);
  assert.equal(h.gate.last("showKeyScreen").mode, "setup");
});

test("an unreadable stored key offers setup with removal", async () => {
  const h = app({ key: "{not json" });
  await h.instance.start();
  const screen = h.gate.last("showKeyScreen");
  assert.equal(screen.mode, "setup");
  assert.equal(typeof screen.onRemove, "function");
});

// ---- A stored key in another format counts as no key.
const OTHER_PLAIN_TEXT = JSON.stringify({ format: "other-format", id: VIEWER_ID, label: "Test", kdf: null, aead: null });
const OTHER_PROTECTED_TEXT = JSON.stringify({ format: "other-format", id: VIEWER_ID, label: "Test", kdf: { alg: "argon2id" }, aead: { alg: "aes-256-gcm" } });

test("a stored key in another format shows the setup screen without removal, whether plain or protected", async () => {
  for (const key of [OTHER_PLAIN_TEXT, OTHER_PROTECTED_TEXT]) {
    const h = app({ key, unlockCalls: [] });
    await h.instance.start();
    const screen = h.gate.last("showKeyScreen");
    assert.equal(screen.mode, "setup");
    assert.equal(screen.onRemove, undefined);
    assert.equal(h.gate.last("showPcList"), undefined);
    assert.equal(await h.store.load(), key, "nothing is converted or rewritten at boot");
  }
});

test("creating a key replaces a stored key in another format and continues to the PC list", async () => {
  const store = memoryStore({ key: OTHER_PLAIN_TEXT });
  const keyUi = { createKey: async () => { await store.save(PLAIN); return true; } };
  const again = app({ store, keyUi });
  await again.instance.start();
  await again.gate.last("showKeyScreen").onCreate();
  assert.equal(await store.load(), PLAIN);
  assert.ok(again.gate.calls.some(([name]) => name === "showPcList"));
});

// ---- Stay unlocked: the kept non-extractable key replaces the passphrase on refresh.
const KEPT = Object.freeze({ id: VIEWER_ID, publicRaw: new Uint8Array(32), privateKey: { type: "private" } });

test("unlocking a protected key keeps it, so a refresh needs no passphrase", async () => {
  const calls = [];
  const h = app({ key: PROTECTED, unlockCalls: calls });
  await h.instance.start();
  await h.gate.last("showKeyScreen").onUnlock("right");
  assert.deepEqual(h.store.log, [["saveUnlocked", VIEWER_ID]]);
  assert.ok(h.store.unlocked());
  // Refresh: a new app on the same store.
  const again = app({ store: h.store, unlockCalls: calls });
  await again.instance.start();
  assert.equal(again.gate.last("showKeyScreen"), undefined, "no passphrase screen");
  assert.equal(again.gate.last("showPcList").deviceId, VIEWER_ID);
  assert.deepEqual(calls, ["right"], "the key file is not unlocked again");
});

test("a wrong passphrase keeps nothing", async () => {
  const h = app({ key: PROTECTED });
  await h.instance.start();
  await assert.rejects(h.gate.last("showKeyScreen").onUnlock("wrong"), /Wrong passphrase/);
  assert.equal(h.store.unlocked(), null);
});

test("refresh on a PC page reconnects to that PC with the kept key and no input", async () => {
  const calls = [];
  const h = app({ key: PROTECTED, unlocked: KEPT, unlockCalls: calls, href: `https://relay.test/?pc=${PC_ID}`,
    pcs: [{ id: PC_ID, name: "Desk", public: PUBLIC, paired: 1, lastUsed: 5 }] });
  await h.instance.start();
  assert.deepEqual(calls, []);
  assert.equal(h.gate.last("showKeyScreen"), undefined);
  assert.equal(h.sessions.length, 1);
  assert.equal(h.sessions[0].pc, PC_ID);
  assert.equal(h.sessions[0].identity.privateKey, KEPT.privateKey);
  assert.equal(h.gate.last("showBusy"), "Connecting to Desk…");
});

test("refresh naming a PC that is no longer paired shows the PC list", async () => {
  const h = app({ key: PROTECTED, unlocked: KEPT, href: `https://relay.test/?pc=${PC_ID}` });
  await h.instance.start();
  assert.equal(h.sessions.length, 0);
  assert.ok(h.gate.last("showPcList"));
});

test("a kept key that belongs to another key file is deleted and the passphrase is asked", async () => {
  const other = Object.freeze({ ...KEPT, id: PC_ID });
  const h = app({ key: PROTECTED, unlocked: other });
  await h.instance.start();
  assert.equal(h.store.unlocked(), null);
  assert.deepEqual(h.store.log, [["clearUnlocked"]]);
  assert.equal(h.gate.last("showKeyScreen").mode, "unlock");
});

test("after Lock this browser, the next visit asks for the passphrase again", async () => {
  const h = app({ key: PROTECTED, unlocked: KEPT });
  await h.instance.start();
  await h.gate.last("showPcList").onLock();
  assert.equal(h.location.reloads, 1);
  const again = app({ store: h.store });
  await again.instance.start();
  assert.equal(again.gate.last("showKeyScreen").mode, "unlock");
});

// ---- Logging of cases that used to be swallowed (dk-app.js blog calls reach globalThis.BPLog).
async function withLog(body) {
  const lines = [], secrets = [], contexts = [];
  const previous = globalThis.BPLog;
  globalThis.BPLog = { log: (level, target, msg, fields) => lines.push({ level, target, msg, fields }),
    registerSecret: value => secrets.push(value), setContext: value => contexts.push(value) };
  try { await body({ lines, secrets, contexts }); } finally { globalThis.BPLog = previous; }
}

test("keep-unlocked failures are logged with their cause and do not stop the unlock", () => withLog(async ({ lines, secrets, contexts }) => {
  const store = memoryStore({ key: PROTECTED });
  store.saveUnlocked = async () => { throw new Error("quota exceeded"); };
  const h = app({ store });
  await h.instance.start();
  await h.gate.last("showKeyScreen").onUnlock("right");
  assert.ok(h.gate.last("showPcList"), "unlock still succeeds");
  const line = lines.find(item => item.msg === "could not keep the key unlocked");
  assert.equal(line.level, "warn");
  assert.match(line.fields.cause, /quota exceeded/);
  assert.deepEqual(secrets, ["right"], "the passphrase is registered so it can never be logged");
  assert.deepEqual(contexts.at(-1), { device: VIEWER_ID });
  assert.ok(!JSON.stringify(lines).includes('"right"'));
}));

test("a failing read or clear of the kept key is logged", () => withLog(async ({ lines }) => {
  const readFails = memoryStore({ key: PLAIN });
  readFails.loadUnlocked = async () => { throw new Error("idb closed"); };
  await app({ store: readFails }).instance.start();
  assert.ok(lines.some(item => item.msg === "could not read the kept unlocked key" && /idb closed/.test(item.fields.cause)));

  const other = Object.freeze({ id: "AAAA-AAAA-AAAA-AAAA", publicRaw: new Uint8Array(32), privateKey: { type: "private" } });
  const clearFails = memoryStore({ key: PLAIN, unlocked: other });
  clearFails.clearUnlocked = async () => { throw new Error("blocked"); };
  await app({ store: clearFails }).instance.start();
  assert.ok(lines.some(item => item.msg === "could not clear the stale unlocked key" && /blocked/.test(item.fields.cause)));
}));

test("a wrong passphrase is logged as a plain cause, without the passphrase", () => withLog(async ({ lines }) => {
  const h = app({ key: PROTECTED });
  await h.instance.start();
  await assert.rejects(h.gate.last("showKeyScreen").onUnlock("wrong-one"));
  const line = lines.find(item => item.msg === "key unlock failed");
  assert.equal(line.fields.cause, "wrong passphrase");
  assert.ok(!JSON.stringify(lines).includes("wrong-one"));
}));
