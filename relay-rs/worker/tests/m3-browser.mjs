// The browser side of the gate for the relay tests: held navigations with the wait cookie, the
// decision POST, and the approval flow that returns the gate cookie.
import { CLIENT_IP, httpRequest, sleep } from './m3-support.mjs';

// A top-level navigation without a cookie, as a browser sends it. The gate holds it open while the
// approval is pending; it resolves with the 302 that admits it, or rejects when the gate drops the
// connection. Resolves to { response, ms } or rejects with { error, ms }.
const waitCookies = new Map();
export async function browserWaitCookie(port, ip) {
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    const cookie = waitCookies.get(`${port}:${ip}`);
    if (cookie) return cookie;
    await sleep(10);
  }
  throw new Error('the browser did not receive its wait binding cookie');
}

export async function heldNavigation(port, { path: target = '/', ip = CLIENT_IP, cookie } = {}) {
  const started = Date.now();
  try {
    const key = `${port}:${ip}`;
    let pendingCookie = cookie ?? waitCookies.get(key);
    let response;
    // A browser saves the wait cookie and follows the gate's binding redirect before it holds.
    for (let redirects = 0; redirects < 3; redirects += 1) {
      response = await httpRequest(port, {
        path: target,
        ip,
        headers: {
          Accept: 'text/html', 'Sec-Fetch-Dest': 'document', 'Sec-Fetch-Mode': 'navigate',
          ...(pendingCookie ? { Cookie: pendingCookie } : {}),
        },
      });
      const binding = (response.headers['set-cookie'] ?? [])
        .find((value) => value.startsWith('__Host-bp_wait=') && !value.startsWith('__Host-bp_wait=;'));
      if (response.status !== 302 || !binding) break;
      pendingCookie = binding.split(';')[0];
      waitCookies.set(key, pendingCookie);
    }
    return { response, ms: Date.now() - started };
  } catch (error) {
    const dropped = new Error(`navigation dropped after ${Date.now() - started} ms: ${error.message}`);
    dropped.ms = Date.now() - started;
    dropped.cause = error;
    throw dropped;
  }
}

// Settles a heldNavigation that the gate is expected to drop. The Worker answers a drop with a
// 403 whose body stream errors before its first byte. Local workerd (wrangler dev) ends that
// response cleanly with an empty body, so a drop here is either a failed connection or an empty
// 403 with no cookie. Anything else (a page, a redirect, a cookie) fails. Resolves to { ms, how }.
export async function expectDropped(pending) {
  return pending.then(
    ({ response, ms }) => {
      if (response.status !== 403 || response.body.length !== 0 || response.headers['set-cookie']) {
        throw new Error(`expected a dropped navigation, got ${response.status} with ${response.body.length} bytes`);
      }
      return { ms, how: 'empty 403' };
    },
    (error) => ({ ms: error.ms, how: 'connection error' }),
  );
}

// The decision POST, as the ntfy action sends it. `wrangler dev` fronts workerd with a proxy that
// answers 500 ("Network connection lost") when the connection it reuses was just torn down by a
// dropped navigation's failed response stream, so the POST never reaches the Worker. Only that
// proxy 500 is retried: every Worker response carries the security headers, so a 500 with them is
// the Worker's own and fails at once.
export async function decide(port, bearer, action, ip = CLIENT_IP) {
  let decision;
  for (let attempt = 0; attempt < 4; attempt += 1) {
    decision = await httpRequest(port, {
      method: 'POST',
      path: '/__gate/decision',
      ip,
      headers: { Authorization: `Bearer ${bearer}` },
      body: action,
    });
    const fromProxy = decision.status === 500 && !decision.headers['x-content-type-options'];
    if (!fromProxy) break;
    await sleep(250);
  }
  if (decision.status !== 204) {
    throw new Error(`decision answered ${decision.status} (${JSON.stringify(decision.headers)})`);
  }
}

// The `__Host-gate=<value>` pair a response sets, or undefined.
export function gateCookieOf(response) {
  const cookie = (response.headers['set-cookie'] ?? []).find((value) => value.startsWith('__Host-gate='));
  return cookie?.split(';')[0];
}

// Each approval asks from its own client prefix. The gate cools a /24 down for 15 s after each
// decision, and every case shares one relay, so a case cannot reuse another's prefix.
let approvalCount = 0;
export function freshClientIp() {
  approvalCount += 1;
  if (approvalCount > 250) throw new Error('out of fresh client prefixes');
  return `198.18.${approvalCount}.20`;
}

// The browser approval: a top-level navigation is held open, ntfy carries the approve bearer, the
// decision posts it, and the held navigation is answered with a 302 to the same URL that sets the
// gate cookie. Returns the cookie pair as a browser sends it back.
export async function approveBrowser(relay, ntfy, ip = freshClientIp()) {
  const before = ntfy.count();
  const held = heldNavigation(relay.port, { path: '/', ip });
  held.catch(() => {});
  const prefix = `${ip.split('.').slice(0, 3).join('.')}.0/24`;
  const expected = `Browser navigation awaiting approval from client prefix ${prefix}`;
  const publish = await ntfy.waitFor(before, (p) => p.body?.message === expected);
  const approve = publish.body.actions[0].headers.Authorization.replace(/^Bearer /, '');
  await decide(relay.port, approve, 'approve', ip);
  const { response } = await held;
  if (response.status !== 302) throw new Error(`the held navigation answered ${response.status}`);
  if (response.headers.location !== `${relay.origin}/`) {
    throw new Error(`the admitted navigation went to ${response.headers.location}`);
  }
  const cookie = gateCookieOf(response);
  if (!cookie) throw new Error('the admitted navigation set no gate cookie');
  return cookie;
}
