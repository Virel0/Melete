// Wanted books, audiobooks and comic series, for admins: what approved requests added, whether a
// library has it yet, and taking one off the list (a request that led to it can then be asked
// for again).

import { confirmInline, field, form, group, when } from "/web/forms.js";
import { api, h, metaRow } from "/web/lib.js";
import { volumesSaid } from "/web/book-volumes.js";
import { searchMissing } from "/web/wanted-missing.js";
import { picture } from "/web/requests-row.js";
import { searchAndChoose, searchAndGrab } from "/web/manage-search.js";

const COLOURS = { colour: "in colour", black_and_white: "black and white" };

// A row with its words, a search now (grabbing the best, or choosing from what's found, shown
// under it) and a Remove button that asks first; a book's has its cover beside it.
function wantedRow(ctx, { title, words, path, question, done, cover, more }) {
  const actions = h("div", { class: "row-actions" });
  const said = h("p", { class: "note", role: "status" });
  const found = h("div", { class: "row-results" });
  const ask = { path: `${path}/search`, label: title };
  const searching = (name, search) => {
    const button = h("button", { type: "button", class: "quiet", "aria-label": `${name}: ${title}` }, name);
    button.addEventListener("click", async () => {
      const both = [...actions.querySelectorAll("button")];
      for (const b of both) b.disabled = true;
      await search();
      for (const b of both) b.disabled = false;
    });
    return button;
  };
  actions.append(
    searching("Search", () => (found.replaceChildren(), searchAndGrab(ctx, ask, said))),
    searching("Search and choose", () => ((said.textContent = ""), searchAndChoose(ctx, ask, found))),
  );
  if (more) actions.append(more(found));
  const remove = h("button", { type: "button", class: "quiet" }, "Remove");
  remove.addEventListener("click", () =>
    confirmInline(actions, {
      question,
      confirm: "Stop wanting it",
      run: async () => {
        await api(path, { method: "DELETE" });
        ctx.reload(done);
      },
    }),
  );
  actions.append(remove);
  const body = h("div", {}, h("strong", {}, title), words, said);
  return cover ? h("li", { class: "pictured" }, cover, body, actions, found) : h("li", {}, body, actions, found);
}

const goesTo = (libraries, id) => {
  const library = libraries.find((l) => l.id === id);
  return library ? `goes to ${library.name}` : "no library";
};

// "Search all missing" for books, audiobooks and comics together: one run for all three.
const searchAll = (ctx, runs) => group("Search all missing", searchMissing(ctx, "books", runs.find((r) => r.area === "books") ?? null));

export async function wantedBooks(ctx) {
  const [books, libraries, runs] = await Promise.all([api("/wanted/books"), api("/libraries"), api("/missing-searches")]);
  if (!ctx.current()) return [];
  const rows = books.map((b) =>
    wantedRow(ctx, {
      title: b.title,
      words: [
        metaRow([b.kind === "audiobook" ? "Audiobook" : "Book", `by ${b.author}`, b.in_library ? "In the library" : null]),
        h("p", { class: "note" }, `${[b.isbn ? `ISBN ${b.isbn}` : null, b.language ? `in ${b.language}` : "any language", goesTo(libraries, b.library_id), `added ${when(b.added_at)}`].filter(Boolean).join(", ")}.`),
      ],
      path: `/wanted/books/${b.id}`,
      cover: picture({ kind: b.kind, poster: b.cover ? `/api/v1/wanted/books/${b.id}/cover` : null }),
      question: `Stop wanting “${b.title}”?`,
      done: `Removed “${b.title}”.`,
    }),
  );
  return [
    group(
      "Wanted books",
      h("p", { class: "note" }, "Books and audiobooks from approved requests. RSS syncs look out for them, and Search all missing searches for them with comics."),
      rows.length ? h("ul", { class: "rows" }, rows) : h("p", { class: "status" }, "Nothing wanted. Approved book and audiobook requests show up here."),
    ),
    books.length ? searchAll(ctx, runs) : null,
  ];
}

