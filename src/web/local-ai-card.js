// The local AI's state, under its settings on the AI page: whether this build can run models, each
// model's files in the models folder and what's wrong with any that isn't ready, and how far the
// library's titles have their vectors. An admin places the files by hand, or, with downloading
// turned on, downloads them here from Helicon's release; only the exact files listed (by size and
// SHA-256) are loaded.

import { SignedOut, api, h, number, plural, size } from "/web/lib.js";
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

// One model: what it's for, its licence and where it comes from, and its files, with a button
// to download them when `download` is given and it isn't ready.
function modelSection(m, download) {
  const button = download && m.state !== "ready" ? h("div", { class: "form-actions" }, download(`/admin/local-ai/models/${encodeURIComponent(m.id)}/download`, `Download ${m.id}`)) : null;
  return h(
    "section",
    { class: "local-ai-model", "aria-label": m.id },
    h("h5", {}, m.id, " ", fileState(m.state)),
    h("p", {}, m.task),
    h("dl", { class: "kv" }, h("dt", {}, "Licence"), h("dd", {}, m.licence), h("dt", {}, "From"), h("dd", {}, m.attribution), h("dt", {}, "Speed here"), h("dd", {}, speed(m))),
    h("ul", { class: "local-ai-files" }, m.files.map(fileRow)),
    button,
  );
}

// The files of the models the features turned on need that aren't ready, each once.
function missing(view) {
  const files = new Map();
  for (const m of view.models.filter((m) => view.download.needed.includes(m.id))) {
    for (const f of m.files.filter((f) => f.state !== "ready")) files.set(f.name, f);
  }
  return [...files.values()];
}

// How the downloads stand: the file under way with its progress, what waits, and what failed.
function downloads(d) {
  const lines = [];
  if (d.current) {
    const { name, bytes, of } = d.current;
    lines.push(
      h("p", {}, "Downloading ", h("code", {}, name), `: ${size(bytes)} of ${size(of)}.`),
      h("progress", { max: of, value: bytes, "aria-label": `${name}: ${Math.floor((bytes / of) * 100)}% downloaded` }),
    );
  }
  if (d.waiting.length) lines.push(h("p", { class: "note" }, `${plural(d.waiting.length, "file waits", "files wait")} after it, one at a time.`));
  if (d.done.length && !d.current && !d.waiting.length) lines.push(h("p", {}, stateLabel("have", `${plural(d.done.length, "file", "files")} downloaded and checked, or already in place.`)));
  for (const f of d.failed) lines.push(h("p", { class: "error" }, h("code", {}, f.name), `: ${f.error}`));
  return lines;
}

// Downloading from Helicon's release: off, or what the features need and how it's going.
function downloadPart(view, download) {
  const d = view.download;
  if (!d.on) {
    return h("p", { class: "note" }, "Downloading is off. Turn on \u201cDownload models from Helicon's releases\u201d above to download the files here from the project's own releases on GitHub, or place them in models/ by hand.");
  }
  const files = missing(view);
  const bytes = files.reduce((sum, f) => sum + f.bytes, 0);
  let need;
  if (!d.needed.length) need = h("p", { class: "note" }, "No feature needs a model yet: turn the local AI and its features on above, or download a model below.");
  else if (!files.length) need = h("p", {}, stateLabel("have", "Every model the features turned on need is in place."));
  else need = h("div", { class: "form-actions" }, download("/admin/local-ai/download", `Download what the features turned on need (${plural(files.length, "file", "files")}, ${size(bytes)})`));
  return [
    h("p", { class: "note" }, `From Helicon's release ${d.release} on GitHub, one file at a time. GitHub sees this server's address and which files it asks for, nothing else. Each file is checked by size and SHA-256 before it's used; one that doesn't match is deleted.`),
    need,
    downloads(d),
  ];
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
function facts(view, download) {
  if (!view.built) {
    return [
      h("p", {}, stateLabel("off", "Not in this build")),
      h("p", { class: "note" }, "This copy of Melete was built without the local AI, so it can't run models: the release's -ai image has it (add compose.ai.yaml to COMPOSE_FILE in .env), and can also download the models' files from Helicon's releases. The files below are still checked."),
      view.models.map((m) => modelSection(m)),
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
    h("h5", {}, "Downloading"),
    downloadPart(view, download),
    view.models.map((m) => modelSection(m, view.download.on ? download : null)),
  ];
}

export function localAiCard(ctx) {
  const shown = h("div", { role: "status" });
  const again = h("button", { type: "button", class: "quiet" }, "Check again");
  let polling = null;
  // A button that starts a download, then shows how it stands.
  const download = (path, words) => {
    const button = h("button", { type: "button" }, words);
    button.addEventListener("click", async () => {
      button.disabled = true;
      try {
        await api(path, { method: "POST" });
        await load({ quiet: true });
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        button.disabled = false;
        if (button.nextElementSibling?.classList.contains("error")) button.nextElementSibling.remove();
        button.after(h("p", { class: "error", role: "alert" }, `Couldn't start: ${err.message}`));
      }
    });
    return button;
  };
  // `quiet`: no "Checking…" while it reads again, for the refreshes while files download.
  const load = async ({ quiet = false } = {}) => {
    clearTimeout(polling);
    again.disabled = true;
    if (!quiet) shown.replaceChildren(h("p", { class: "note" }, "Checking the models' files…"));
    try {
      const view = await api("/admin/local-ai");
      shown.replaceChildren(...[facts(view, download)].flat(Infinity));
      const busy = Boolean(view.download.current || view.download.waiting.length);
      // Read out once it's done, not at every refresh while files download.
      shown.setAttribute("aria-busy", String(busy));
      if (busy && shown.isConnected) polling = setTimeout(() => load({ quiet: true }), 2000);
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      shown.replaceChildren(h("p", { class: "error" }, `Couldn't check: ${err.message}`));
    } finally {
      again.disabled = false;
    }
  };
  again.addEventListener("click", () => load());
  load();
  return h("div", { class: "local-ai-card" }, h("h4", {}, "How it stands"), shown, h("div", { class: "form-actions" }, again));
}
