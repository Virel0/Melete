// Wanted books, audiobooks and comic series, for admins: what approved requests added, whether a
// library has it yet, and taking one off the list (a request that led to it can then be asked
// for again).

import { confirmInline, group, when } from "/web/forms.js";
import { api, h, metaRow } from "/web/lib.js";
import { volumesSaid } from "/web/book-volumes.js";
import { searchMissing } from "/web/wanted-missing.js";
import { picture } from "/web/requests-row.js";
import { searchAndChoose, searchAndGrab } from "/web/manage-search.js";

const COLOURS = { colour: "in colour", black_and_white: "black and white" };

// A row with its words, a search now (grabbing the best, or choosing from what's found, shown
// under it) and a Remove button that asks first; a book's has its cover beside it.
function wantedRow(ctx, { title, words, path, question, done, cover }) {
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
          comicHas(c),
          c.mu_volumes !== null ? `${c.mu_volumes} ${c.mu_volumes === 1 ? "volume" : "volumes"} out${c.mu_complete ? ", complete" : ""}` : null,
          c.mu_volumes === null && c.volumes_seen !== null ? `Releases seen up to volume ${c.volumes_seen}` : null,
        ]),
        h("p", { class: "note" }, `${[COLOURS[c.colour] ?? null, c.language ? `in ${c.language}` : "any language", goesTo(libraries, c.library_id), `added ${when(c.added_at)}`].filter(Boolean).join(", ")}.`),
      ],
      path: `/wanted/comics/${c.id}`,
      question: `Stop wanting “${c.title}”, every volume of it?`,
      done: `Removed “${c.title}”.`,
    }),
  );
  return [
    group(
      "Wanted comics",
      h("p", { class: "note" }, "Comic and manga series from approved requests. RSS syncs look out for their volumes, and Search all missing searches for them with books."),
      rows.length ? h("ul", { class: "rows" }, rows) : h("p", { class: "status" }, "Nothing wanted. Approved comic and manga requests show up here."),
      comics.some((c) => c.mu_series_id !== null) ? h("p", { class: "note" }, "Volumes out: series data from MangaUpdates (mangaupdates.com).") : null,
    ),
    comics.length ? searchAll(ctx, runs) : null,
  ];
}
