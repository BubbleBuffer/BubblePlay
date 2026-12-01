// Test double for the ntfy server behind the relay's site gate: auto-approves every navigation.
// The relay POSTs a JSON body whose actions[0] is the Approve action (an http action with url,
// Authorization header and body). The stub answers 200 and then performs that action, which is
// exactly what a person tapping "Approve" in ntfy does. The relay's gate code is not changed.
// Usage: node ntfy-approve-stub.mjs <port> [relayBase]   (relayBase rewrites the action URL's origin)
//
// Manual mode, for tests that need to decide which navigation gets approved (the gate test in
// matrix.mjs): POST /ctl/mode?manual=1 stops auto-approval and queues the actions instead,
// GET /ctl/pending lists them, POST /ctl/approve?n=<index> performs queued action <index>,
// POST /ctl/mode?manual=0 returns to auto-approval and clears the queue.
import { createServer } from "node:http";

const port = Number(process.argv[2] || 19999);
const relayBase = process.argv[3] || "";
let manual = false;
const queue = [];

function perform(approve) {
  const url = relayBase ? relayBase + new URL(approve.url).pathname : approve.url;
  return fetch(url, { method: approve.method || "POST", headers: approve.headers || {}, body: approve.body })
    .then(r => { console.log(`approved navigation: ${r.status}`); return r.status; })
    .catch(e => { console.log(`approve failed: ${e.message}`); return 0; });
}

createServer((req, res) => {
  const url = new URL(req.url, "http://stub");
  if (url.pathname.startsWith("/ctl/")) {
    res.writeHead(200, { "content-type": "application/json" });
    if (url.pathname === "/ctl/mode") { manual = url.searchParams.get("manual") === "1"; if (!manual) queue.length = 0; res.end(JSON.stringify({ manual })); }
    else if (url.pathname === "/ctl/pending") res.end(JSON.stringify({ pending: queue.filter(Boolean).length, total: queue.length }));
    else if (url.pathname === "/ctl/approve") {
      const entry = queue[Number(url.searchParams.get("n"))];
      if (!entry) return res.end(JSON.stringify({ status: null }));
      queue[Number(url.searchParams.get("n"))] = null;
      perform(entry).then(status => res.end(JSON.stringify({ status })));
    } else res.end("{}");
    return;
  }
  const chunks = [];
  req.on("data", c => chunks.push(c));
  req.on("end", () => {
    res.writeHead(200, { "content-type": "application/json" });
    res.end("{}");
    let msg;
    try { msg = JSON.parse(Buffer.concat(chunks).toString("utf8")); } catch { return; }
    const approve = msg?.actions?.[0];
    if (!approve?.url) return;
    if (manual) { queue.push(approve); console.log(`queued approval ${queue.length - 1}`); return; }
    perform(approve);
  });
}).listen(port, "127.0.0.1", () => console.log(`ntfy approve stub on 127.0.0.1:${port}`));
