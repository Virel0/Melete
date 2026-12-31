// Manage, Books, Library: every comic series, book and audiobook held or wanted (GET
// /manage/books/titles), as posters or a table, the way the other services' libraries are. Above
// it, what needs attention and a toolbar (search, sort, kind, library, Search all missing, select
// several); then the filters, each with its count, and the key to the state marks. What's shown
// is kept in the address, without adding history entries. A title opens its page (manage-book.js).

import { confirmInline } from "/web/forms.js";
import { SignedOut, announce, api, h, number, plural, size } from "/web/lib.js";
import { clip, emptyState, failed, placeholders, stateKey } from "/web/page-parts.js";
import { attentionStrip } from "/web/manage-parts.js";
import { bookCover, bookHref, bookState, KIND_WORDS } from "/web/manage-book.js";
import { searchMissing } from "/web/wanted-missing.js";

const PAGE_SIZE = 100;
// Titles changed by one request at most, and fetched at once when selecting all shown.
const BATCH = 500;
const ALL_PAGE = 200;

const SHOWS = [
  ["", "All", "all"],
  ["missing", "Missing", "missing"],
  ["downloading", "Downloading", "downloading"],
  ["unmonitored", "Not monitored", "unmonitored"],
  ["wanted", "Wanted", "wanted"],
  ["problems", "Can't be opened", "problems"],
];
const SORTS = [
  ["title", "Title"],
  ["author", "Author"],
  ["newest", "Newest"],
  ["size", "Size"],
];
const KINDS = [
  ["", "Everything"],
  ["books", "Books"],
  ["comics", "Comics and manga"],
  ["audiobooks", "Audiobooks"],
];
const VIEWS = [
  ["posters", "Posters"],
  ["table", "Table"],
];
const known = (choices, key) => (choices.some(([k]) => k === key) ? key : choices[0][0]);

export async function booksLibrary(ctx) {
  const p = ctx.params;
  const [libraries, runs] = await Promise.all([api("/libraries").catch(() => []), api("/missing-searches").catch(() => [])]);
  if (!ctx.current()) return [];
  const v = {
    ctx,
    show: known(SHOWS, p.get("show")),
    sort: known(SORTS, p.get("sort")),
    kind: known(KINDS, p.get("kind")),
    view: known(VIEWS, p.get("view")),
    library: p.get("library") ?? "",
    q: p.get("q") ?? "",
    libraries: libraries.filter((l) => ["books", "audiobooks", "comics"].includes(l.kind)).map((l) => l.name),
    latestRun: runs.find((r) => r.area === "books") ?? null,
    items: [],
    total: 0,
    loads: 0,
    selecting: false,
    chosen: new Map(),
  };
  v.filters = h("div", { class: "filters", role: "group", "aria-label": "Show" });
  v.count = h("p", { class: "status", "aria-live": "polite" });
  v.list = h("div", { class: "library-list" }, placeholders("books", { kind: v.view === "table" ? "rows" : "cards" }));
  v.more = h("div", { class: "more" });
  v.runs = h("div", { class: "library-runs" });
  v.bar = h("div", { class: "selection-bar", hidden: true });
  const parts = [h("h1", {}, "Books"), attentionStrip(ctx.findings), toolbar(v), v.runs, v.bar, v.filters, v.count, v.list, v.more, stateKey(["have", "coming", "missing", "off"])];
  load(v, 0);
  return parts;
}

// ---------- What's above the list ----------

function picker(v, id, name, choices, key) {
  const select = h("select", { id }, choices.map(([k, label]) => h("option", { value: k, selected: k === v[key] }, label)));
  select.addEventListener("change", () => {
    v[key] = select.value;
    again(v);
  });
  return { select, box: h("div", {}, h("label", { for: id }, name), select) };
}

function toolbar(v) {
  const search = h("input", { id: "books-search", type: "search", value: v.q, autocomplete: "off", spellcheck: "false" });
  let typing;
  search.addEventListener("input", () => {
    clearTimeout(typing);
    typing = setTimeout(() => {
      if (!v.ctx.current() || search.value.trim() === v.q) return;
      v.q = search.value.trim();
      again(v);
    }, 300);
  });
  const sort = picker(v, "books-sort", "Sort by", SORTS, "sort");
  const kind = picker(v, "books-kind", "Kind", KINDS, "kind");
  const library = v.libraries.length > 1 ? picker(v, "books-library", "Library", [["", "Every library"], ...v.libraries.map((n) => [n, n])], "library") : null;
  v.cleared = () => {
    v.q = v.show = v.kind = v.library = "";
    search.value = kind.select.value = "";
    if (library) library.select.value = "";
    again(v);
    search.focus();
  };
  const views = h(
    "div",
    { class: "segmented", role: "group", "aria-label": "View" },
    VIEWS.map(([key, name]) => {
      const b = h("button", { type: "button", class: "quiet", "aria-pressed": String(v.view === key) }, name);
      b.addEventListener("click", () => {
        v.view = key;
        for (const other of views.querySelectorAll("button")) other.setAttribute("aria-pressed", String(other === b));
        remember(v);
        draw(v);
      });
      return b;
    }),
  );
  const select = h("button", { type: "button", class: "quiet", "aria-pressed": "false" }, "Select");
  select.addEventListener("click", () => {
    v.selecting = !v.selecting;
    select.setAttribute("aria-pressed", String(v.selecting));
    select.textContent = v.selecting ? "Done selecting" : "Select";
    v.chosen.clear();
    v.bar.hidden = !v.selecting;
    drawBar(v);
    draw(v);
  });
  const missing = h("button", { type: "button", class: "quiet" }, "Search all missing…");
  missing.addEventListener("click", () => {
    v.runs.replaceChildren(searchMissing(v.ctx, "books", v.latestRun));
    v.runs.querySelector("button:not([hidden])")?.focus();
  });
  return h(
    "div",
    { class: "toolbar library-toolbar" },
    h("div", {}, h("label", { for: "books-search" }, "Search titles and authors"), search),
    sort.box,
    kind.box,
    library?.box,
    h("div", { class: "library-actions" }, views, select, missing),
  );
}

