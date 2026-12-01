// Live acceptance matrix: a headless Chromium viewer against a real host and relay (see docs/development.md,
// "Live acceptance lab"). Needs playwright-core (install it outside the repo and set NODE_PATH or run from a
// folder that has it). Usage: node matrix.mjs [test ...]   with tests from: upload download large cancel negative ui keys gate
//
// Environment (placeholders, no defaults for machines):
//   BP_LAB_ORIGIN   relay origin as the viewer and the host both see it (default http://127.0.0.1:18480)
//   BP_LAB_VM_SSH   ssh alias of the Windows test VM (runs PowerShell, desktop user)
//   BP_LAB_SSH      ssh client (default ssh)
//   BP_LAB_IDS      JSON with { pc, viewer } identities from identities.mjs
//   BP_LAB_OUT      scratch directory for generated files and results
//   BP_LAB_CHROME   Playwright channel or executable (default channel "chrome")
//   BP_LAB_LARGE_MIB size of the large file in MiB (default 1536)
import { createHash, randomBytes } from "node:crypto";
import { spawnSync } from "node:child_process";
import { createReadStream, createWriteStream, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
// playwright-core lives outside the repo: BP_LAB_PLAYWRIGHT is a file URL or package path to its entry point.
const { chromium } = await import(process.env.BP_LAB_PLAYWRIGHT || "playwright-core");

const ORIGIN = process.env.BP_LAB_ORIGIN || "http://127.0.0.1:18480";
const VM = process.env.BP_LAB_VM_SSH;
const SSH = process.env.BP_LAB_SSH || "ssh";
const OUT = process.env.BP_LAB_OUT || "./live-acceptance-out";
const IDS = JSON.parse(readFileSync(process.env.BP_LAB_IDS || join(OUT, "lab-ids.json"), "utf8"));
const LARGE_MIB = Number(process.env.BP_LAB_LARGE_MIB || 1536);
const RECEIVED = "C:\\bp-lab\\received";
const DROPDEST = "C:\\bp-lab\\dropdest"; // folder of the Explorer window native drops land in (vm/drop-target.ps1)
const DOCKER = process.env.BP_LAB_DOCKER_SSH; // only the gate test needs it (it controls the ntfy stub)
if (!VM) throw new Error("set BP_LAB_VM_SSH to the ssh alias of the Windows test VM");
mkdirSync(OUT, { recursive: true });

const results = [];
const consoleLog = [];
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const sha256 = buffer => createHash("sha256").update(buffer).digest("hex");

function vm(command, { allowFail = false } = {}) {
  const run = spawnSync(SSH, ["-o", "BatchMode=yes", VM, command], { encoding: "utf8", maxBuffer: 64 << 20 });
  if (run.status !== 0 && !allowFail) throw new Error(`vm command failed (${run.status}): ${command}\n${run.stderr}`);
  return (run.stdout || "").trim();
}

function receivedHashes(dir = RECEIVED) {
  const text = vm(`Get-ChildItem '${dir}' -File -Force | ForEach-Object { '{0} {1} {2}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Length, $_.Name }`);
  return text ? text.split(/\r?\n/).map(line => { const [hash, size, ...name] = line.split(" "); return { hash, size: Number(size), name: name.join(" ") }; }) : [];
}

function record(id, name, pass, evidence) {
  results.push({ id, name, pass, evidence });
  console.log(`${pass ? "PASS" : "FAIL"} ${id} ${name}: ${typeof evidence === "string" ? evidence : JSON.stringify(evidence)}`);
}

// wss: true removes RTCPeerConnection before the page loads, which makes the viewer take the WSS media route.
async function newViewer(browser, { wss = false, rewrite = null } = {}) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 }, acceptDownloads: true });
  const page = await context.newPage();
  // rewrite: [{ file, from, to }] edits one served viewer module in transit (the repo files stay untouched).
  for (const edit of rewrite || []) {
    await page.route(`**/${edit.file}`, async route => {
      const response = await route.fetch(); const text = await response.text();
      if (!text.includes(edit.from)) throw new Error(`rewrite anchor not found in ${edit.file}`);
      await route.fulfill({ response, body: text.replace(edit.from, edit.to) });
    });
  }
  await page.addInitScript(() => { delete window.showSaveFilePicker; delete window.showDirectoryPicker; }); // headless Chrome would wait on a picker; use the blob sink
  if (wss) await page.addInitScript(() => { window.RTCPeerConnection = undefined; window.webkitRTCPeerConnection = undefined; });
  page.on("console", message => consoleLog.push({ t: Date.now(), type: message.type(), text: message.text() }));
  page.on("pageerror", error => consoleLog.push({ t: Date.now(), type: "pageerror", text: error.message }));
  // The first navigation of a fresh browser is held by the relay's site gate until the ntfy stub approves it.
  // The gate drops (empty response) a navigation that arrives within 15 s of the previous decision for the same
  // address, and every browser here shares one address, so retry across that cooldown.
  for (let attempt = 1; ; attempt += 1) {
    try { await page.goto(ORIGIN + "/", { timeout: 90000 }); break; } catch (error) { if (attempt >= 5) throw error; await sleep(5000); }
  }
  // The page creates its own database on boot; wait for it so the seed writes into the real schema.
  await page.waitForFunction(async () => (await indexedDB.databases()).some(db => db.name === "bubbleplay-device"), null, { timeout: 30000 });
  await sleep(1000);
  await page.evaluate(async ({ keyText, pc }) => {
    const db = await new Promise((resolve, reject) => { const request = indexedDB.open("bubbleplay-device", 2); request.onsuccess = () => resolve(request.result); request.onerror = () => reject(request.error); });
    await new Promise((resolve, reject) => {
      const tx = db.transaction(["keys", "pcs"], "readwrite");
      tx.objectStore("keys").put(keyText, "device");
      tx.objectStore("pcs").put({ id: pc.id, name: "Lab PC", public: pc.public, paired: Date.now(), lastUsed: null });
      tx.oncomplete = resolve; tx.onerror = () => reject(tx.error);
    });
    db.close();
  }, { keyText: JSON.stringify(IDS.viewer.keyFile), pc: IDS.pc });
  await page.goto(`${ORIGIN}/?pc=${IDS.pc.id}`, { timeout: 90000 });
  await page.waitForSelector("#strip-files:not([hidden])", { state: "attached", timeout: 90000 });
  return { context, page };
}

