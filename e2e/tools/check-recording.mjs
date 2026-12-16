// Checks the relay recording of the sealed-media proof (tap.mjs: recording.jsonl).
//   node check-recording.mjs <recording.jsonl> [--min <n>]
// Rules, per socket and direction, over every binary message the relay carried on /host-media-ws and /media-ws:
//  - the first binary message is the 48-byte open record: BPE1, type 0, counter 0;
//  - every later one from the PC is a BPE1 record of type 1 (video) or 2 (audio) with a length for a sealed BPV4/BPA1
//    message (prefix 16 + header 28 + tag 16), and its counter is strictly greater than the one before of the same type;
//  - nothing is fragmented or compressed, and no message starts with BPV4 or BPA1 or has one at byte 16.
// The viewer's binary messages (there are normally none: ack, keyframe and ping are text) only have to be free of BPV4/BPA1.
// The recording keeps what the relay really carried, so the attacks of the other cases (listed as "inject") do not show here.
// Prints a summary (counts, first prefix as hex; never content) and exits 1 on a violation or when a direction has fewer than --min messages.
import fs from 'node:fs';
const file = process.argv[2];
const min = Number(process.argv[process.argv.indexOf('--min') + 1] || 0);
const rows = fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
const msgs = rows.filter((r) => r.ev === 'msg');
const bad = [];
const socks = new Map();
for (const m of msgs) {
  const k = `${m.conn} ${m.path} ${m.dir}`;
  if (!socks.has(k)) socks.set(k, []);
  socks.get(k).push(m);
}
const summary = { sockets: [], injections: rows.filter((r) => r.ev === 'inject').map((r) => `${r.mode}@${r.idx}`), violations: bad };
const totals = { 'pc>relay': 0, 'relay>viewer': 0, 'viewer>relay': 0, 'relay>pc': 0 };
for (const [k, list] of socks) {
  const [conn, p, dir] = k.split(' ');
  const pcToViewer = (p === '/host-media-ws' && dir === 'c2s') || (p === '/media-ws' && dir === 's2c');
  const name = p === '/host-media-ws' ? (dir === 'c2s' ? 'pc>relay' : 'relay>pc') : (dir === 's2c' ? 'relay>viewer' : 'viewer>relay');
  totals[name] += list.length;
  const last = { 1: -1, 2: -1 };
  const kinds = { open: 0, video: 0, audio: 0 };
  list.forEach((m, i) => {
    const where = `conn ${conn} ${name} #${m.idx}`;
    const magic = Buffer.from(m.hdr, 'hex').subarray(0, 4).toString('latin1');
    if (m.frag || m.rsv) bad.push(`${where}: fragmented or compressed`);
    if (m.m16) bad.push(`${where}: BPV4/BPA1 at byte 16`);
    if (magic === 'BPV4' || magic === 'BPA1') { bad.push(`${where}: cleartext ${magic} header`); return; }
    if (!pcToViewer) { if (magic === 'BPE1') bad.push(`${where}: a record travelling toward the PC`); return; }
    if (magic !== 'BPE1') { bad.push(`${where}: first bytes ${m.hdr.slice(0, 8)} are not BPE1`); return; }
    const hdr = Buffer.from(m.hdr, 'hex');
    const type = hdr[4], counter = Number(hdr.readBigUInt64BE(8));
    if (hdr[5] || hdr[6] || hdr[7]) bad.push(`${where}: prefix bytes 5-7 are not zero`);
    if (i === 0) {
      if (type !== 0 || counter !== 0 || m.len !== 48) bad.push(`${where}: the first message is not the 48-byte open record (type ${type}, counter ${counter}, ${m.len} bytes)`);
      kinds.open++; return;
    }
    if (type !== 1 && type !== 2) { bad.push(`${where}: record type ${type}`); return; }
    if (m.len < 16 + 28 + 16) bad.push(`${where}: ${m.len} bytes is too short for a sealed message`);
    if (counter <= last[type]) bad.push(`${where}: counter ${counter} after ${last[type]} (type ${type})`);
    last[type] = counter;
    kinds[type === 1 ? 'video' : 'audio']++;
  });
  summary.sockets.push({ conn: Number(conn), path: p, dir: name, messages: list.length, ...kinds, firstPrefix: list[0].hdr, lastCounter: { video: last[1], audio: last[2] } });
}
summary.totals = totals;
for (const name of ['pc>relay', 'relay>viewer']) if (totals[name] < min) bad.push(`only ${totals[name]} binary messages ${name} (need ${min})`);
console.log(JSON.stringify(summary, null, 1));
if (bad.length) { console.error('VIOLATIONS:\n' + bad.join('\n')); process.exit(1); }
console.log(`OK: ${totals['pc>relay']} messages pc>relay, ${totals['relay>viewer']} relay>viewer, ${totals['viewer>relay']} viewer>relay, ${totals['relay>pc']} relay>pc; none cleartext`);
