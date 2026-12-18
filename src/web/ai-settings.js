// The AI page, for admins: every AI setting in one place. First what each AI feature uses now
// (the local AI on this server, OpenRouter outside it, or neither) and what leaves the server
// for it, then the local AI's settings and state, then OpenRouter's, with its own switch. The
// settings are the same ones, saved the same way, as when they were on Features and Outside
// services.

import { group } from "/web/forms.js";
import { SignedOut, announce, api, h } from "/web/lib.js";
import { stateLabel } from "/web/page-parts.js";
import { serviceSection } from "/web/services.js";

// Each engine in an admin's words, with its mark.
export const ENGINES = {
  local: ["have", "Local AI"],
  openrouter: ["have", "OpenRouter"],
  off: ["off", "Off"],
};

// What the page says first.
const INTRO =
  "Melete's AI features run on this server with the local AI, or at OpenRouter, an outside service. Where the local AI answers a feature, nothing leaves the server for it.";

// One row of the table: the feature, the engine it uses now, and what leaves the server for it.
export function featureRow(f) {
  const [mark, words] = ENGINES[f.engine] ?? ["off", f.engine];
  return h(
    "tr",
    {},
    h("th", { scope: "row" }, f.name),
    h("td", {}, stateLabel(mark, words), f.note ? h("p", { class: "note" }, f.note) : null),
    h("td", {}, f.sends),
  );
}

// What each feature uses now, as a table.
function featureTable(features) {
  return h(
    "div",
    { class: "table-wrap" },
    h(
      "table",
      { class: "data" },
      h("caption", { class: "visually-hidden" }, "What each AI feature uses now"),
      h("thead", {}, h("tr", {}, h("th", { scope: "col" }, "Feature"), h("th", { scope: "col" }, "Uses now"), h("th", { scope: "col" }, "What leaves the server"))),
      h("tbody", {}, features.map(featureRow)),
    ),
  );
}

// OpenRouter's own switch (MELETE_OPENROUTER): Turn off while it's on, Turn on while it's
// turned off with a key set. The key stays stored either way, so turning it on again needs
// nothing re-entered. Not offered while .env sets the switch; Remove it under the key still
// removes the key.
export function onOff(ctx, s) {
  const toggle = s.fields.find((f) => f.name === "MELETE_OPENROUTER");
  const key = s.fields.find((f) => f.input === "secret");
  if (!toggle || toggle.from === "environment") return null;
  const turningOn = !s.on && key?.set && toggle.value === "off";
  if (!s.on && !turningOn) return null;
  const result = h("p", { class: "form-result", role: "status" });
  const button = h("button", { type: "button", class: "quiet" }, `${turningOn ? "Turn on" : "Turn off"} ${s.name}`);
  button.addEventListener("click", async () => {
    button.disabled = true;
    result.classList.remove("error");
    result.textContent = "";
    try {
      const value = turningOn ? toggle.input.toggle.on : "off";
      const saved = await api(`/settings/services/${s.key}`, { method: "PUT", body: { values: { [toggle.name]: value } } });
      announce(`${s.name} turned ${saved.on ? "on" : "off"}`);
      ctx.reload(saved.on ? `${s.name} is on.` : `${s.name} is off. Nothing more is sent to it, and its key is kept for turning it on again.`);
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      result.textContent = err.message;
      result.classList.add("error");
      button.disabled = false;
    }
  });
  return h("div", { class: "form-actions" }, button, result);
}

export async function aiPage(ctx) {
  const [all, { features }] = await Promise.all([api("/settings/services"), api("/admin/local-ai")]);
  if (!ctx.current()) return [];
  const local = all.find((s) => s.key === "local_ai");
  const openrouter = all.find((s) => s.key === "openrouter");
  return [
    h("p", { class: "note" }, INTRO),
    group("What each feature uses", featureTable(features)),
    local && serviceSection(ctx, local, { heading: "h2" }),
    openrouter && serviceSection(ctx, openrouter, { heading: "h2", actions: onOff(ctx, openrouter) }),
  ];
}