// Gives the stream time to present its first frame and the input channel time to open (drop and paste need both).
async function settle(page, reload = false) {
  if (reload) { await page.reload(); await page.waitForSelector("#strip-files:not([hidden])", { state: "attached", timeout: 90000 }); }
  await page.waitForFunction(() => document.body.classList.contains("has-presented-frame"), null, { timeout: 90000 });
  await sleep(4000);
}

async function openFilesPopover(page) {
  if (!(await page.isVisible("#file-picker, #file-choose"))) await page.click("#strip-files");
}

// Waits until every row in the transfer list is no longer in progress; returns the row texts.
async function waitRows(page, count, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  let texts = [];
  while (Date.now() < deadline) {
    texts = await page.$$eval("li.file-row", rows => rows.map(row => ({ name: row.querySelector(".file-row-name")?.textContent?.trim(), status: row.querySelector(".file-row-status")?.textContent?.trim(), bar: row.querySelector("[role=progressbar]")?.getAttribute("aria-valuenow") })));
    if (texts.length >= count && texts.every(row => /done|sent|saved|complete|on the pc|received/i.test(row.status || ""))) return texts;
    await sleep(1000);
  }
  return texts;
}

function makeFiles(prefix, sizes) {
  return sizes.map((size, index) => { const bytes = randomBytes(size); return { name: `${prefix}-${index + 1}.bin`, bytes, hash: sha256(bytes), size }; });
}

async function inPageFiles(page, files) {
  // Builds File objects in the page and returns a handle to a DataTransfer holding them.
  return page.evaluateHandle(async list => {
    const dt = new DataTransfer();
    for (const item of list) {
      const bin = Uint8Array.from(atob(item.b64), c => c.charCodeAt(0));
      dt.items.add(new File([bin], item.name, { type: "application/octet-stream" }));
    }
    return dt;
  }, files.map(file => ({ name: file.name, b64: file.bytes.toString("base64") })));
}

