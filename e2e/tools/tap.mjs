// A recording tap between the apps and the relay, for the sealed-media proof (e2e/suites/e2ee.ps1).
//   node tap.mjs --listen <port> --target <relay port> --control <port> --out <dir>
// It listens where the relay is "public" (the host and the app both use this port), forwards every connection to the real
// relay on 127.0.0.1:<target>, and on the media sockets (/media-ws, /host-media-ws) records every binary message:
// direction, size, the 16-byte clear prefix as hex, never more. Paths are recorded without their query (tokens live there).
// Other sockets and plain HTTP are piped through untouched, except that the viewer's /ws is parsed so that an armed `caps`
// mode can rewrite its plain auth-hello. Control (loopback HTTP): /arm?mode=<m>&times=<n>, /disarm, /status.
//
// Modes, applied to the next <n> viewer media sockets, on the relay-to-viewer direction only (the recording keeps what the
// relay really sent; each change is listed under "injections"):
//   flip    one byte of the first sealed record is changed          (the app must name e2ee-open)
//   replay  the first sealed record is delivered twice               (e2ee-counter)
//   swap    the first two sealed records arrive in the other order   (e2ee-counter)
//   plain   the first sealed record is replaced by an unsealed BPV4  (e2ee-plain)
//   stale   open record and first sealed record of an earlier socket (an earlier session) replace the real ones (e2ee-open)
//   salt    first socket: flip; second socket: its open record is the first socket's (e2ee-open, then e2ee-salt)
//   fflip-up, fflip-down, fcut-up, fcut-down (file socket /file-ws, up = viewer to PC, down = PC to viewer): one byte of DATA chunk 1 changed; the last DATA chunk dropped before DONE
//   caps    the viewer's plain auth-hello is sent with its caps list emptied (not a media mode; applies to the next /ws hello)
import net from 'node:net';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

const args = Object.fromEntries(process.argv.slice(2).reduce((a, v, i, all) => (v.startsWith('--') ? [...a, [v.slice(2), all[i + 1]]] : a), []));
const listen = Number(args.listen), target = Number(args.target), control = Number(args.control);
fs.mkdirSync(args.out, { recursive: true });
const recFile = path.join(args.out, 'recording.jsonl');
const t0 = Date.now();
const rec = (o) => fs.appendFileSync(recFile, JSON.stringify({ t: Date.now() - t0, ...o }) + '\n');

const MEDIA = new Set(['/media-ws', '/host-media-ws']);
const FILE = new Set(['/file-ws', '/host-file-ws']);
const FILE_MODES = new Set(['fflip-up', 'fflip-down', 'fcut-up', 'fcut-down']);
let farm = null; // { mode, remaining } for the file socket attacks
const watches = []; // known files: { id, name, size, samples, names } scanned for in every file-socket message
const TYPE_NAME = { 1: 'offer', 2: 'accept', 3: 'data', 4: 'ack', 5: 'done', 6: 'cancel', 7: 'result', 8: 'request' };
// Sixteen-byte windows of a known file, spread over it and clear of the chunk borders of both modes.
function samplesOf(buf) {
  const out = [];
  for (let k = 0; k < 400 && out.length < 128; k++) {
    const o = 997 + k * 3121;
    if (o + 16 > buf.length) break;
    if (o % 65536 > 65500 || o % 65488 > 65450) continue;
    out.push(buf.subarray(o, o + 16));
  }
  return out;
}
const leaksIn = (payload) => {
  const leaks = [];
  for (const w of watches) {
    const hits = w.samples.filter((smp) => payload.includes(smp)).length;
    if (hits) leaks.push(`${w.id}:content x${hits}`);
    if (w.names.some((n) => payload.includes(n))) leaks.push(`${w.id}:name`);
  }
  return leaks;
};
let connSeq = 0;
let arm = null; // { mode, remaining, used, shared }
const injections = [];
const conns = []; // summaries
let store = null; // { open, rec2 } of the last clean viewer media socket

