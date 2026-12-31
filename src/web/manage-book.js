// A book's, audiobook's or comic series' page in Manage (#/admin/books/title/{id}, the id the
// library gives it): its header (cover, monitoring, state, author, library, size), what can be
// done with it (Search, Search and choose, a comic's Chapters, Open in Books, Take off the list),
// how the last search went, the wanted volumes that aren't here, its downloads, and its files
// with why any can't be opened.

import { confirmInline } from "/web/forms.js";
import { announce, api, h, number, plural, size } from "/web/lib.js";
import { emptyState, stateLabel } from "/web/page-parts.js";
import { monitorSwitch } from "/web/manage-parts.js";
import { searchAndChoose, searchAndGrab } from "/web/manage-search.js";
import { chaptersButton } from "/web/wanted-books.js";
import { art } from "/web/cards.js";
import { drawnArt } from "/web/drawn-art.js";
import { checking, copyingBar } from "/web/progress.js";

export const KIND_WORDS = { book: "Book", comic: "Comic", manga: "Manga", audiobook: "Audiobook" };
const DOWNLOAD_STATES = { downloading: "Downloading", completed: "On the download server", transferring: "Copying home", failed: "Failed" };

export const bookHref = (t) => `#/admin/books/title/${t.id}`;

// Its cover: from its files, else the wanted book's own, else its title drawn, as it is when a
// cover won't load.
export function bookCover(t) {
  const src = t.cover !== null ? `/api/v1/books/editions/${t.cover}/cover.jpg` : t.wanted_cover ? `/api/v1/wanted/books/${t.wanted_book_id}/cover` : null;
  const cover = art(src, t.title);
  const img = cover.querySelector("img");
  img?.addEventListener("error", () => img.replaceWith(drawnArt(t.title, { named: true })), { once: true });
  return cover;
}

// Where it stands, for the key's marks and in words: { mark, words }.
export function bookStands(t) {
  const here = t.volumes ? `${plural(t.volumes, "volume", "volumes")} here` : null;
  const lacks = t.missing ? `${number.format(t.missing)} missing` : null;
  if (t.state === "downloading") return { mark: "coming", words: ["On its way", here].filter(Boolean).join(", ") };
  if (t.state === "missing") return { mark: "missing", words: [here, lacks ?? (here ? "looking for more" : null)].filter(Boolean).join(", ") || "Missing" };
  if (t.state === "unmonitored") return { mark: "off", words: here ? `Not monitored, ${here}` : "Not monitored" };
  return { mark: "have", words: here ?? "In the library" };
}

export function bookState(t) {
  const { mark, words } = bookStands(t);
  return stateLabel(mark, t.problems ? `${words}, ${plural(t.problems, "file", "files")} can't be opened` : words);
}

// Volumes in a row as a range: ["1","2","3","7"] → "1 to 3, 7".
export function volumeRuns(volumes) {
  const runs = [];
  for (const text of volumes) {
    const n = Number(text);
    const last = runs.at(-1);
    if (last && Number.isInteger(n) && n === last.to + 1) last.to = n;
    else runs.push({ from: n, to: n });
  }
  return runs.map((r) => (r.from === r.to ? String(r.from) : r.to === r.from + 1 ? `${r.from}, ${r.to}` : `${r.from} to ${r.to}`)).join(", ");
}

export async function bookPage(ctx) {
  const found = await api(`/manage/books/titles/${encodeURIComponent(ctx.id ?? "")}`).catch((err) => {
    if (err.status === 404) return null;
    throw err;
  });
  if (!ctx.current()) return [];
  if (!found) {
    return [h("h1", {}, "Not found"), emptyState("Books has no such title. It may have been taken off the list.", { href: "#/admin/books/library", label: "Go to Books" })];
  }
  const { title: t } = found;
  const wanted = t.monitored !== null;
  const downloads = wanted ? await api("/downloads") : [];
  if (!ctx.current()) return [];
  ctx.setTitle?.(t.title);
  const mine = downloads.filter((d) => d.state !== "imported" && !d.superseded_by && (t.wanted_book_id !== null ? d.wanted_book_id === t.wanted_book_id : d.wanted_comic_id === t.wanted_comic_id));
  return [
    header(ctx, found, wanted),
    found.missing_volumes.length ? [h("h2", { class: "part" }, "Missing volumes"), h("p", {}, `${volumeRuns(found.missing_volumes)}${t.missing > found.missing_volumes.length ? " and more" : ""}.`)] : null,
    wanted ? [h("h2", { class: "part" }, "Downloads"), downloadRows(mine)] : null,
    h("h2", { class: "part" }, "Files"),
    fileTable(found.files, wanted),
  ];
}

// A message from the server as a sentence.
const sentence = (text) => `${text[0].toUpperCase()}${text.slice(1)}${/[.!?]$/.test(text) ? "" : "."}`;

