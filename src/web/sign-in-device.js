// Signing another device in as you (Quick Connect), from where you're signed in already:
//
// - signInDevice(ctx): the page "Sign in a device" (#/settings/device), with the devices waiting
//   for you and a form for the code any other shows.
// - watchForDevices(): a strip at the top of any page while a device that named you waits, to let
//   it in or turn it away there. Melete shows only devices that asked from home, or through your
//   own on its tunnel; the code is there to be compared with the device's screen.
//
// The strip asks every few seconds while the page is in view rather than holding a stream open:
// a browser allows only a few at once to one server.

import { field, form, group } from "/web/forms.js";
import { SignedOut, announce, api, h } from "/web/lib.js";

const POLL_MS = 5000;

const spaced = (code) => `${code.slice(0, 3)} ${code.slice(3)}`;
const ago = (seconds) => (seconds < 60 ? "just now" : `${Math.round(seconds / 60)} min ago`);

export async function signInDevice(ctx) {
  const box = h("div");
  const code = field(
    "quick-code",
    "Code",
    h("input", { autocomplete: "off", autocapitalize: "characters", spellcheck: "false", maxlength: "8" }),
    "The six letters and digits the device shows. Only enter a code from a device you're signing in yourself: it's signed in as you.",
  );
  // Two steps: look the code up and see which device it is, then sign it in or not.
  const quickCheck = h("div", { class: "quick-check" });
  const quickForm = form([code], "Look it up", async () => {
    quickCheck.replaceChildren();
    const typed = code.input.value.replace(/[\s-]/g, "");
    if (typed.length !== 6) {
      code.fail("Enter all six letters and digits.");
      return null;
    }
    let seen;
    try {
      seen = await api("/auth/quick-connect/lookup", { method: "POST", body: { code: typed } });
    } catch (err) {
      if (err.status === 404) {
        code.fail("No device is showing that code. Check it, or start again on the device: codes last five minutes.");
        return null;
      }
      throw err;
    }
    askToSignIn(ctx, { seen, typed, code, quickCheck });
    return null;
  });
  box.append(quickForm, quickCheck);
  return [
    group(
      "Enter its code",
      h("p", { class: "note" }, "On the TV, phone or browser you want to sign in, choose to sign in with a code (Quick Connect in some apps), then enter the code it shows here. You won't type your password on it."),
      box,
    ),
    group(
      "Without typing a code",
      h("p", {}, "Give your username on the device before you ask it for a code. At home, or through a device of yours on Melete's tunnel, Melete then asks you here, on whichever page is open."),
      h("p", { class: "note" }, "From anywhere else the code has to be typed, so nobody outside can keep asking you to let them in."),
    ),
    group("Devices signed in", h("p", {}, h("a", { href: "#/settings/account" }, "See your sessions, and sign one out"))),
  ];
}

// The device a code belongs to, with Sign in and Cancel.
function askToSignIn(ctx, { seen, typed, code, quickCheck }) {
  const result = h("p", { class: "form-result", role: "status" });
  const approve = h("button", { type: "button" }, `Sign in “${seen.device_name}”`);
  const cancel = h("button", { type: "button", class: "quiet" }, "Cancel");
  cancel.addEventListener("click", () => {
    quickCheck.replaceChildren();
    code.input.focus();
  });
  approve.addEventListener("click", async () => {
    approve.disabled = cancel.disabled = true;
    try {
      const approved = await api("/auth/quick-connect/approve", { method: "POST", body: { code: typed } });
      code.input.value = "";
      quickCheck.replaceChildren(h("p", { class: "flash", role: "status" }, `Signed in “${approved.device_name}” as you.`));
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      result.textContent = err.status === 404 ? "That code has run out. Start again on the device." : err.message;
      result.classList.add("error");
      cancel.disabled = false;
    }
  });
  quickCheck.replaceChildren(
    h("p", {}, h("strong", {}, seen.device_name), ` asked from ${seen.address}, ${ago(seen.age_seconds)}.`),
    h("p", { class: "note" }, "Sign it in only if that's the device in front of you: it will be signed in as you."),
    h("div", { class: "form-actions" }, approve, cancel, result),
  );
  approve.focus();
}

// ---------- The strip ----------

const s = { timer: null, on: false, box: null, rows: new Map() };

export function watchForDevices() {
  forgetDevices();
  s.on = true;
  s.box = h("section", { class: "device-asks", "aria-label": "Devices to sign in", hidden: true });
  document.getElementById("frame").before(s.box);
  look();
}

export function forgetDevices() {
  s.on = false;
  clearTimeout(s.timer);
  s.box?.remove();
  s.box = null;
  s.rows.clear();
}

document.addEventListener("visibilitychange", () => {
  if (s.on && !document.hidden) look();
});

async function look() {
  clearTimeout(s.timer);
  const { box } = s;
  if (document.hidden) return;
  try {
    const waiting = await api("/auth/quick-connect/waiting");
    if (s.box === box) draw(waiting);
  } catch (err) {
    // Whatever page is open says that the session ended; the strip only stops asking.
    if (err instanceof SignedOut) return;
  }
  if (s.box === box) s.timer = setTimeout(look, POLL_MS);
}

// Adds the devices new since last time and takes away the ones gone, leaving the rest as they
// are, so a button isn't replaced while it's being pressed. One just answered goes by itself.
function draw(waiting) {
  for (const [code, row] of s.rows) {
    if (row.answered || waiting.some((w) => w.code === code)) continue;
    row.el.remove();
    s.rows.delete(code);
  }
  for (const w of waiting) {
    if (s.rows.has(w.code)) continue;
    const row = asking(w);
    s.rows.set(w.code, row);
    s.box.append(row.el);
    announce(`${w.device_name} wants to sign in as you. Its code is ${w.code.split("").join(" ")}.`);
  }
  s.box.hidden = s.rows.size === 0;
}

// One device that waits: its name and code, Sign in and Not me.
function asking(w) {
  const row = { answered: false };
  const said = h("p", { class: "device-said", role: "status" });
  const yes = h("button", { type: "button", "aria-label": `Sign it in: ${w.device_name}` }, "Sign it in");
  const no = h("button", { type: "button", class: "quiet", "aria-label": `Not me: turn away ${w.device_name}` }, "Not me");
  const answer = async (path, done) => {
    yes.disabled = no.disabled = true;
    row.answered = true;
    try {
      await api(`/auth/quick-connect/${path}`, { method: "POST", body: { code: w.code } });
      said.textContent = done;
    } catch (err) {
      if (err instanceof SignedOut) return;
      said.textContent = err.status === 404 ? "That code has run out. Start again on the device." : err.message;
    }
    words.remove();
    actions.remove();
    setTimeout(() => {
      row.el.remove();
      s.rows.delete(w.code);
      if (s.box) s.box.hidden = s.rows.size === 0;
    }, 6000);
  };
  yes.addEventListener("click", () => answer("approve", `Signed in “${w.device_name}” as you.`));
  no.addEventListener("click", () => answer("refuse", `Turned away. Nothing more from ${w.address} is shown to you for an hour.`));
  const words = h(
    "div",
    { class: "device-words" },
    h("p", {}, h("strong", {}, w.device_name), " wants to sign in as you. Do this only if it shows ", h("strong", { class: "device-code" }, spaced(w.code)), "."),
    h("p", { class: "note" }, `Asked from ${w.address}.`),
  );
  const actions = h("div", { class: "row-actions" }, yes, no);
  row.el = h("div", { class: "device-ask" }, words, actions, said);
  return row;
}