async function testUpload(browser) {
  const { context, page } = await newViewer(browser);
  const sizes = [1024, 300 * 1024, 5 * 1024 * 1024];
  await settle(page);
  // save
  {
    const files = makeFiles("save", sizes);
    const paths = files.map(file => { const p = join(OUT, file.name); writeFileSync(p, file.bytes); return p; });
    await openFilesPopover(page);
    await page.setInputFiles("#file-picker", paths);
    const rows = await waitRows(page, 3, 120000);
    const got = receivedHashes();
    const ok = files.every(file => got.some(entry => entry.hash === file.hash && entry.size === file.size));
    record("1", "upload via save (3 files)", ok, { rows, sha256: files.map(file => file.hash.slice(0, 12)), onHost: got.filter(entry => entry.name.startsWith("save")).map(entry => entry.hash.slice(0, 12)) });
  }
  // paste
  {
    await settle(page, true);
    const files = makeFiles("paste", sizes);
    const dt = await inPageFiles(page, files);
    await page.mouse.click(600, 300);
    // A real Ctrl+V also makes the browser raise its own (empty) paste event, which would consume the viewer's
    // armed paste. Headless Chromium cannot put files on the clipboard, so the lab dispatches the keydown and the
    // paste event itself, in one task, exactly as the viewer's handlers receive them.
    await page.evaluate(data => {
      const key = { key: "v", code: "KeyV", ctrlKey: true, bubbles: true, cancelable: true };
      document.activeElement.dispatchEvent(new KeyboardEvent("keydown", key));
      document.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
    }, dt);
    const rows = await waitRows(page, 3, 120000);
    const got = receivedHashes();
    const ok = files.every(file => got.some(entry => entry.hash === file.hash && entry.size === file.size));
    record("1", "upload via paste (3 files)", ok, { rows, onHost: got.filter(entry => entry.name.startsWith("paste")).map(entry => entry.hash.slice(0, 12)) });
  }
  await context.close();
  // drop: a native OLE drop onto an Explorer window in the VM's desktop session (drop-target.ps1). The viewer shows
  // no transfer rows for it; the evidence is the files, with their hashes, in that window's folder.
  for (const route of ["webrtc", "wss"]) {
    vm(`Remove-Item '${DROPDEST}\\*' -Force -ErrorAction SilentlyContinue; powershell -NoProfile -ExecutionPolicy Bypass -File C:\\bp-lab\\session1.ps1 -Script C:\\bp-lab\\drop-target.ps1 -Name bp-lab-dt -Wait`);
    await sleep(3000);
    const viewer = await newViewer(browser, { wss: route === "wss" });
    await settle(viewer.page);
    const files = makeFiles(`drop-${route}`, sizes);
    const dt = await inPageFiles(viewer.page, files);
    await viewer.page.evaluate(data => {
      const target = document.elementFromPoint(600, 300) || document.body;
      for (const type of ["dragenter", "dragover", "drop"]) target.dispatchEvent(new DragEvent(type, { dataTransfer: data, bubbles: true, cancelable: true, clientX: 600, clientY: 300 }));
    }, dt);
    let got = [];
    for (let wait = 0; wait < 20 && !files.every(file => got.some(entry => entry.hash === file.hash && entry.size === file.size)); wait += 1) { await sleep(1000); got = receivedHashes(DROPDEST); }
    const rows = await viewer.page.$$eval("li.file-row", list => list.map(row => row.querySelector(".file-row-status")?.textContent?.trim())).catch(() => []);
    const ok = files.every(file => got.some(entry => entry.hash === file.hash && entry.size === file.size));
    record("1", `upload via drop (3 files), ${route} video route`, ok, { viewerRows: rows, inDropFolder: got.map(entry => `${entry.name} ${entry.size} ${entry.hash.slice(0, 12)}`), sha256: files.map(file => file.hash.slice(0, 12)), hostLog: await hostLog("native file drop") });
    await viewer.context.close();
  }
}