function drawFilters(v, counts) {
  v.filters.replaceChildren(
    ...SHOWS.map(([key, name, counted]) => {
      const b = h("button", { type: "button", class: "quiet", "aria-pressed": String(v.show === key) }, name, h("span", { class: "count" }, number.format(counts[counted])));
      b.addEventListener("click", () => {
        v.show = key;
        again(v).then(() => v.filters.querySelector('[aria-pressed="true"]')?.focus());
      });
      return b;
    }),
  );
}

// ---------- Selecting several ----------

const onList = (t) => t.monitored !== null;

// What can be done with those ticked: only titles on the wanted list can change.
function drawBar(v, said = "") {
  const n = v.chosen.size;
  const status = h("p", { class: "selected-count", role: "status" }, said || (n ? `${plural(n, "title", "titles")} selected` : "Select wanted titles to change them."));
  const actions = h("div", { class: "row-actions" });
  const run = async (action, words) => {
    for (const b of v.bar.querySelectorAll("button")) b.disabled = true;
    const chosen = [...v.chosen.values()];
    let changed = 0;
    try {
      for (let from = 0; from < chosen.length; from += BATCH) {
        const some = chosen.slice(from, from + BATCH);
        const ids = (key) => some.map((t) => t[key]).filter((id) => id !== null);
        const body = { action, books: ids("wanted_book_id"), comics: ids("wanted_comic_id") };
        changed += (await api("/manage/books/selection", { method: "POST", body })).changed;
      }
    } catch (err) {
      if (err instanceof SignedOut) return v.ctx.signedOut();
      drawBar(v, `Not all were changed. ${err.message}`);
      return;
    }
    v.chosen.clear();
    const done = changed ? words(plural(changed, "title", "titles")) : "They were so already.";
    drawBar(v, done);
    announce(done);
    await load(v, 0);
  };
  const button = (name, onclick) => h("button", { type: "button", class: "quiet", disabled: n === 0, onclick }, name);
  actions.append(
    button("Monitor", () => run("monitor", (x) => `Looking for ${x} again.`)),
    button("Stop monitoring", () => run("unmonitor", (x) => `Stopped looking for ${x}.`)),
    button("Take off the list…", () =>
      confirmInline(actions, {
        question: `Take ${plural(n, "title", "titles")} off the wanted list? Melete stops looking for ${n === 1 ? "it" : "them"}; files in the library stay, and ${n === 1 ? "it" : "they"} can be added again.`,
        confirm: "Take off",
        run: () => run("remove", (x) => `Took ${x} off the wanted list.`),
      }),
    ),
  );
  const all = h("button", { type: "button", class: "quiet", disabled: v.total === 0 }, "Select all shown");
  all.addEventListener("click", async () => {
    all.disabled = true;
    try {
      await selectAll(v);
    } catch (err) {
      if (err instanceof SignedOut) return v.ctx.signedOut();
      drawBar(v, `Couldn't select them all. ${err.message}`);
    }
  });
  const none = h("button", { type: "button", class: "quiet", disabled: n === 0, onclick: () => (v.chosen.clear(), drawBar(v), draw(v)) }, "Clear");
  v.bar.replaceChildren(status, h("div", { class: "row-actions" }, all, none), actions);
}

// Every wanted title the filters show, not only those drawn. A change of filter meanwhile leaves
// the selection as it was.
async function selectAll(v) {
  const mine = v.loads;
  const found = [];
  for (let offset = 0, total = 1; offset < total; offset += ALL_PAGE) {
    const page = await api(`/manage/books/titles?${query(v, { limit: ALL_PAGE, offset })}`);
    if (!v.ctx.current() || mine !== v.loads) return;
    found.push(...page.items);
    total = page.total;
  }
  for (const t of found.filter(onList)) v.chosen.set(t.id, t);
  drawBar(v, v.chosen.size ? "" : "None of them is on the wanted list, so there's nothing to change.");
  draw(v);
}