class Parser {
  constructor(onFrame) { this.buf = Buffer.alloc(0); this.onFrame = onFrame; }
  push(chunk) {
    this.buf = this.buf.length ? Buffer.concat([this.buf, chunk]) : chunk;
    for (;;) {
      const b = this.buf;
      if (b.length < 2) return;
      let len = b[1] & 0x7f, off = 2;
      if (len === 126) { if (b.length < 4) return; len = b.readUInt16BE(2); off = 4; }
      else if (len === 127) { if (b.length < 10) return; len = Number(b.readBigUInt64BE(2)); off = 10; }
      const masked = (b[1] & 0x80) !== 0;
      let mask = null;
      if (masked) { if (b.length < off + 4) return; mask = b.subarray(off, off + 4); off += 4; }
      if (b.length < off + len) return;
      let payload = Buffer.from(b.subarray(off, off + len));
      if (masked) for (let i = 0; i < payload.length; i++) payload[i] ^= mask[i & 3];
      const raw = Buffer.from(b.subarray(0, off + len));
      this.buf = b.subarray(off + len);
      this.onFrame({ raw, fin: (b[0] & 0x80) !== 0, rsv: b[0] & 0x70, opcode: b[0] & 0x0f, masked, payload });
    }
  }
}

function frame(opcode, payload, mask) {
  const n = payload.length;
  const head = n < 126 ? Buffer.from([0x80 | opcode, (mask ? 0x80 : 0) | n])
    : n < 65536 ? Buffer.from([0x80 | opcode, (mask ? 0x80 : 0) | 126, n >> 8, n & 255])
      : (() => { const h = Buffer.alloc(10); h[0] = 0x80 | opcode; h[1] = (mask ? 0x80 : 0) | 127; h.writeBigUInt64BE(BigInt(n), 2); return h; })();
  if (!mask) return Buffer.concat([head, payload]);
  const key = crypto.randomBytes(4);
  const body = Buffer.from(payload);
  for (let i = 0; i < body.length; i++) body[i] ^= key[i & 3];
  return Buffer.concat([head, key, body]);
}

const hex = (b, n) => b.subarray(0, Math.min(n, b.length)).toString('hex');
const isPlainMagic = (b, at) => b.length >= at + 4 && ['BPV4', 'BPA1'].includes(b.subarray(at, at + 4).toString('latin1'));