async function testDownload(browser) {
  const { context, page } = await newViewer(browser);
  const bytes = randomBytes(3 * 1024 * 1024 + 17);
  const hash = sha256(bytes);
  const local = join(OUT, "dl-src.bin"); writeFileSync(local, bytes);
  vm(`New-Item -ItemType Directory -Force C:\\bp-lab\\dl | Out-Null`);
  const scp = spawnSync(process.env.BP_LAB_SCP || "scp", ["-o", "BatchMode=yes", local, `${VM}:C:/bp-lab/dl/dl-src.bin`], { encoding: "utf8" });
  if (scp.status !== 0) throw new Error(`scp failed: ${scp.stderr}`);
  await sleep(2000); // the watcher takes its baseline clipboard sequence while a viewer is connected
  vm("powershell -NoProfile -ExecutionPolicy Bypass -File C:\\bp-lab\\session1.ps1 -Script C:\\bp-lab\\copy-file.ps1 -ScriptArgs \"-Path C:\\bp-lab\\dl\\dl-src.bin\" -Name bp-lab-copy -Wait");
  let chip = null;
  try { chip = await page.waitForSelector("[data-file-offer-download]", { state: "attached", timeout: 20000 }); } catch { /* opens the popover below */ }
  if (!chip) { await page.click("#strip-files"); chip = await page.waitForSelector("[data-file-offer-download]", { timeout: 20000 }).catch(() => null); }
  if (!chip) { record("2", "download of a host clipboard file", false, "no offer chip appeared after the host copied a file"); await context.close(); return; }
  const downloading = page.waitForEvent("download", { timeout: 120000 });
  await chip.evaluate(element => element.click());
  const download = await downloading;
  const path = join(OUT, "dl-got.bin");
  await download.saveAs(path);
  const got = sha256(readFileSync(path));
  record("2", "download of a host clipboard file", got === hash, { sent: hash.slice(0, 12), got: got.slice(0, 12), name: download.suggestedFilename() });
  await context.close();
}

async function makeLargeFile(path, mib) {
  if (existsSync(path) && statSync(path).size === mib * 1024 * 1024) return;
  await new Promise((resolve, reject) => {
    const out = createWriteStream(path); let left = mib; out.on("error", reject); out.on("finish", resolve);
    const write = () => { while (left > 0) { left -= 1; if (!out.write(randomBytes(1024 * 1024))) return out.once("drain", write); } out.end(); };
    write();
  });
}

function fileSha(path) {
  return new Promise((resolve, reject) => { const hash = createHash("sha256"); createReadStream(path).on("data", chunk => hash.update(chunk)).on("end", () => resolve(hash.digest("hex"))).on("error", reject); });
}

async function testLarge(browser) {
  const path = join(OUT, "large.bin");
  await makeLargeFile(path, LARGE_MIB);
  const expected = await fileSha(path);
  const { context, page } = await newViewer(browser);
  await openFilesPopover(page);
  const t0 = Date.now();
  await page.setInputFiles("#file-picker", [path]);
  let firstProgress = null, firstPartial = null, lastPct = null;
  const deadline = t0 + 40 * 60 * 1000;
  let rows = [];
  while (Date.now() < deadline) {
    rows = await page.$$eval("li.file-row", list => list.map(row => ({ status: row.querySelector(".file-row-status")?.textContent?.trim(), bar: row.querySelector("[role=progressbar]")?.getAttribute("aria-valuenow") })));
    const pct = Number(rows[0]?.bar ?? 0);
    lastPct = pct;
    if (firstProgress === null && pct > 0) firstProgress = Date.now() - t0;
    if (firstPartial === null && firstProgress !== null) {
      const partial = vm(`(Get-ChildItem '${RECEIVED}' -Force -Filter '*.bppartial' | Measure-Object Length -Sum).Sum`, { allowFail: true });
      if (Number(partial) > 0) firstPartial = Date.now() - t0;
    }
    if (/done|sent|saved|complete|on the pc|received/i.test(rows[0]?.status || "")) break;
    if (/fail|error|cancel|busy|too large/i.test(rows[0]?.status || "")) break;
    await sleep(1500);
  }
  const total = Date.now() - t0;
  const connected = await page.isVisible("text=Connected").catch(() => false);
  const got = receivedHashes().find(entry => entry.size === LARGE_MIB * 1024 * 1024);
  const alive = vm(`(Get-Process bubbleplay-host -ErrorAction SilentlyContinue | Measure-Object).Count`);
  record("3", `large file upload (${LARGE_MIB} MiB)`, !!got && got.hash === expected, {
    firstViewerProgressMs: firstProgress, firstHostBytesMs: firstPartial, totalMs: total, mibPerS: +(LARGE_MIB / (total / 1000)).toFixed(1),
    viewerStillConnected: connected, hostProcesses: alive, finalRow: rows[0], sha: got ? got.hash.slice(0, 12) : null, expected: expected.slice(0, 12),
  });
  await context.close();
}

