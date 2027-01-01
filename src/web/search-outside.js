// What isn't in the library, for the search page, each thing with a button to ask for it: films
// and shows on TMDB, music on Deezer or MusicBrainz, books on Open Library and manga on
// MangaUpdates, each only while an admin has it on. The words typed go to those services and to
// no other: by themselves, once typing pauses, only while discovery is on; else when the button
// is pressed.

import { SignedOut, api, h } from "/web/lib.js";
import { candidateRow } from "/web/requests.js";
import { foundRow } from "/web/book-asking.js";
import { searchMusic } from "/web/music-search.js";
import { placeholders } from "/web/page-parts.js";
import { closeness } from "/web/places.js";

// How many of each are listed, and how long typing pauses before the services are asked: the
// ones for music and books take one question a second.
const EACH = 5;
const PAUSE = 900;

// A title TMDB found, as asking for it takes it (a request candidate).
function candidate(d) {
  return {
    kind: d.kind,
    tmdb_id: d.tmdb_id,
    title: d.title,
    year: d.year,
    artist: null,
    detail: null,
    overview: d.overview,
    in_library: false,
    // Asked for by you, or wanted by the household already.
    requested: d.request_id,
    wanted: d.state === "requested" && !d.request_id,
    poster: d.poster,
  };
}

// What's looked for: its name, who's asked, and `find`, answering { title, row } for each thing
// found that isn't here.
const KINDS = [
  {
    name: "Films and shows",
    find: async (ctx, q, signal) => {
      const found = await Promise.all(["movie", "series"].map((kind) => api(`/discover/search?${new URLSearchParams({ q, kind })}`, { signal })));
      const rows = found.map((items) => items.filter((d) => d.state !== "playable").slice(0, EACH * 2));
      return { from: "TMDB", rows: rows.flat().map((d) => ({ title: d.title, row: () => candidateRow(ctx, candidate(d)) })) };
    },
  },
  {
    name: "Music",
    find: async (ctx, q, signal) => {
      const answers = [];
      // One after another: each kind is a question of its own to the same service.
      for (const kind of ["artist", "album", "song"]) answers.push(await searchMusic(new URLSearchParams({ kind, q }), { signal }));
      const rows = answers.flatMap((a) => a.results.filter((c) => !c.in_library).slice(0, EACH));
      return { from: answers[0].source, rows: rows.map((c) => ({ title: c.title, row: () => candidateRow(ctx, c) })) };
    },
  },
  {
    name: "Books",
    find: async (ctx, q, signal) => {
      const works = await api(`/requests/search/books?${new URLSearchParams({ kind: "book", q })}`, { signal });
      const row = (w) =>
        foundRow(ctx, {
          title: w.title,
          facts: ["Book", `by ${w.author}`, w.year ? String(w.year) : null, w.wanted ? "Wanted" : null],
          asked: w.requested,
          here: false,
          body: () => ({ kind: "book", title: w.title, author: w.author, ol_work_id: w.ol_work_id }),
        });
      return { from: "Open Library", rows: works.filter((w) => !w.in_library).slice(0, EACH).map((w) => ({ title: w.title, row: () => row(w) })) };
    },
  },
  {
    name: "Manga",
    find: async (ctx, q, signal) => {
      const series = await api(`/requests/search/manga?${new URLSearchParams({ q })}`, { signal });
      const row = (s) =>
        foundRow(ctx, {
          title: s.title,
          facts: [s.kind, s.year ? String(s.year) : null, s.wanted ? "Wanted" : null],
          asked: s.requested,
          here: false,
          body: () => ({ kind: "comic", title: s.title, manga: true, follow: true, mu_series_id: s.mu_series_id }),
        });
      return { from: "MangaUpdates", rows: series.filter((s) => !s.volumes_in_library).slice(0, EACH).map((s) => ({ title: s.title, row: () => row(s) })) };
    },
  },
];

// The section of what isn't in the library: `box`, and `look(q, { now })`, which looks for what's
// typed once typing pauses while `now`, else offers to.
export function outsideSearch(ctx) {
  const parts = h("div", {});
  const box = h("section", { class: "search-outside", "aria-labelledby": "search-outside-head", hidden: true }, h("h2", { id: "search-outside-head" }, "Not in the library"), parts);
  let asked = null;
  let timer;

  const start = (q) => {
    asked = new AbortController();
    const { signal } = asked;
    const none = h("p", { class: "status", hidden: true });
    let off = 0;
    const sections = KINDS.map((kind) => h("div", {}, h("h3", {}, kind.name), placeholders(kind.name.toLowerCase(), { kind: "rows", count: 1 })));
    parts.replaceChildren(...sections, none);
    const looked = KINDS.map(async (kind, i) => {
      const section = sections[i];
      try {
        const { from, rows } = await kind.find(ctx, q, signal);
        if (signal.aborted) return;
        // Closest first; the service's own order among those as close.
        const best = rows.map((r) => ({ ...r, score: closeness(r.title, q) })).sort((a, b) => b.score - a.score);
        section.hidden = !best.length;
        section.replaceChildren(h("h3", {}, kind.name), h("ul", { class: "rows" }, best.map((r) => r.row())), h("p", { class: "note" }, `From ${from}.`));
      } catch (err) {
        if (signal.aborted) return;
        if (err instanceof SignedOut) return ctx.signedOut();
        // One that's off (409) isn't looked in, which is no failure.
        if (err.status === 409) off += 1;
        section.hidden = err.status === 409;
        section.replaceChildren(h("h3", {}, kind.name), h("p", { class: "note" }, err.message));
      }
    });
    Promise.all(looked).then(() => {
      if (signal.aborted || !ctx.current()) return;
      none.textContent = off === KINDS.length ? "Nowhere to look: every service for this is off. An admin turns them on in Manage." : `Nothing found outside the library for “${q}”.`;
      none.hidden = sections.some((s) => !s.hidden);
    });
  };

  const look = (q, { now }) => {
    clearTimeout(timer);
    asked?.abort();
    box.hidden = q.length < 2;
    if (box.hidden) return parts.replaceChildren();
    if (now) {
      parts.replaceChildren(placeholders("what isn't in the library", { kind: "rows", count: 3 }));
      timer = setTimeout(() => ctx.current() && start(q), PAUSE);
      return;
    }
    const button = h("button", { type: "button", class: "quiet", onclick: () => start(q) }, `Look for “${q}” outside the library`);
    parts.replaceChildren(button, h("p", { class: "note" }, "To ask for something that isn't here. The words go to TMDB, MusicBrainz, Open Library and MangaUpdates, whichever are on."));
  };
  return { box, look };
}