const server = net.createServer((client) => {
  const id = ++connSeq;
  const up = net.connect(target, '127.0.0.1');
  const sum = { conn: id, path: '', kind: 'other', c2sBinary: 0, s2cBinary: 0, c2sText: {}, s2cText: {}, closedBy: null, attack: null, injectedAt: null, s2cAfterInject: 0, closedAfterInject: false };
  conns.push(sum);
  let reqHead = Buffer.alloc(0), resHead = Buffer.alloc(0), frames = false;
  let c2sParser = null, s2cParser = null;
  const att = { mode: null, n: 0, held: null, stale: null, pendingOpen: null };
  const finish = (by) => {
    if (sum.closedBy) return;
    sum.closedBy = by;
    sum.closedAfterInject = sum.injectedAt !== null;
    if (sum.kind === 'media' || sum.kind === 'file') rec({ ev: 'close', conn: id, path: sum.path, by, c2sBinary: sum.c2sBinary, s2cBinary: sum.s2cBinary, c2sText: sum.c2sText, s2cText: sum.s2cText, afterInject: sum.closedAfterInject, s2cAfterInject: sum.s2cAfterInject });
    client.destroy(); up.destroy();
  };
  client.on('close', () => finish('client')); up.on('close', () => finish('relay'));
  client.on('error', () => {}); up.on('error', () => {});

  const toUp = (buf) => up.write(buf);
  const toClient = (buf) => client.write(buf);
  const inject = (mode, idx, note) => {
    sum.injectedAt = idx; injections.push({ mode, conn: id, idx, note });
    rec({ ev: 'inject', conn: id, mode, idx, note });
  };
  const note = (m, key) => { m[key] = (m[key] || 0) + 1; };
  const textType = (p) => { try { const j = JSON.parse(p.toString('utf8')); return typeof j.type === 'string' ? j.type.slice(0, 40) : '?'; } catch { return '?'; } };

  const hold = { c2s: null, s2c: null };
  const pieces = { c2s: [], s2c: [] };
  // A browser may send one message in several frames: they are joined, so the whole message is recorded and scanned.
  function joined(dir, f) {
    if (f.opcode > 2 || (f.fin && !pieces[dir].length)) return f;
    pieces[dir].push(f);
    if (!f.fin) return null;
    const all = pieces[dir]; pieces[dir] = [];
    return { ...all[0], fin: true, raw: Buffer.concat(all.map((p) => p.raw)), payload: Buffer.concat(all.map((p) => p.payload)) };
  }
  // A file-socket message: recorded (header fields, never content), scanned for the known files, and changed when a file mode is armed.
  function onFileFrame(dir, part, out, mask) {
    const f = joined(dir, part);
    if (!f) return;
    if (f.opcode !== 2) return out(f.raw);
    const idx = dir === 'c2s' ? ++sum.c2sBinary : ++sum.s2cBinary;
    const b = f.payload;
    const type = b.length >= 5 ? b[4] : 0;
    const row = { ev: 'fmsg', conn: id, path: sum.path, dir, idx, len: b.length, hdr: hex(b, 16), type: TYPE_NAME[type] || String(type), tid: b.length >= 12 ? b.readUInt32LE(8) : 0, seq: b.length >= 16 ? b.readUInt32LE(12) : 0, leaks: leaksIn(b), frag: !f.fin, rsv: f.rsv };
    if (type === 5) row.doneZero = b.length > 16 && b.subarray(16).every((x) => x === 0);
    if (type === 5) row.doneLen = b.length - 16;
    if (type === 1) { try { const j = JSON.parse(b.subarray(16).toString('utf8')); row.offer = { name: j.name, size: j.size, mime: j.mime, mtimeMs: j.mtimeMs, purpose: j.purpose, drop: j.drop === undefined ? undefined : 'present' }; } catch { row.offer = 'unparsable'; } }
    if (type === 6 || type === 7) row.text = b.subarray(16).toString('utf8').slice(0, 300);
    rec(row);
    const dirOk = farm && farm.remaining > 0 && farm.mode.endsWith(dir === 'c2s' ? '-up' : '-down');
    if (!dirOk) { if (hold[dir]) { out(hold[dir]); hold[dir] = null; } return out(f.raw); }
    const kind = farm.mode.startsWith('fflip') ? 'flip' : 'cut';
    if (kind === 'flip') {
      if (type === 3 && row.seq === 1 && b.length > 60) {
        const p = Buffer.from(b); p[40] ^= 0x01; farm.remaining--;
        inject(farm.mode, row.seq, 'one byte of DATA chunk 1'); return out(frame(2, p, mask));
      }
      return out(f.raw);
    }
    // cut: every DATA is held back one message; the last one is dropped when DONE follows it.
    if (type === 3) { if (hold[dir]) out(hold[dir]); hold[dir] = f.raw; return; }
    if (type === 5 && hold[dir]) { hold[dir] = null; farm.remaining--; inject(farm.mode, row.seq, 'last DATA chunk dropped, DONE forwarded'); return out(f.raw); }
    if (hold[dir]) { out(hold[dir]); hold[dir] = null; }
    return out(f.raw);
  }

  function onClientFrame(f) {
    if (sum.kind === 'file') return onFileFrame('c2s', f, toUp, true);
    if (sum.kind === 'media') {
      if (f.opcode === 2) {
        sum.c2sBinary++;
        rec({ ev: 'msg', conn: id, path: sum.path, dir: 'c2s', idx: sum.c2sBinary, len: f.payload.length, hdr: hex(f.payload, 16), m16: isPlainMagic(f.payload, 16), frag: !f.fin, rsv: f.rsv });
      } else if (f.opcode === 1) note(sum.c2sText, textType(f.payload));
      else if (f.opcode === 8) rec({ ev: 'ws-close', conn: id, dir: 'c2s' });
    } else if (f.opcode === 1 && arm && arm.mode === 'caps' && arm.remaining > 0) {
      let j = null; try { j = JSON.parse(f.payload.toString('utf8')); } catch { /* not JSON */ }
      if (j && j.type === 'auth-hello' && Array.isArray(j.caps)) {
        arm.remaining--; const before = j.caps.length; j.caps = [];
        inject('caps', 0, `auth-hello caps ${before} -> 0`);
        return toUp(frame(1, Buffer.from(JSON.stringify(j)), true));
      }
    }
    toUp(f.raw);
  }

  function onRelayFrame(f) {
    if (sum.kind === 'file') return onFileFrame('s2c', f, toClient, false);
    if (sum.kind !== 'media') return toClient(f.raw);
    if (f.opcode === 1) { note(sum.s2cText, textType(f.payload)); return toClient(f.raw); }
    if (f.opcode !== 2) return toClient(f.raw);
    const idx = ++sum.s2cBinary;
    rec({ ev: 'msg', conn: id, path: sum.path, dir: 's2c', idx, len: f.payload.length, hdr: hex(f.payload, 16), m16: isPlainMagic(f.payload, 16), frag: !f.fin, rsv: f.rsv });
    if (sum.injectedAt !== null) sum.s2cAfterInject++;
    if (sum.path !== '/media-ws') return toClient(f.raw);
    if (!att.mode) {
      if (idx === 1) att.pendingOpen = f.raw;
      if (idx === 2 && att.pendingOpen) store = { open: att.pendingOpen, rec2: f.raw };
      return toClient(f.raw);
    }
    const sealed = f.payload.length > 64;
    switch (att.mode) {
      case 'flip': {
        if (idx === 2 && sealed) { const p = Buffer.from(f.payload); p[40] ^= 0x01; inject('flip', idx, 'one ciphertext byte'); return toClient(frame(2, p, false)); }
        return toClient(f.raw);
      }
      case 'salt1': {
        if (idx === 1) arm.shared.open = f.raw;
        if (idx === 2 && sealed) { const p = Buffer.from(f.payload); p[40] ^= 0x01; inject('salt', idx, 'conn 1: one ciphertext byte'); return toClient(frame(2, p, false)); }
        return toClient(f.raw);
      }
      case 'salt2': {
        if (idx === 1) { inject('salt', idx, 'conn 2: open record of the first socket'); return toClient(arm.shared.open); }
        return toClient(f.raw);
      }
      case 'replay': {
        toClient(f.raw);
        if (idx === 2 && sealed) { inject('replay', idx, 'record delivered twice'); toClient(f.raw); }
        return;
      }
      case 'swap': {
        // The first two sealed VIDEO records (type 1 in the clear prefix) exchange places; audio records pass (with sound on the
        // second and third record of a socket can be of different types, whose counters are separate).
        const video = f.payload.length > 4 && f.payload[4] === 1;
        if (sealed && video && !att.held && !att.swapped && idx >= 2) { att.held = f.raw; att.heldIdx = idx; return; }
        if (sealed && video && att.held) { toClient(f.raw); toClient(att.held); att.held = null; att.swapped = true; inject('swap', idx, 'video records ' + att.heldIdx + ' and ' + idx + ' exchanged'); return; }
        return toClient(f.raw);
      }
      case 'plain': {
        if (idx === 2 && sealed) {
          const fake = Buffer.concat([Buffer.from('BPV4', 'latin1'), Buffer.alloc(24), Buffer.alloc(64, 0x55)]);
          inject('plain', idx, 'unsealed BPV4 message in place of a record');
          return toClient(frame(2, fake, false));
        }
        return toClient(f.raw);
      }
      case 'stale': {
        if (idx === 1 && att.stale) { return toClient(att.stale.open); }
        if (idx === 2 && att.stale) { inject('stale', idx, 'open and first record of an earlier socket'); return toClient(att.stale.rec2); }
        return toClient(f.raw);
      }
      default: return toClient(f.raw);
    }
  }

  const onHead = (buf) => {
    reqHead = Buffer.concat([reqHead, buf]);
    const end = reqHead.indexOf('\r\n\r\n');
    if (end < 0) return;
    const text = reqHead.subarray(0, end).toString('latin1');
    const target_ = (text.split(' ')[1] || '').split('?')[0];
    sum.path = target_;
    const upgrade = /^upgrade:\s*websocket/im.test(text);
    sum.kind = upgrade && MEDIA.has(target_) ? 'media' : upgrade && FILE.has(target_) ? 'file' : upgrade && target_ === '/ws' ? 'ctl' : 'other';
    if (sum.kind === 'media' || sum.kind === 'file') {
      rec({ ev: 'open', conn: id, path: target_ });
      if (target_ === '/media-ws' && arm && arm.remaining > 0 && arm.mode !== 'caps') {
        arm.remaining--; arm.used++;
        att.mode = arm.mode === 'salt' ? (arm.used === 1 ? 'salt1' : 'salt2') : arm.mode;
        if (att.mode === 'stale') {
          if (!store || !store.open) { att.mode = null; rec({ ev: 'stale-missing', conn: id }); } else att.stale = store;
        }
        sum.attack = att.mode;
      }
    }
    const rest = reqHead.subarray(end + 4);
    toUp(reqHead.subarray(0, end + 4));
    frames = sum.kind === 'media' || sum.kind === 'ctl' || sum.kind === 'file';
    reqHead = null;
    if (frames) { c2sParser = new Parser(onClientFrame); if (rest.length) c2sParser.push(rest); }
    else if (rest.length) toUp(rest);
    client.removeListener('data', onHead);
    client.on('data', (d) => (frames ? c2sParser.push(d) : toUp(d)));
  };
  client.on('data', onHead);

  let resDone = false;
  up.on('data', (d) => {
    if (resDone) return frames && (sum.kind === 'media' || sum.kind === 'file') ? s2cParser.push(d) : toClient(d);
    resHead = Buffer.concat([resHead, d]);
    const end = resHead.indexOf('\r\n\r\n');
    if (end < 0) return;
    resDone = true;
    const head = resHead.subarray(0, end + 4), rest = resHead.subarray(end + 4);
    toClient(head);
    const upgraded = /^HTTP\/1\.1 101/.test(head.toString('latin1'));
    if (!upgraded) frames = false;
    if (frames && (sum.kind === 'media' || sum.kind === 'file')) { s2cParser = new Parser(onRelayFrame); if (rest.length) s2cParser.push(rest); }
    else if (rest.length) toClient(rest);
  });
});
server.listen(listen, '127.0.0.1');