async function testCancel(browser) {
  const { context, page } = await newViewer(browser);
  const big = [0, 1, 2].map(index => { const p = join(OUT, `cancel-${index}.bin`); if (!existsSync(p)) writeFileSync(p, randomBytes(150 * 1024 * 1024)); return p; });
  await openFilesPopover(page);
  await page.setInputFiles("#file-picker", big);
  await sleep(3000);
  const cancels = await page.$$("li.file-row button");
  for (const button of cancels) await button.click().catch(() => {});
  await sleep(2000);
  const afterCancel = await page.$$eval("li.file-row", rows => rows.map(row => row.querySelector(".file-row-status")?.textContent?.trim()));
  const statuses = [];
  for (let index = 0; index < 8; index += 1) {
    const small = join(OUT, `after-${index}.bin`); writeFileSync(small, randomBytes(2048 + index));
    const before = await page.$$eval("li.file-row", rows => rows.length);
    await page.setInputFiles("#file-picker", [small]);
    let status = "";
    for (let wait = 0; wait < 60; wait += 1) {
      status = await page.$$eval("li.file-row", rows => rows.at(-1)?.querySelector(".file-row-status")?.textContent?.trim() || "");
      if ((await page.$$eval("li.file-row", rows => rows.length)) > before && /done|sent|saved|complete|on the pc|received|busy|fail|error/i.test(status)) break;
      await sleep(500);
    }
    statuses.push(status);
  }
  const busy = statuses.filter(status => /busy/i.test(status)).length;
  record("4", "cancel mid-batch, then 8 batches", busy === 0 && statuses.every(status => /done|sent|saved|complete|on the pc|received/i.test(status)), { afterCancel, statuses, busyCount: busy });
  await context.close();
}

async function hostLog(pattern, tail = 400) {
  const cmd = "Get-Content C:/bp-lab/host.err -Tail " + tail + " | Select-String -Pattern \u0027" + pattern + "\u0027 | Select-Object -Last 6 | ForEach-Object { $_.Line.Substring(0, [Math]::Min(260, $_.Line.Length)) }";
  return vm(cmd, { allowFail: true }).split(/\r?\n/).filter(Boolean);
}

async function testNegative(browser) {
  const variants = [
    { id: "5a", name: "offer without announcement is refused", edit: { file: "file-announce.js", from: "if (!client.sendControl(message)) throw fail(\"no-peer\");", to: "return { ok: true }; if (!client.sendControl(message)) throw fail(\"no-peer\");" } },
    { id: "5b", name: "version-mismatched (v2) batch is refused", edit: { file: "file-transfer.js", from: "export const FT_PROTOCOL = 3;", to: "export const FT_PROTOCOL = 2;" } },
  ];
  for (const variant of variants) {
    const { context, page } = await newViewer(browser, { rewrite: [variant.edit] }).catch(error => ({ error }));
    if (!page) { record(variant.id, variant.name, false, `viewer did not start: ${variant.error || ""}`); continue; }
    await settle(page).catch(() => {});
    const file = makeFiles(`neg-${variant.id}`, [4096])[0];
    const path = join(OUT, file.name); writeFileSync(path, file.bytes);
    await page.evaluate(() => {}).catch(() => {});
    if (!(await page.isVisible("#file-picker").catch(() => false))) await page.click("#strip-files").catch(() => {});
    await page.setInputFiles("#file-picker", [path]).catch(() => {});
    await sleep(15000);
    const rows = await page.$$eval("li.file-row", list => list.map(row => row.querySelector(".file-row-status")?.textContent?.trim())).catch(() => []);
    const got = receivedHashes();
    const stored = got.some(entry => entry.hash === file.hash);
    const hostAlive = vm("(Get-Process bubbleplay-host -ErrorAction SilentlyContinue | Measure-Object).Count") === "1";
    const connected = await page.isVisible("text=Connected").catch(() => false);
    const refused = rows.length > 0 && rows.every(status => /fail|refus|unannounced|busy|couldn|not|error|timed|wrong|version/i.test(status || ""));
    record(variant.id, variant.name, refused && !stored && hostAlive, { viewerRows: rows, fileStoredOnHost: stored, hostAlive, viewerConnected: connected, hostLog: await hostLog("unannounced|refus|batch|version|protocol") });
    await context.close();
  }
}

