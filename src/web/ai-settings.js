// The AI page, for admins: every AI setting in one place. First what each AI feature uses now
// (the local AI on this server, OpenRouter outside it, or neither) and what leaves the server
// for it, then the local AI's settings and state, then OpenRouter's, with its own way to turn
// it off. The settings are the same ones, saved the same way, as when they were on Features
// and Outside services.

import { confirmInline, group } from "/web/forms.js";
import { announce, api, h } from "/web/lib.js";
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

// OpenRouter's off switch: removing its key, which takes its model with it, so nothing more is
// sent there. Only while it's on with a key saved here; one from .env is changed there.
export function turnOff(ctx, s) {
  const key = s.fields.find((f) => f.input === "secret");
  if (!s.on || key?.from !== "settings") return null;
  const actions = h("div", { class: "form-actions" });
  const button = h("button", { type: "button", class: "quiet" }, `Turn off ${s.name}`);
  button.addEventListener("click", () =>
    confirmInline(actions, {
      question: `Turn off ${s.name}? Its API key is removed, so turning it on again needs the key.`,
      confirm: "Turn off",
      run: async () => {
        await api(`/settings/services/${s.key}`, { method: "PUT", body: { values: { [key.name]: null } } });
        announce(`${s.name} turned off`);
        ctx.reload(`${s.name} is off. Nothing more is sent to it.`);
      },
    }),
  );
  actions.append(button);
  return actions;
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
    openrouter && serviceSection(ctx, openrouter, { heading: "h2", actions: turnOff(ctx, openrouter) }),
  ];
}
