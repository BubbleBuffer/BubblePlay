// Checks the relay recording of the sealed-media proof (tap.mjs: recording.jsonl).
//   node check-recording.mjs <recording.jsonl> [--min <n>]
// Rules, per socket and direction, over every binary message the relay carried on /host-media-ws and /media-ws:
//  - the first binary message is the 80-byte open record (prefix 16, salt 32, tag 32; --open-len): BPE1, type 0, counter 0;
//  - every later one from the PC is a BPE1 record of type 1 (video) or 2 (audio) with a length for a sealed BPV4/BPA1
//    message (prefix 16 + header 28 + tag 16), and its counter is strictly greater than the one before of the same type;
//  - nothing is fragmented or compressed, and no message starts with BPV4 or BPA1 or has one at byte 16.
// The viewer's binary messages (there are normally none: ack, keyframe and ping are text) only have to be free of BPV4/BPA1.
// The recording keeps what the relay really carried, so the attacks of the other cases (listed as "inject") do not show here.
// File sockets (/file-ws, /host-file-ws), when the recording has them: no message contains a 16-byte run of a watched file, its name
// (UTF-8 or UTF-16) or, in an OFFER, its size; every OFFER carries the placeholders (name "file", size 0, empty mime, mtime 0, purpose
// "save"); every DONE is 32 zero bytes; nothing is fragmented. --min-data <n> wants that many DATA messages in each direction.
// Prints a summary (counts, first prefix as hex; never content) and exits 1 on a violation or when a direction has fewer than --min messages.
import fs from 'node:fs';
const file = process.argv[2];
const min = Number(process.argv[process.argv.indexOf('--min') + 1] || 0);
const rows = fs.readFileSync(file, 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l));
const msgs = rows.filter((r) => r.ev === 'msg');
const bad = [];
const arg = (name, dflt) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : dflt);
// The length of the open record: 80 (prefix 16 + salt 32 + HMAC tag 32; it was 48 before the tag).
const OPEN_LEN = Number(arg('--open-len', 80));
// --expect-plain: the other way round, for a pair without sealing (an old host or app): the PC's media socket must carry BPV4 and BPA1
// messages in the clear and no BPE1 record; --min is the least number of BPV4 messages, --audio-min the least number of BPA1 ones.
if (process.argv.includes('--expect-plain')) {
  const out = { bpv4: 0, bpa1: 0, bpe1: 0, other: 0 };
  for (const m of msgs.filter((x) => x.path === '/host-media-ws' && x.dir === 'c2s')) {
    const magic = Buffer.from(m.hdr, 'hex').subarray(0, 4).toString('latin1');
    if (magic === 'BPV4') out.bpv4++; else if (magic === 'BPA1') out.bpa1++; else if (magic === 'BPE1') out.bpe1++; else out.other++;
  }
  console.log(JSON.stringify(out));
  if (out.bpe1) bad.push(out.bpe1 + ' sealed records on a pair that should not seal');
  if (out.bpv4 < Number(arg('--min', 1))) bad.push('only ' + out.bpv4 + ' BPV4 messages');
  if (out.bpa1 < Number(arg('--audio-min', 0))) bad.push('only ' + out.bpa1 + ' BPA1 messages');
  if (bad.length) { console.error('VIOLATIONS:\n' + bad.join('\n')); process.exit(1); }
  console.log('OK (plain): ' + out.bpv4 + ' BPV4 and ' + out.bpa1 + ' BPA1 messages in the clear, no sealed record');
  process.exit(0);
}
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
  const audioSizes = {};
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
      if (type !== 0 || counter !== 0 || m.len !== OPEN_LEN) bad.push(`${where}: the first message is not the ${OPEN_LEN}-byte open record (type ${type}, counter ${counter}, ${m.len} bytes)`);
      kinds.open++; return;
    }
    if (type !== 1 && type !== 2) { bad.push(`${where}: record type ${type}`); return; }
    if (m.len < 16 + 28 + 16) bad.push(`${where}: ${m.len} bytes is too short for a sealed message`);
    if (counter <= last[type]) bad.push(`${where}: counter ${counter} after ${last[type]} (type ${type})`);
    last[type] = counter;
    kinds[type === 1 ? 'video' : 'audio']++;
    if (type === 2) audioSizes[m.len] = (audioSizes[m.len] || 0) + 1;
  });
  summary.sockets.push({ conn: Number(conn), path: p, dir: name, messages: list.length, ...kinds, firstPrefix: list[0].hdr, lastCounter: { video: last[1], audio: last[2] }, audioSizes });
}
summary.totals = totals;
const fmsgs = rows.filter((r) => r.ev === 'fmsg');
const files = { messages: fmsgs.length, data: { c2s: 0, s2c: 0 }, offers: 0, dones: 0, types: {}, results: [] };
for (const m of fmsgs) {
  const where = `file conn ${m.conn} ${m.path} ${m.dir} #${m.idx} (${m.type})`;
  files.types[m.type] = (files.types[m.type] || 0) + 1;
  if (m.frag || m.rsv) bad.push(`${where}: fragmented or compressed`);
  if (Buffer.from(m.hdr, 'hex').subarray(0, 4).toString('latin1') !== 'BPF1') bad.push(`${where}: not a BPF1 message`);
  if (m.leaks.length) bad.push(`${where}: carries ${m.leaks.join(', ')}`);
  if (m.type === 'data') { files.data[m.dir]++; if (m.len > 16 + 65536) bad.push(`${where}: ${m.len} bytes is over the data limit`); }
  if (m.type === 'offer') {
    files.offers++;
    const o = m.offer;
    if (!o || o === 'unparsable' || o.name !== 'file' || o.size !== 0 || o.mime !== '' || o.mtimeMs !== 0 || o.purpose !== 'save' || o.drop) bad.push(`${where}: the OFFER is not the placeholders: ${JSON.stringify(o)}`);
  }
  if (m.type === 'done') { files.dones++; if (!m.doneZero || m.doneLen !== 32) bad.push(`${where}: DONE is not 32 zero bytes`); }
  if (m.type === 'result' || m.type === 'cancel') files.results.push(`${m.path} ${m.dir} ${m.type} ${m.text}`);
}
summary.files = files;
const minData = Number(process.argv.includes('--min-data') ? process.argv[process.argv.indexOf('--min-data') + 1] : 0);
if (minData && (files.data.c2s < minData || files.data.s2c < minData)) bad.push(`file DATA messages: ${files.data.c2s} client to relay, ${files.data.s2c} relay to client (need ${minData} each)`);
const audioTotal = summary.sockets.filter((x) => x.dir === 'pc>relay').reduce((n, x) => n + x.audio, 0);
const audioSizes = {};
for (const x of summary.sockets.filter((y) => y.dir === 'pc>relay')) for (const [len, n] of Object.entries(x.audioSizes)) audioSizes[len] = (audioSizes[len] || 0) + n;
summary.audio = { records: audioTotal, sizes: audioSizes };
if (audioTotal < Number(arg('--audio-min', 0))) bad.push('only ' + audioTotal + ' sealed audio records (need ' + arg('--audio-min', 0) + ')');
// --audio-constant: Opus runs at a constant rate when the media is sealed, so every audio record has one size (the sizes seen are in the summary).
if (process.argv.includes('--audio-constant') && Object.keys(audioSizes).length > 1) bad.push('audio record sizes are not constant: ' + JSON.stringify(audioSizes));
for (const name of ['pc>relay', 'relay>viewer']) if (totals[name] < min) bad.push(`only ${totals[name]} binary messages ${name} (need ${min})`);
console.log(JSON.stringify(summary, null, 1));
if (bad.length) { console.error('VIOLATIONS:\n' + bad.join('\n')); process.exit(1); }
console.log(`OK (${files.messages} file-socket messages, ${files.data.c2s + files.data.s2c} DATA, none leaking): `);
console.log(`OK: ${totals['pc>relay']} messages pc>relay, ${totals['relay>viewer']} relay>viewer, ${totals['viewer>relay']} viewer>relay, ${totals['relay>pc']} relay>pc; none cleartext`);