async function testUi(browser) {
  const { context, page } = await newViewer(browser);
  await sleep(5000);
  const before = await page.evaluate(() => document.body.className);
  await page.click("#strip-touch-mode");
  const afterClick = await page.evaluate(() => document.body.className);
  await page.keyboard.down("Control"); await page.keyboard.down("Alt"); await page.keyboard.down("Shift"); await page.keyboard.press("m");
  await page.keyboard.up("Shift"); await page.keyboard.up("Alt"); await page.keyboard.up("Control");
  const afterKeys = await page.evaluate(() => document.body.className);
  const modes = cls => (/mode-(work|game)/.exec(cls) || [])[1];
  record("6a", "Work/Game strip button and Ctrl+Alt+Shift+M toggle", modes(before) !== modes(afterClick) && modes(afterClick) !== modes(afterKeys), { before: modes(before), afterClick: modes(afterClick), afterKeys: modes(afterKeys) });
  const csp = consoleLog.filter(entry => /content security policy|refused to|securitypolicyviolation/i.test(entry.text));
  record("6b", "no CSP violations in the console during the session", csp.length === 0, { consoleMessages: consoleLog.length, cspMessages: csp.map(entry => entry.text.slice(0, 160)), errors: consoleLog.filter(entry => entry.type === "error" || entry.type === "pageerror").map(entry => entry.text.slice(0, 160)) });
  await context.close();
}

async function testKeys(browser) {
  const { context, page } = await newViewer(browser);
  vm("powershell -NoProfile -ExecutionPolicy Bypass -File C:\\bp-lab\\session1.ps1 -Script C:\\bp-lab\\key-probe.ps1 -Name bp-lab-keys");
  await sleep(6000);
  await page.mouse.click(600, 300);
  await sleep(500);
  await page.addStyleTag({ content: ".only-touch { display: inline-grid !important; }" });
  await page.click("#strip-keys").catch(() => {});
  await sleep(500);
  const modifier = page.locator('#modifier-row .modifier[data-vk="162"]').first();
  const box = await modifier.boundingBox().catch(() => null);
  if (!box) { record("6c", "locked Ctrl + letter arrives as Ctrl combo", false, "modifier bar not reachable"); await context.close(); return; }
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down(); await sleep(700); await page.mouse.up();
  const locked = await modifier.evaluate(element => element.classList.contains("locked"));
  await page.keyboard.press("a"); await sleep(300); await page.keyboard.press("b");
  await sleep(1500);
  const log = vm("Get-Content C:\\bp-lab\\keys.log -Raw", { allowFail: true });
  record("6c", "locked Ctrl + letter arrives as Ctrl combo", locked && /^True False False A$/m.test(log), { locked, hostKeyLog: log.split(/\r?\n/).filter(Boolean) });
  vm("Get-Process powershell | ? { $_.MainWindowTitle -eq 'bp-key-probe' } | Stop-Process -Force", { allowFail: true });
  await context.close();
}

// Controls the ntfy stub's manual mode through the Docker host (the stub listens on that host's loopback only).
function stubCtl(path) {
  const run = spawnSync(SSH, ["-o", "BatchMode=yes", DOCKER, `docker exec bp-ntfy-stub-acceptance wget -qO- --post-data= 'http://127.0.0.1:19999${path}'`], { encoding: "utf8" });
  try { return JSON.parse(run.stdout); } catch { return {}; }
}

