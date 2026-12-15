// The PC's owner may ask before a device connects (docs/architecture/device-access.md). This module
// holds the resume token of one page and draws the three waiting screens. The wire rules live in
// dk-session.js; the receiver supplies the actions.
// How long leaving the page waits for the bye to reach the wire.
export const BYE_WAIT_MS = 1_000;
export const APPROVAL_TITLES = Object.freeze({
  waiting: "Waiting for the PC to allow this",
  denied: "The PC said no",
  timeout: "The PC did not answer",
});

/** gate: () => the dk-gate screen host or null. leave(): back to the PC list. retry(): connect anew.
 * end(refusal): stop the session and its sockets. bye(): tell the PC and close; resolves when done.
 * The resume token never leaves memory: a reload or a Cancel starts from nothing. */
export function createApprovalFlow({ gate, leave, retry, end, bye }) {
  let token = null, waited = false;
  const forget = () => { token = null; };
  function paint(state) {
    const g = gate();
    if (!g) return;
    waited = state === "waiting";
    const panel = g.frame(APPROVAL_TITLES[state], { kind: "refusal" });
    const error = g.line("error");
    if (state === "waiting") {
      const progress = g.el("div", "dk-gate-progress");
      progress.setAttribute("aria-hidden", "true");
      progress.append(g.el("div", "dk-gate-progress-bar"));
      panel.append(progress, error, g.actionRow(g.button("Cancel", "secondary", () => g.run(() => cancel(), error))));
    } else {
      panel.append(error, g.actionRow(
        g.button("Try again", "primary", () => g.run(() => { forget(); retry(); }, error)),
        g.button("Back to PCs", "secondary", () => g.run(() => { forget(); leave(); }, error))));
    }
    g.show(panel);
  }
  async function cancel() { forget(); await bye(); leave(); }
  return {
    resume: () => token,
    forget,
    cancel,
    /** One approval note from the session: { state, resume?, seconds?, retryInSecs? }. */
    handle(note) {
      if (note.state === "allowed") {
        if (note.resume) token = note.resume;
        if (waited) { waited = false; gate()?.showBusy("Connecting…"); }
        return;
      }
      if (note.state === "waiting") return paint("waiting");
      forget();
      end({ title: APPROVAL_TITLES[note.state], body: "" });
      paint(note.state);
    },
  };
}