// A comic's Chapters button: under its row, from which chapter on they're wanted before a volume
// has them, and whether those Melete downloaded go to the trash once one does.
export function chaptersButton(ctx, c, under) {
  const button = h("button", { type: "button", class: "quiet", "aria-expanded": "false", "aria-label": `Chapters: ${c.title}` }, "Chapters");
  const path = `/wanted/comics/${c.id}/chapters`;
  const open = async () => {
    const now = await api(path);
    const known = [
      now.last_in_volumes ? `The volumes here go up to chapter ${now.last_in_volumes}.` : null,
      now.in_library.length ? `Here on their own: ${now.in_library.join(", ")}.` : null,
      now.seen !== null ? `Releases seen up to chapter ${now.seen}.` : null,
    ].filter(Boolean);
    const from = field(
      `chapters-from-${c.id}`,
      "Get chapters from",
      h("input", { type: "text", inputmode: "decimal", autocomplete: "off", value: now.from ?? (now.last_in_volumes ? String(Math.floor(Number(now.last_in_volumes)) + 1) : "") }),
      `Chapters from this one on are looked for until a volume has them. Empty for none. ${known.join(" ")}`.trim(),
    );
    const box = h("input", { type: "checkbox", id: `chapters-trash-${c.id}`, checked: now.trash_collected });
    const trash = {
      box: h(
        "div",
        { class: "check" },
        box,
        h("label", { for: box.id }, "Move a chapter to the trash once a volume here has it"),
      ),
      input: box,
      clear() {},
    };
    const note = {
      box: h("p", { class: "note" }, "Only chapters Melete downloaded, unchanged and not being read, and only when the volume's own pages show the chapter. They can be put back for 30 days."),
      clear() {},
    };
    under.replaceChildren(
      form([from, trash, note], "Save chapters", async () => {
        const typed = from.input.value.trim();
        if (typed && !/^\d{1,4}(\.\d+)?$/.test(typed)) {
          from.fail(`“${typed}” isn't a chapter's number.`);
          return null;
        }
        await api(path, { method: "PUT", body: { from: typed || null, trash_collected: box.checked } });
        ctx.reload(typed ? `Getting chapters of “${c.title}” from ${typed} on. Search looks for them now.` : `Not getting chapters of “${c.title}”.`);
        return null;
      }),
    );
    from.input.focus();
  };
  button.addEventListener("click", async () => {
    if (button.getAttribute("aria-expanded") === "true") {
      button.setAttribute("aria-expanded", "false");
      return under.replaceChildren();
    }
    button.disabled = true;
    try {
      await open();
      button.setAttribute("aria-expanded", "true");
    } catch (err) {
      under.replaceChildren(h("p", { class: "error" }, err.message));
    } finally {
      button.disabled = false;
    }
  });
  return button;
}

// Which of the series' volumes a library has: "Here: volumes 1, 2", or none yet.
function comicHas(c) {
  if (!c.in_library.length) return "None here yet";
  return `Here: ${c.in_library.length === 1 ? "volume" : "volumes"} ${c.in_library.join(", ")}`;
}

export async function wantedComics(ctx) {
  const [comics, libraries, runs] = await Promise.all([api("/wanted/comics"), api("/libraries"), api("/missing-searches")]);
  if (!ctx.current()) return [];
  const rows = comics.map((c) =>
    wantedRow(ctx, {
      title: c.title,
      words: [
        metaRow([
          c.manga ? "Manga" : "Comic",
          c.wants === "all" ? "All volumes" : c.wants === "from" ? volumesSaid({ from_volume: c.from_volume }) : volumesSaid({ volumes: c.volumes }),
          c.wants === "from" && c.volumes.length ? `and ${volumesSaid({ volumes: c.volumes }).toLowerCase()}` : null,
          c.follow_new ? "New volumes too" : null,
          c.chapters_from !== null ? `Chapters from ${c.chapters_from} on` : null,
          comicHas(c),
          c.mu_volumes !== null ? `${c.mu_volumes} ${c.mu_volumes === 1 ? "volume" : "volumes"} out${c.mu_complete ? ", complete" : ""}` : null,
          c.mu_volumes === null && c.volumes_seen !== null ? `Releases seen up to volume ${c.volumes_seen}` : null,
        ]),
        h("p", { class: "note" }, `${[COLOURS[c.colour] ?? null, c.language ? `in ${c.language}` : "any language", goesTo(libraries, c.library_id), `added ${when(c.added_at)}`].filter(Boolean).join(", ")}.`),
      ],
      path: `/wanted/comics/${c.id}`,
      more: (found) => chaptersButton(ctx, c, found),
      question: `Stop wanting “${c.title}”, every volume of it?`,
      done: `Removed “${c.title}”.`,
    }),
  );
  return [
    group(
      "Wanted comics",
      h("p", { class: "note" }, "Comic and manga series from approved requests. RSS syncs look out for their volumes, and Search all missing searches for them with books. Chapters gets a series' newest chapters before a volume has them."),
      rows.length ? h("ul", { class: "rows" }, rows) : h("p", { class: "status" }, "Nothing wanted. Approved comic and manga requests show up here."),
      comics.some((c) => c.mu_series_id !== null) ? h("p", { class: "note" }, "Volumes out: series data from MangaUpdates (mangaupdates.com).") : null,
    ),
    comics.length ? searchAll(ctx, runs) : null,
  ];
}