// Site gate (relay PR "bound to a __Host-bp_wait cookie"): the first navigation gets a 302 and a Secure, HttpOnly wait
// cookie; approving that navigation admits that browser only. A second browser context behind the same address, without
// the cookie, must stay unadmitted until its own approval. The stub runs in manual mode so the test picks what to approve.
async function testGate(browser) {
  if (!DOCKER) throw new Error("set BP_LAB_DOCKER_SSH (the gate test drives the ntfy stub)");
  stubCtl("/ctl/mode?manual=1");
  const contexts = [];
  try {
    const open = async () => {
      const context = await browser.newContext(); contexts.push(context);
      const page = await context.newPage(); const hops = [];
      page.on("response", async response => {
        const headers = await response.allHeaders().catch(() => ({}));
        const names = (headers["set-cookie"] || "").split("\n").filter(Boolean).map(line => line.split(";").map(part => part.trim()).map((part, index) => index === 0 ? part.split("=")[0] : part).join("; "));
        hops.push({ status: response.status(), setCookie: names });
      });
      const outcome = { settled: false, status: null, error: null };
      const done = page.goto(ORIGIN + "/", { timeout: 120000 }).then(response => { outcome.status = response?.status() ?? null; }, error => { outcome.error = String(error.message).split("\n")[0]; }).finally(() => { outcome.settled = true; });
      return { context, page, hops, outcome, done };
    };
    const pendingAtLeast = async count => { for (let wait = 0; wait < 30; wait += 1) { if ((stubCtl("/ctl/pending").pending ?? 0) >= count) return true; await sleep(1000); } return false; };
    const first = await open();
    const queuedFirst = await pendingAtLeast(1);
    await sleep(1000);
    const cookie = (await first.context.cookies()).find(entry => entry.name === "__Host-bp_wait");
    const second = await open();
    await sleep(8000);
    const secondQueued = (stubCtl("/ctl/pending").pending ?? 0) >= 2;
    const secondEarly = { settled: second.outcome.settled, status: second.outcome.status, error: second.outcome.error };
    const approved = stubCtl("/ctl/approve?n=0").status;
    await Promise.race([first.done, sleep(20000)]);
    await sleep(6000); // the second browser had every chance to ride on the first approval
    const secondAfterFirst = { settled: second.outcome.settled, status: second.outcome.status, error: second.outcome.error };
    let secondAfterOwn = null;
    if (secondQueued) { stubCtl("/ctl/approve?n=1"); await Promise.race([second.done, sleep(20000)]); secondAfterOwn = { settled: second.outcome.settled, status: second.outcome.status, error: second.outcome.error }; }
    // After the first browser is admitted, a fresh cookie-less browser from the same address needs its own approval.
    await sleep(17000); // the relay's per-address cooldown after a decision is 15 s; a navigation inside it is dropped
    const third = await open();
    const thirdQueued = await pendingAtLeast(1);
    await sleep(4000);
    const thirdBefore = { settled: third.outcome.settled, status: third.outcome.status, error: third.outcome.error };
    let thirdAfterOwn = null;
    if (thirdQueued) { stubCtl("/ctl/approve?n=1"); await Promise.race([third.done, sleep(20000)]); thirdAfterOwn = { settled: third.outcome.settled, status: third.outcome.status, error: third.outcome.error }; }
    const firstStatus = first.outcome.status;
    const bound = !(secondAfterFirst.settled && secondAfterFirst.status === 200) && thirdQueued && !(thirdBefore.settled && thirdBefore.status === 200) && thirdAfterOwn?.status === 200;
    record("7", "gate: 302 + wait cookie, approval admits that browser, a cookie-less second context is not admitted by it",
      firstStatus === 200 && !!cookie && cookie.secure === true && cookie.httpOnly === true && bound,
      { firstHops: first.hops.slice(0, 3), firstFinal: firstStatus, queuedFirst, waitCookie: cookie ? { secure: cookie.secure, httpOnly: cookie.httpOnly, sameSite: cookie.sameSite, path: cookie.path } : null, approveStatus: approved, secondHops: second.hops, secondQueuedOwnApproval: secondQueued, secondBeforeAnyApproval: secondEarly, secondAfterFirstApproval: secondAfterFirst, secondAfterOwnApproval: secondAfterOwn, thirdHopsHead: third.hops.slice(0, 2), thirdQueuedOwnApproval: thirdQueued, thirdBeforeOwnApproval: thirdBefore, thirdAfterOwnApproval: thirdAfterOwn });
  } finally {
    stubCtl("/ctl/mode?manual=0");
    for (const context of contexts) await context.close().catch(() => {});
  }
}

const tests = { gate: testGate, upload: testUpload, download: testDownload, large: testLarge, cancel: testCancel, negative: testNegative, ui: testUi, keys: testKeys };
const wanted = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(tests);
const browser = await chromium.launch({ channel: process.env.BP_LAB_CHROME || "chrome", headless: true });
try {
  for (const name of wanted) {
    try { await tests[name](browser); } catch (error) { record(name, "test aborted", false, String(error.stack || error).slice(0, 600)); }
  }
} finally {
  await browser.close();
  writeFileSync(join(OUT, `results-${Date.now()}.json`), JSON.stringify({ results, console: consoleLog }, null, 1));
}
