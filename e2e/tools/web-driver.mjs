// A small driver for the web viewer in headless Chrome: it holds one Chrome DevTools Protocol connection to the page and
// offers it to the E2E suite as plain HTTP on 127.0.0.1, so the suite can stay in PowerShell and keep its state checks.
// No dependencies: Node 22 has a WebSocket and fetch built in.
//   node web-driver.mjs --chrome <debugging port> --listen <port> --log <file>
// POST /cdp   {method, params}      one protocol call, answers {result} or {error}
// POST /eval  {expression}          runs it in the page (promises are awaited), answers {value} or {error}
// POST /files {selector, paths}     gives a file input the files (the way a person picks them in the dialog)
// GET  /ready                       "ok" when the page is attached
// Everything the page logs to its console, every uncaught error and every download event goes to the log file, one JSON line each.
import fs from "node:fs";
import http from "node:http";

const args = Object.fromEntries(process.argv.slice(2).reduce((pairs, value, index, all) => (value.startsWith("--") ? [...pairs, [value.slice(2), all[index + 1]]] : pairs), []));
const chromePort = Number(args.chrome);
const listenPort = Number(args.listen);
const logPath = args.log;
if (!chromePort || !listenPort || !logPath) throw new Error("usage: web-driver.mjs --chrome <port> --listen <port> --log <file>");

const log = entry => fs.appendFileSync(logPath, JSON.stringify({ t: Date.now(), ...entry }) + "\n");

const targets = await (await fetch(`http://127.0.0.1:${chromePort}/json/list`)).json();
const page = targets.find(target => target.type === "page");
if (!page) throw new Error("Chrome has no page to attach to");
const socket = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = () => reject(new Error("could not open the DevTools socket")); });

let nextId = 0;
const pending = new Map();
const describe = arg => (arg.value !== undefined ? (typeof arg.value === "string" ? arg.value : JSON.stringify(arg.value)) : arg.description ?? arg.type);
socket.onmessage = event => {
  const message = JSON.parse(event.data);
  if (message.id) {
    const waiting = pending.get(message.id);
    pending.delete(message.id);
    if (waiting) message.error ? waiting.reject(new Error(message.error.message)) : waiting.resolve(message.result);
    return;
  }
  if (message.method === "Runtime.consoleAPICalled") log({ ev: "console", type: message.params.type, text: message.params.args.map(describe).join(" ") });
  else if (message.method === "Runtime.exceptionThrown") log({ ev: "pageerror", text: message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text });
  else if (message.method === "Browser.downloadWillBegin") log({ ev: "download-begin", name: message.params.suggestedFilename });
  else if (message.method === "Browser.downloadProgress" && message.params.state !== "inProgress") log({ ev: "download-end", state: message.params.state, bytes: message.params.receivedBytes });
};
socket.onclose = () => { log({ ev: "closed" }); process.exit(0); };
const send = (method, params = {}) => new Promise((resolve, reject) => {
  const id = ++nextId;
  pending.set(id, { resolve, reject });
  socket.send(JSON.stringify({ id, method, params }));
});

for (const domain of ["Page", "Runtime", "Network", "DOM"]) await send(`${domain}.enable`);

const evaluate = async expression => {
  const result = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
  return result.result.value;
};

const readBody = request => new Promise(resolve => { let text = ""; request.on("data", chunk => { text += chunk; }); request.on("end", () => resolve(text ? JSON.parse(text) : {})); });

http.createServer(async (request, response) => {
  const reply = (status, body) => { response.writeHead(status, { "content-type": "application/json" }); response.end(JSON.stringify(body)); };
  try {
    if (request.url === "/ready") return reply(200, "ok");
    const body = await readBody(request);
    if (request.url === "/cdp") return reply(200, { result: await send(body.method, body.params ?? {}) });
    if (request.url === "/eval") return reply(200, { value: (await evaluate(body.expression)) ?? null });
    if (request.url === "/files") {
      const found = await send("Runtime.evaluate", { expression: `document.querySelector(${JSON.stringify(body.selector)})` });
      if (!found.result.objectId) throw new Error(`no element for ${body.selector}`);
      await send("DOM.setFileInputFiles", { objectId: found.result.objectId, files: body.paths });
      return reply(200, { value: true });
    }
    reply(404, { error: "unknown path" });
  } catch (error) {
    reply(500, { error: String(error.message ?? error) });
  }
}).listen(listenPort, "127.0.0.1", () => log({ ev: "listening", port: listenPort }));
