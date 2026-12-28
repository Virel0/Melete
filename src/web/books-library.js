// Manage, Books, Library: what the books, audiobooks and comics libraries hold (GET
// /manage/books): each comic series, and each book and audiobook, with its files and why any
// can't be opened, so an admin sees why one isn't on the shelf. What's shown (filter, search,
// sort) is kept in the address, without adding history entries.

import { SignedOut, api, h, metaRow, number, plural, size } from "/web/lib.js";
import { emptyState, failed, placeholders } from "/web/page-parts.js";
import { attentionStrip } from "/web/manage-parts.js";
import { picture } from "/web/requests-row.js";

const PAGE_SIZE = 50;
const SHOWS = [
  ["", "All", "all"],
  ["books", "Books", "books"],
  ["comics", "Comics and manga", "comics"],
  ["audiobooks", "Audiobooks", "audiobooks"],
  ["problems", "Can't be opened", "problems"],
];
const SORTS = [
  ["title", "Title"],
  ["newest", "Newest"],
  ["size", "Size"],
];
const KINDS = { book: "Book", comic: "Comic", manga: "Manga", audiobook: "Audiobook" };

// Why a file can't be opened, as a sentence.
const why = (problem) => `${problem[0].toUpperCase()}${problem.slice(1)}.`;

function row(t) {
  const reads = t.kind === "audiobook" ? null : t.files.find((f) => !f.problem);
  const bad = t.files.filter((f) => f.problem);
  return h(
    "li",
    { class: "pictured" },
    picture({ kind: t.kind, poster: t.cover === null ? null : `/api/v1/books/editions/${t.cover}/cover.jpg` }),
    h(
      "div",
      {},
      h("strong", {}, t.title),
      metaRow([KINDS[t.kind], t.author ? `by ${t.author}` : null, plural(t.files.length, "file", "files"), size(t.size)]),
      bad.length === 1 ? h("p", { class: "error" }, why(bad[0].problem)) : bad.length ? h("p", { class: "error" }, `${number.format(bad.length)} of its files can't be opened.`) : null,
      h(
        "details",
        {},
        h("summary", {}, "Files"),
        h(
          "ul",
          { class: "book-files" },
          t.files.map((f) =>
            h(
              "li",
              {},
              h("span", { class: "path" }, f.path),
              h("p", { class: "note" }, `${f.library}, ${f.format === "images" ? "a folder of pages" : f.format.toUpperCase()}, ${size(f.size)}`),
              f.problem ? h("p", { class: "error" }, why(f.problem)) : null,
            ),
          ),
        ),
      ),
    ),
    reads && t.files.length === 1 ? h("div", { class: "row-actions" }, h("a", { href: `#/books/${reads.id}`, "aria-label": `Read ${t.title}` }, "Read")) : null,
  );
}

export async function booksLibrary(ctx) {
  const p = ctx.params;
  const v = {
    show: SHOWS.some(([key]) => key === p.get("show")) ? p.get("show") : "",
    sort: SORTS.some(([key]) => key === p.get("sort")) ? p.get("sort") : "title",
    q: p.get("q") ?? "",
    items: [],
    loads: 0,
  };
  const filters = h("div", { class: "filters", role: "group", "aria-label": "Show" });
  const count = h("p", { class: "status", "aria-live": "polite" });
  const list = h("div", { class: "library-list" }, placeholders("books", { kind: "rows" }));
  const more = h("div", { class: "more" });

  const search = h("input", { id: "books-search", type: "search", value: v.q, autocomplete: "off", spellcheck: "false" });
  let typing;
  search.addEventListener("input", () => {
    clearTimeout(typing);
    typing = setTimeout(() => {
      if (!ctx.current() || search.value.trim() === v.q) return;
      v.q = search.value.trim();
      again();
    }, 300);
  });
  const sorter = h("select", { id: "books-sort" }, SORTS.map(([key, name]) => h("option", { value: key, selected: key === v.sort }, name)));
  sorter.addEventListener("change", () => {
    v.sort = sorter.value;
    again();
  });

  function query(extra) {
    const q = new URLSearchParams({ sort: v.sort, limit: PAGE_SIZE, ...extra });
    if (v.show) q.set("show", v.show);
    if (v.q) q.set("q", v.q);
    return q;
  }

  // What's shown changed: the list starts from the top, and the address says so.
  function again() {
    const next = new URLSearchParams();
    if (v.show) next.set("show", v.show);
    if (v.q) next.set("q", v.q);
    if (v.sort !== "title") next.set("sort", v.sort);
    history.replaceState(history.state, "", `#/admin/books/library${next.toString() ? `?${next}` : ""}`);
    load(0);
  }

  function clear() {
    v.show = v.q = "";
    search.value = "";
    again();
    search.focus();
  }

  function draw(page) {
    filters.replaceChildren(
      ...SHOWS.map(([key, name, counted]) => {
        const b = h("button", { type: "button", class: "quiet", "aria-pressed": String(v.show === key) }, name, h("span", { class: "count" }, number.format(page.counts[counted])));
        b.addEventListener("click", () => {
          v.show = key;
          again();
          filters.querySelector('[aria-pressed="true"]')?.focus();
        });
        return b;
      }),
    );
    const narrowed = Boolean(v.show || v.q);
    count.textContent = page.total ? `${plural(page.total, "title", "titles")}${narrowed ? " shown" : ""}.` : "";
    if (!page.total) {
      list.replaceChildren(
        v.show === "problems" && !v.q
          ? emptyState("Every file can be opened.")
          : narrowed
            ? emptyState(`Nothing matches${v.q ? ` “${v.q}”` : ""}.`, { label: "Clear search and filters", onclick: clear })
            : emptyState("No books, audiobooks or comics yet. They appear here once a scan finds them."),
      );
    } else {
      list.replaceChildren(h("ul", { class: "rows" }, v.items.map(row)));
    }
    const left = page.total - v.items.length;
    more.replaceChildren(
      ...(left > 0 && v.items.length ? [h("button", { type: "button", class: "quiet", onclick: (event) => ((event.currentTarget.disabled = true), load(v.items.length)) }, `Show more (${number.format(left)} left)`)] : []),
    );
  }

  async function load(offset) {
    const mine = ++v.loads;
    try {
      const page = await api(`/manage/books?${query({ offset })}`);
      if (!ctx.current() || mine !== v.loads) return;
      v.items = offset ? [...v.items, ...page.items] : page.items;
      draw(page);
      if (offset) list.querySelectorAll("summary")[offset]?.focus();
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      if (!ctx.current() || mine !== v.loads) return;
      count.textContent = "";
      more.replaceChildren();
      list.replaceChildren(failed("the books", err, () => load(offset)));
    }
  }

  load(0);
  return [
    h("h1", {}, "Books"),
    attentionStrip(ctx.findings),
    h(
      "div",
      { class: "toolbar library-toolbar" },
      h("div", {}, h("label", { for: "books-search" }, "Search titles and authors"), search),
      h("div", {}, h("label", { for: "books-sort" }, "Sort by"), sorter),
    ),
    filters,
    count,
    list,
    more,
  ];
}