http.createServer((req, res) => {
  const u = new URL(req.url, 'http://x');
  const send = (o) => { res.setHeader('content-type', 'application/json'); res.end(JSON.stringify(o)); };
  if (u.pathname === '/watch') {
    const file = fs.readFileSync(u.searchParams.get('path'));
    const name = u.searchParams.get('name');
    const w = { id: u.searchParams.get('id'), name, size: file.length, samples: samplesOf(file), names: [Buffer.from(name, 'utf8'), Buffer.from(name, 'utf16le')] };
    watches.push(w);
    return send({ id: w.id, size: w.size, samples: w.samples.length });
  }
  if (u.pathname === '/arm') {
    const mode = u.searchParams.get('mode'); const times = Number(u.searchParams.get('times') || 1);
    if (FILE_MODES.has(mode)) { farm = { mode, remaining: times }; rec({ ev: 'arm', mode, times }); return send({ armed: mode, times }); }
    arm = { mode, remaining: mode === 'salt' ? 2 : times, used: 0, shared: {} };
    rec({ ev: 'arm', mode, times: arm.remaining });
    return send({ armed: mode, times: arm.remaining });
  }
  if (u.pathname === '/disarm') { arm = null; farm = null; return send({ armed: null }); }
  if (u.pathname === '/status') return send({ arm: arm && { mode: arm.mode, remaining: arm.remaining }, farm, watches: watches.map((w) => w.id), injections, conns, storeReady: !!(store && store.open) });
  res.statusCode = 404; res.end('{}');
}).listen(control, '127.0.0.1');
