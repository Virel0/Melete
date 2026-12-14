// The local AI's state, under its settings on Features: whether this build can run models, each
// model's files in the models folder and what's wrong with any that isn't ready, and how far the
// library's titles have their vectors. An admin places the files by hand for now; only the
// exact files listed (by size and SHA-256) are loaded.

import { SignedOut, api, h, number, size } from "/web/lib.js";
import { stateLabel } from "/web/page-parts.js";

// Each file state in an admin's words, with its mark.
const FILE_STATES = {
  ready: ["have", "Ready"],
  missing: ["missing", "Not in the folder"],
  unreadable: ["failed", "Can't be read: check its permissions"],
  wrong_size: ["failed", "Not the listed size: another version, or a download cut short"],
  wrong_checksum: ["failed", "Not the listed file: the size is right but the SHA-256 isn't"],
};

const fileState = (state) => stateLabel(...(FILE_STATES[state] ?? ["failed", state]));

// One file of a model: its name and what it is, its state, and what it must be.
function fileRow(f) {
  return h(
    "li",
    { class: "local-ai-file" },
    h("p", {}, h("code", {}, f.name), " ", fileState(f.state)),
    h("p", { class: "note" }, `${f.what}. ${size(f.bytes)} (${number.format(f.bytes)} bytes), SHA-256 `, h("code", { class: "local-ai-sum" }, f.sha256), "."),
  );
}

// How long a model took on this server, per item, from the last time it ran.
function speed(m) {
  const each = (t) => (t.millis / t.items < 10 ? (t.millis / t.items).toFixed(1) : number.format(Math.round(t.millis / t.items)));
  const lines = m.timings.map((t) =>
    t.task === "title"
      ? `Reading a title: ${each(t)} ms each, the last time it read ${number.format(t.items)} ${t.items === 1 ? "title" : "titles"}.`
      : `Reading a search's description: ${each(t)} ms, the last search.`,
  );
  return lines.length ? lines.map((line) => h("p", {}, line)) : h("p", { class: "note" }, "Not measured on this server yet: it hasn't run.");
}

// One model: what it's for, its licence and where it comes from, and its files.
function modelSection(m) {
  return h(
    "section",
    { class: "local-ai-model", "aria-label": m.id },
    h("h5", {}, m.id, " ", fileState(m.state)),
    h("p", {}, m.task),
    h("dl", { class: "kv" }, h("dt", {}, "Licence"), h("dd", {}, m.licence), h("dt", {}, "From"), h("dd", {}, m.attribution), h("dt", {}, "Speed here"), h("dd", {}, speed(m))),
    h("ul", { class: "local-ai-files" }, m.files.map(fileRow)),
  );
}

// How far the library's titles have their vectors, in words.
function progress(view) {
  const { titles, embedded } = view.titles;
  if (!titles) return "No titles are matched on TMDB yet, so there's nothing to read.";
  if (embedded >= titles) return `All ${number.format(titles)} titles matched on TMDB have their vectors.`;
  const left = `${number.format(embedded)} of ${number.format(titles)} titles matched on TMDB have their vectors`;
  if (!view.on) return `${left}. Turn the local AI on to read the rest.`;
  // Titles are read by the text encoder alone; another model's files don't hold them up.
  if (view.models.some((m) => m.id.startsWith("text-encoder-") && m.state !== "ready")) return `${left}. The rest wait for the text encoder's files.`;
  return `${left}. The rest are read in the background, a few at a time, and never while a video is converted.`;
}

// What's known, from the server's answer.
function facts(view) {
  if (!view.built) {
    return [
      h("p", {}, stateLabel("off", "Not in this build")),
      h("p", { class: "note" }, "This copy of Melete was built without the local AI, so it can't run models: the release's -ai image has it (add compose.ai.yaml to COMPOSE_FILE in .env). The files below are still checked."),
      view.models.map(modelSection),
    ];
  }
  return [
    h(
      "dl",
      { class: "kv" },
      h("dt", {}, "Running"),
      h("dd", {}, view.on ? stateLabel("have", "On") : stateLabel("off", "Off")),
      h("dt", {}, "Cores it may use"),
      h("dd", {}, number.format(view.threads)),
      h("dt", {}, "Titles"),
      h("dd", {}, progress(view)),
    ),
    h("p", { class: "note" }, "Each model's files go in the data folder, under models/, with the names below."),
    view.models.map(modelSection),
  ];
}

export function localAiCard(ctx) {
  const shown = h("div", { role: "status" });
  const again = h("button", { type: "button", class: "quiet" }, "Check again");
  const load = async () => {
    again.disabled = true;
    shown.replaceChildren(h("p", { class: "note" }, "Checking the models' files…"));
    try {
      shown.replaceChildren(...facts(await api("/admin/local-ai")).flat());
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      shown.replaceChildren(h("p", { class: "error" }, `Couldn't check: ${err.message}`));
    } finally {
      again.disabled = false;
    }
  };
  again.addEventListener("click", load);
  load();
  return h("div", { class: "local-ai-card" }, h("h4", {}, "How it stands"), shown, h("div", { class: "form-actions" }, again));
}