function header(ctx, found, wanted) {
  const { title: t, files, progress } = found;
  const said = h("p", { class: "form-result", role: "status" });
  const panel = h("div", { class: "title-panel" });
  const change = (action) =>
    api("/manage/books/selection", {
      method: "POST",
      body: { action, books: t.wanted_book_id === null ? [] : [t.wanted_book_id], comics: t.wanted_comic_id === null ? [] : [t.wanted_comic_id] },
    });
  const monitor = wanted ? monitorSwitch({ ctx, label: `Monitor ${t.title}`, on: t.monitored, shown: true, said, change: (on) => change(on ? "monitor" : "unmonitor") }) : null;
  const facts = [
    ["Kind", KIND_WORDS[t.kind]],
    t.author ? ["Author", t.author] : null,
    ["Library", t.libraries.join(", ") || "—"],
    ["Size", t.size ? size(t.size) : "Nothing on disk"],
  ].filter(Boolean);
  const how = progress?.message && t.state !== "in_library" ? h("p", { class: "note" }, sentence(progress.message)) : null;
  return [
    h(
      "div",
      { class: "manage-head" },
      bookCover(t),
      h(
        "div",
        { class: "manage-head-facts" },
        h("div", { class: "title-line" }, h("h1", {}, t.title), monitor),
        h("p", { class: "title-state" }, bookState(t)),
        how,
        wanted ? null : h("p", { class: "note" }, "Not on the wanted list, so Melete doesn't look for ", t.volumes ? "its other volumes. " : "it. ", h("a", { href: "#/admin/books/add" }, "Add it under Add new")),
        h("dl", { class: "kv" }, facts.map(([k, val]) => [h("dt", {}, k), h("dd", {}, val)])),
        toolbar(ctx, t, { files, wanted, panel, said, change }),
        said,
      ),
    ),
    panel,
  ];
}

function toolbar(ctx, t, { files, wanted, panel, said, change }) {
  const bar = h("div", { class: "row-actions title-actions" });
  const readable = t.kind === "audiobook" ? null : files.find((f) => !f.problem);
  const buttons = [];
  if (wanted) {
    const path = t.wanted_book_id !== null ? `/wanted/books/${t.wanted_book_id}` : `/wanted/comics/${t.wanted_comic_id}`;
    const ask = { path: `${path}/search`, label: t.title };
    const search = h("button", { type: "button" }, "Search");
    search.addEventListener("click", async () => {
      search.disabled = true;
      await searchAndGrab(ctx, ask, said);
      search.disabled = false;
    });
    const choose = h("button", { type: "button", class: "quiet" }, "Search and choose");
    choose.addEventListener("click", () => {
      const box = h("section", { class: "choose-box", "aria-label": "Search and choose" });
      panel.replaceChildren(box);
      searchAndChoose(ctx, ask, box);
    });
    buttons.push(search, choose);
    if (t.wanted_comic_id !== null) buttons.push(chaptersButton(ctx, { id: t.wanted_comic_id, title: t.title }, panel));
  }
  if (readable) buttons.push(h("a", { class: "button quiet", href: `#/books/title/${readable.id}` }, "Open in Books"));
  if (wanted) {
    const off = h("button", { type: "button", class: "quiet" }, "Take off the list…");
    off.addEventListener("click", () =>
      confirmInline(bar, {
        question: `Take ${t.title} off the wanted list? Melete stops looking for it; its files in the library stay, and it can be added again.`,
        confirm: "Take off",
        run: async () => {
          await change("remove");
          announce(`Took ${t.title} off the wanted list`);
          location.hash = "#/admin/books/library";
        },
      }),
    );
    buttons.push(off);
  }
  bar.append(...buttons);
  return bar;
}

function downloadRows(downloads) {
  if (!downloads.length) return h("p", { class: "status" }, "Nothing on its way.");
  const words = (d) => (checking(d) ? "Checking it's the right title" : `${DOWNLOAD_STATES[d.state] ?? d.state}${d.state === "downloading" ? ` ${Math.round(d.progress)}%` : ""}`);
  return [
    h(
      "ul",
      { class: "rows" },
      downloads.map((d) =>
        h(
          "li",
          {},
          h(
            "div",
            {},
            h("span", { class: "path" }, d.title),
            h("p", {}, d.state === "failed" ? stateLabel("failed", `Failed${d.message ? `: ${d.message}` : ""}`) : stateLabel("coming", words(d))),
            d.state === "transferring" && d.copied ? copyingBar(d.title, d.copied) : null,
          ),
        ),
      ),
    ),
    h("p", { class: "note" }, h("a", { href: "#/admin/books/activity" }, "Remove or search again under Activity")),
  ];
}

function fileTable(files, wanted) {
  if (!files.length) return emptyState(wanted ? "Not in the library yet. Once it's grabbed and imported, its files show here." : "No files.");
  const cell = (label, content, cls = null) => h("td", { "data-label": label, class: cls }, content);
  return h(
    "div",
    { class: "table-wrap stacks" },
    h(
      "table",
      { class: "data" },
      h("caption", { class: "visually-hidden" }, "Files"),
      h("thead", {}, h("tr", {}, ["File", "Library", "Format", "Opens", "Size"].map((c) => h("th", { scope: "col", class: c === "Size" ? "r" : null }, c)))),
      h(
        "tbody",
        {},
        files.map((f) =>
          h(
            "tr",
            {},
            h("th", { scope: "row" }, h("span", { class: "path" }, f.path)),
            cell("Library", f.library),
            cell("Format", f.format === "images" ? "Folder of pages" : f.format.toUpperCase()),
            cell("Opens", f.problem ? stateLabel("failed", sentence(f.problem)) : stateLabel("have", "Yes")),
            cell("Size", size(f.size), "r"),
          ),
        ),
      ),
    ),
  );
}
