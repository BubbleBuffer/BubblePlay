// Cost of sealing WSS media end to end with WebCrypto AES-256-GCM: what the browser viewer would
// add per video frame and per audio packet. Runs in Chromium (bench.html) and in Node
// (`node tools/e2ee-bench/bench.mjs`). Measures only; nothing here is protocol code.
//
// Two numbers per case:
// - throughput: back-to-back decrypts of one size, mean microseconds per call;
// - paced: frames arrive on a timer at 30 or 60 fps (a keyframe every 2 s, audio packets every
//   20 ms in between) and each is decrypted with `await crypto.subtle.decrypt` in strict order,
//   the way a receive loop would. Latency is from the frame's arrival tick to the resolved
//   promise, so it includes the promise hop and any queueing behind the previous frame.

const subtle = globalThis.crypto.subtle;

const HEADER = 28;
const KIB = 1024;

export const SIZES = [
  { name: "audio opus 20 ms", bytes: 240 },
  { name: "file chunk", bytes: 64 * KIB },
  { name: "delta 1080p60 (24 Mbps avg)", bytes: 50 * KIB },
  { name: "delta 1080p30 (24 Mbps avg)", bytes: 100 * KIB },
  { name: "keyframe 1080p", bytes: 400 * KIB },
  { name: "keyframe large", bytes: 1024 * KIB },
];

export const PACED = [
  { name: "1080p30", fps: 30, delta: 100 * KIB, key: 400 * KIB },
  { name: "1080p60", fps: 60, delta: 50 * KIB, key: 400 * KIB },
];

function nonce(counter) {
  const n = new Uint8Array(12);
  new DataView(n.buffer).setBigUint64(4, BigInt(counter));
  return n;
}

async function key() {
  return subtle.importKey("raw", globalThis.crypto.getRandomValues(new Uint8Array(32)), "AES-GCM", false, ["encrypt", "decrypt"]);
}

async function sealed(k, bytes, counter) {
  const aad = new Uint8Array(HEADER);
  const plain = new Uint8Array(bytes);
  for (let i = 0; i < plain.length; i += 65536) globalThis.crypto.getRandomValues(plain.subarray(i, Math.min(i + 65536, plain.length)));
  const ct = new Uint8Array(await subtle.encrypt({ name: "AES-GCM", iv: nonce(counter), additionalData: aad, tagLength: 128 }, k, plain));
  return { aad, ct, counter };
}

function pct(sorted, p) {
  return sorted[Math.min(sorted.length - 1, Math.floor((p / 100) * sorted.length))];
}

function summary(samples) {
  const s = [...samples].sort((a, b) => a - b);
  const mean = s.reduce((a, b) => a + b, 0) / s.length;
  return { n: s.length, mean, p50: pct(s, 50), p95: pct(s, 95), p99: pct(s, 99), max: s[s.length - 1] };
}

export async function throughput({ iterations = 200 } = {}) {
  const k = await key();
  const rows = [];
  for (const size of SIZES) {
    const frames = [];
    for (let i = 0; i < 8; i++) frames.push(await sealed(k, size.bytes, i));
    for (let i = 0; i < 20; i++) await open(k, frames[i % frames.length]);
    const samples = [];
    for (let i = 0; i < iterations; i++) {
      const f = frames[i % frames.length];
      const t = performance.now();
      await open(k, f);
      samples.push((performance.now() - t) * 1000);
    }
    const s = summary(samples);
    rows.push({ case: size.name, bytes: size.bytes, meanUs: s.mean, p95Us: s.p95, mbPerS: size.bytes / s.mean });
  }
  return rows;
}

async function open(k, f) {
  return subtle.decrypt({ name: "AES-GCM", iv: nonce(f.counter), additionalData: f.aad, tagLength: 128 }, k, f.ct);
}

export async function paced({ seconds = 10 } = {}) {
  const k = await key();
  const out = [];
  for (const run of PACED) {
    const delta = [];
    const keyf = [];
    for (let i = 0; i < 6; i++) delta.push(await sealed(k, run.delta, i));
    for (let i = 0; i < 2; i++) keyf.push(await sealed(k, run.key, 100 + i));
    const audio = await sealed(k, 240, 200);
    const video = [];
    const audioLat = [];
    const keyLat = [];
    // A strictly ordered receive chain, as a WebSocket onmessage handler that awaits decrypt
    // before handing each frame to the decoder would be.
    let chain = Promise.resolve();
    const frames = Math.round(seconds * run.fps);
    const start = performance.now() + 50;
    const ticks = [];
    for (let i = 0; i < frames; i++) ticks.push({ at: start + (i * 1000) / run.fps, kind: i % (run.fps * 2) === 0 ? "key" : "delta", i });
    for (let t = 0; t < seconds * 1000; t += 20) ticks.push({ at: start + t + 7, kind: "audio" });
    ticks.sort((a, b) => a.at - b.at);
    for (const tick of ticks) {
      const wait = tick.at - performance.now();
      if (wait > 1) await new Promise((r) => setTimeout(r, wait));
      const arrived = performance.now();
      const f = tick.kind === "key" ? keyf[tick.i % 2] : tick.kind === "delta" ? delta[tick.i % 6] : audio;
      chain = chain.then(async () => {
        await open(k, f);
        const us = (performance.now() - arrived) * 1000;
        (tick.kind === "audio" ? audioLat : tick.kind === "key" ? keyLat : video).push(us);
      });
    }
    await chain;
    out.push({ case: run.name, video: summary([...video, ...keyLat]), keyframes: summary(keyLat), audio: summary(audioLat) });
  }
  return out;
}

export async function all(opts = {}) {
  return { agent: globalThis.navigator?.userAgent ?? `node ${globalThis.process?.version}`, throughput: await throughput(opts), paced: await paced(opts) };
}

export function format(r) {
  const f = (x) => x.toFixed(1);
  const lines = [`agent: ${r.agent}`, "", "throughput (await decrypt, back to back)", "case | bytes | mean us | p95 us | MB/s"];
  for (const t of r.throughput) lines.push(`${t.case} | ${t.bytes} | ${f(t.meanUs)} | ${f(t.p95Us)} | ${f(t.mbPerS)}`);
  lines.push("", "paced receive chain, arrival to decrypted (us)", "case | stream | n | p50 | p95 | p99 | max");
  for (const p of r.paced) {
    for (const k of ["video", "keyframes", "audio"]) {
      const s = p[k];
      lines.push(`${p.case} | ${k} | ${s.n} | ${f(s.p50)} | ${f(s.p95)} | ${f(s.p99)} | ${f(s.max)}`);
    }
  }
  return lines.join("\n");
}

if (globalThis.process?.argv?.[1]?.endsWith("bench.mjs")) {
  const seconds = Number(process.argv[2] ?? 10);
  console.log(format(await all({ seconds })));
}