function tick(v, t) {
  if (!v.selecting) return null;
  if (!onList(t)) return h("span", { class: "tick-none" });
  const box = h("input", { type: "checkbox", "aria-label": `Select ${t.title}`, checked: v.chosen.has(t.id) });
  box.addEventListener("change", () => {
    if (box.checked) v.chosen.set(t.id, t);
    else v.chosen.delete(t.id);
    drawBar(v);
  });
  return box;
}

// ---------- The list ----------

function query(v, extra) {
  const q = new URLSearchParams({ sort: v.sort, ...extra });
  for (const key of ["show", "kind", "library", "q"]) if (v[key]) q.set(key, v[key]);
  return q;
}

function remember(v) {
  const next = new URLSearchParams();
  for (const key of ["show", "kind", "library", "q"]) if (v[key]) next.set(key, v[key]);
  if (v.sort !== "title") next.set("sort", v.sort);
  if (v.view !== "posters") next.set("view", v.view);
  history.replaceState(history.state, "", `#/admin/books/library${next.toString() ? `?${next}` : ""}`);
}

// What's shown changed: the list starts from the top, and the address says so.
function again(v) {
  remember(v);
  return load(v, 0);
}

async function load(v, offset) {
  const mine = ++v.loads;
  try {
    const page = await api(`/manage/books/titles?${query(v, { limit: PAGE_SIZE, offset })}`);
    if (!v.ctx.current() || mine !== v.loads) return;
    v.items = offset ? [...v.items, ...page.items] : page.items;
    v.total = page.total;
    drawFilters(v, page.counts);
    if (v.selecting && !v.chosen.size && !offset) drawBar(v, v.bar.querySelector(".selected-count")?.textContent);
    const narrowed = Boolean(v.show || v.kind || v.library || v.q);
    v.count.textContent = page.total ? `${plural(page.total, "title", "titles")}${narrowed ? " shown" : ""}.` : "";
    if (page.total) draw(v);
    else v.list.replaceChildren(empty(v, narrowed));
    const left = page.total - v.items.length;
    const next = h("button", { type: "button", class: "quiet", onclick: () => ((next.disabled = true), load(v, v.items.length)) }, `Show more (${number.format(left)} left)`);
    v.more.replaceChildren(...(left > 0 ? [next] : []));
    if (offset) v.list.querySelectorAll("a.title-link")[offset]?.focus();
  } catch (err) {
    if (err instanceof SignedOut) return v.ctx.signedOut();
    if (!v.ctx.current() || mine !== v.loads) return;
    v.count.textContent = "";
    v.more.replaceChildren();
    v.list.replaceChildren(failed("the books", err, () => load(v, offset)));
  }
}

function empty(v, narrowed) {
  if (v.show === "problems" && !v.q) return emptyState("Every file can be opened.");
  if (v.show === "missing" && !v.q) return emptyState("Nothing that's looked for is missing.");
  if (narrowed) return emptyState(`Nothing matches${v.q ? ` “${v.q}”` : ""}.`, { label: "Clear search and filters", onclick: v.cleared });
  return emptyState("No books, audiobooks or comics yet. They appear here once a scan finds them or they're wanted.", { href: "#/admin/books/add", label: "Add new" });
}

function draw(v) {
  if (!v.items.length) return;
  v.list.replaceChildren(v.view === "table" ? table(v) : posters(v));
}

const link = (t) => h("a", { href: bookHref(t), class: "title-link" }, clip(t.title));

function posters(v) {
  return h(
    "ul",
    { class: "grid library-grid" },
    v.items.map((t) =>
      h("li", { class: "library-card" }, tick(v, t), bookCover(t), link(t), h("span", { class: "meta clip" }, [KIND_WORDS[t.kind], t.author].filter(Boolean).join(", ")), bookState(t)),
    ),
  );
}

function table(v) {
  const cell = (label, content, extra = {}) => h("td", { "data-label": label, ...extra }, content);
  const heads = ["Title", "Author", "Kind", "State", "Monitored", "Library", "Size"];
  return h(
    "div",
    { class: "table-wrap stacks" },
    h(
      "table",
      { class: "data" },
      h("caption", { class: "visually-hidden" }, `Books: ${plural(v.total, "title", "titles")}`),
      h("thead", {}, h("tr", {}, v.selecting ? h("th", { scope: "col" }, h("span", { class: "visually-hidden" }, "Selected")) : null, heads.map((x) => h("th", { scope: "col", class: x === "Size" ? "r" : null }, x)))),
      h(
        "tbody",
        {},
        v.items.map((t) =>
          h(
            "tr",
            {},
            v.selecting ? h("td", { class: "tick" }, tick(v, t)) : null,
            h("th", { scope: "row" }, link(t)),
            cell("Author", t.author ?? "—"),
            cell("Kind", KIND_WORDS[t.kind]),
            cell("State", bookState(t)),
            cell("Monitored", t.monitored === null ? "Not wanted" : t.monitored ? "Yes" : "No"),
            cell("Library", t.libraries.join(", ") || "—"),
            cell("Size", t.size ? size(t.size) : "—", { class: "r" }),
          ),
        ),
      ),
    ),
  );
}
