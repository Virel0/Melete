// Libraries: the fuller check, which reads every file from start to end to find damaged ones.
// An admin starts it; it can take days, so the page says how far it is, and it can be stopped
// and carried on. What it finds joins the report above it (library-findings.js).

import { SignedOut, api, h, number, plural, size } from "/web/lib.js";
import { when } from "/web/forms.js";
import { failed, hold, release } from "/web/page-parts.js";

const PATH = "/admin/library-findings/full-check";
// How often the page looks again while it runs.
const EVERY_MS = 5000;

/** Where the check stands, in a sentence or two. */
export function standing(check) {
  const files = plural(check.files, "file", "files");
  const damaged = check.damaged ? `${number.format(check.damaged)} damaged.` : "None damaged.";
  const far = `${number.format(check.read)} of ${files} (${size(check.read_size)} of ${size(check.size)})`;
  if (check.running) return `Read ${far} so far. ${damaged}${check.waiting ? " Waiting while someone watches." : ""}`;
  if (!check.started_at) return "It hasn't been run yet.";
  if (!check.finished_at) return `Stopped after ${far}. ${damaged}`;
  const left = check.files - check.read;
  return `Finished ${when(check.finished_at)}: ${plural(check.read, "file", "files")} read. ${damaged}${left > 0 ? ` ${plural(left, "file is", "files are")} new or changed since, or couldn't be read.` : ""}`;
}

/** The buttons that fit where it stands: what each says, and what it asks for. */
export function choices(check) {
  if (check.running) return [["Stop", { run: false }]];
  if (!check.files) return [];
  if (!check.started_at) return [["Start full check", { run: true }]];
  if (!check.finished_at) return [["Carry on", { run: true }]];
  const left = check.files - check.read;
  return [
    ...(left > 0 ? [[`Read ${plural(left, "file", "files")}`, { run: true }]] : []),
    ["Read everything again", { run: true, everything: true }],
  ];
}

/** The part of the page; `found` is called when it has found more damaged files. */
export function fullCheck(ctx, found) {
  const said = h("div", { class: "status", role: "status" });
  const actions = h("div", { class: "form-actions" });
  const box = h("div", { class: "full-check" }, h("h4", {}, "Full check"),
    h("p", { class: "note" }, "Reads every video, track, EPUB and comic from start to end to find those that are damaged or cut short. A few spoilt pictures in a video can still pass. It uses the disks half the time at most, waits while someone watches, and carries on after a restart. A large library takes days."),
    said, actions);
  let damaged = null;
  let timer = 0;
  const show = (check) => {
    if (damaged !== null && check.damaged > damaged) found();
    damaged = check.damaged;
    const text = standing(check);
    if (said.textContent !== text) said.textContent = text;
    const wanted = choices(check);
    // Left alone while they'd say the same, so a button in use keeps the keyboard.
    if ([...actions.querySelectorAll("button")].map((b) => b.textContent).join() !== wanted.map(([label]) => label).join()) {
      const held = actions.contains(document.activeElement);
      actions.replaceChildren(...wanted.map(([label, body]) => button(label, body)));
      if (held) actions.querySelector("button")?.focus();
    }
    clearTimeout(timer);
    if (check.running) timer = setTimeout(() => box.isConnected && load(), EVERY_MS);
  };
  const button = (label, body) => {
    const made = h("button", { type: "button", class: "quiet" }, label);
    made.addEventListener("click", async () => {
      if (!hold(made)) return;
      actions.querySelector(".error")?.remove();
      try {
        show(await api(PATH, { method: "POST", body }));
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        actions.append(h("p", { class: "error", role: "alert" }, `Couldn't change that: ${err.message}`));
      }
      release(made);
    });
    return made;
  };
  const load = async () => {
    try {
      show(await api(PATH));
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      actions.replaceChildren();
      said.replaceChildren(failed("the full check", err, load));
    }
  };
  load();
  return box;
}
