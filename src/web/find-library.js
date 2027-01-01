// Finding things in the library by what's typed: films and shows, people, music and books, what
// the user may see of each, for the search bar (palette.js) and the search page (search.js).
// Nothing here leaves the server.

import { SignedOut, api, plural } from "/web/lib.js";
import { bookSeries, collectionOf, titlesOf } from "/web/book-shelf.js";
import { closeness } from "/web/places.js";

const withYear = (name, year) => (year ? `${name} (${year})` : name);

// How each kind of thing found is listed: its name, whatever tells it apart, where it opens.
const SHAPES = {
  movie: (m) => ({ name: withYear(m.title, m.year), called: m.title, href: `#/movies/${m.id}`, kind: "Movie", picture: m.poster, item: m }),
  series: (s) => ({ name: withYear(s.title, s.year), called: s.title, href: `#/series/${s.id}`, kind: "Series", picture: s.poster, item: s }),
  person: (p) => ({ name: p.name, href: `#/people/${p.id}`, kind: "Person", picture: p.profile, detail: plural(p.titles, "title", "titles") }),
  collection: (c) => ({ name: c.name, href: `#/collections/${c.made ? "made/" : ""}${c.id}`, kind: "Collection", picture: c.poster }),
  // A series of books, by its first book's page and cover.
  series_of_books: (s) => ({ name: s.name, href: `#/books/collection/${s.entries[0].id}`, kind: "Collection", picture: null, detail: [plural(s.entries.length, "book", "books"), s.author ? `by ${s.author === "Several authors" ? "several authors" : s.author}` : null].filter(Boolean).join(" "), title: s }),
  artist: (a) => ({ name: a.name, href: `#/music/artists/${a.id}`, kind: "Artist", picture: a.portrait }),
  album: (a) => ({ name: a.title, href: `#/music/albums/${a.id}`, kind: "Album", picture: a.cover, detail: `by ${a.artist}` }),
  // A song opens its album with the song picked out, ready to play.
  song: (t) => ({ name: t.title, href: `#/music/albums/${t.album_id}?track=${t.id}`, kind: "Song", picture: null, detail: `by ${t.artist}, from ${t.album}` }),
  playlist: (p) => ({ name: p.name, href: `#/music/playlists/${encodeURIComponent(p.id)}`, kind: "Playlist", picture: null }),
  book: (t) => ({ name: t.name, href: `#/books/title/${t.entries[0].id}`, kind: t.kind === "manga" ? "Comic" : "Book", picture: null, detail: t.author ? `by ${t.author}` : null, title: t }),
};

// A thing found, with how closely it fits. What the server found by other words than its name (a
// title in another language, an artist's song) still counts, as the loosest fit.
function shaped(kind, items, q) {
  return items.map((x) => {
    const found = SHAPES[kind](x);
    return { ...found, score: Math.max(1, closeness(found.called ?? found.name, q)) };
  });
}

const best = (items) => items.sort((a, b) => b.score - a.score);

// What a volume of a comic is called beyond its series and number ("Some Comic Vol. 3: The Low
// Tide"), or "" when it's called nothing more.
function volumeName(entry) {
  const own = entry.title.toLowerCase().replace((entry.series ?? "").toLowerCase(), " ");
  return own.replace(/\b(?:volume|vol|v|chapter|ch|c|tome|t)[.\s]*(?=\d)/g, " ").replace(/[\d\s\p{P}\p{S}]+/gu, "") ? entry.title : "";
}

// Books by what they're called, their series or who wrote them, and comics by their volumes'
// names too. A series' books come by it.
export function booksFor(titles, q) {
  return titles
    .map((t) => {
      const volumes = t.kind === "manga" ? t.entries.map(volumeName) : [];
      const by = Math.max(...[t.author ?? "", t.entries[0].series ?? "", ...volumes].map((name) => closeness(name, q)));
      // Under a book by that name, when only its writer, series or a volume is.
      return { ...SHAPES.book(t), score: Math.max(closeness(t.name, q), by ? Math.min(by, 4) : 0) };
    })
    .filter((b) => b.score > 0);
}

// A search of the library, keeping what's few (playlists, collections, the books) between
// searches. Answers groups in a set order, each { key, name, items, total, more }, its items
// closest first and at most `limit` of a kind; `more` is where the rest are, when there are more
// (`unsearched` when that isn't a list of these alone). A group nothing fits is left out.
export function librarySearch() {
  const once = {};
  // Something a user may be kept from (music, books) is left out quietly.
  const quiet = (path, empty) =>
    api(path).catch((err) => {
      if (err instanceof SignedOut) throw err;
      return empty;
    });
  const kept = (path) =>
    (once[path] ??= api(path).then(
      (all) => (Array.isArray(all) ? all : []),
      (err) => {
        // Kept from it, they still are next time; anything else may have passed by then.
        if (err.status !== 403) delete once[path];
        if (err instanceof SignedOut) throw err;
        return [];
      },
    ));

  return async function find(q, limit) {
    const query = new URLSearchParams({ q, limit: String(limit) });
    const none = { items: [], total: 0 };
    // Closest first, so what's cut off is what fits least.
    const [movies, series, people, collections, artists, albums, songs, playlists, books] = await Promise.all([
      api(`/movies?${query}&sort=match`),
      api(`/series?${query}&sort=match`),
      quiet(`/people?${query}`, []),
      kept("/collections"),
      quiet(`/music/artists?${query}&sort=match`, none),
      quiet(`/music/albums?${query}&sort=match`, none),
      quiet(`/music/tracks?${query}&q_in=track&sort=match`, none),
      kept("/playlists"),
      kept("/books/library"),
    ]);
    const named = (all) => all.filter((x) => closeness(x.name, q) > 0);
    const words = new URLSearchParams({ q });
    const bookCollections = named(bookSeries(books).map((s) => collectionOf(s, new Map())));
    const sets = named(collections);
    // Those matched here, cut as the server's are.
    const cut = (items) => ({ items: best(items).slice(0, limit), total: items.length });
    const groups = [
      {
        key: "titles",
        name: "Films and shows",
        items: best([...shaped("movie", movies.items, q), ...shaped("series", series.items, q)]),
        total: movies.total + series.total,
        more: [movies.total > limit ? ["Every film", `#/movies?${words}`] : null, series.total > limit ? ["Every show", `#/shows?${words}`] : null],
      },
      {
        key: "collections",
        name: "Collections",
        ...cut([...shaped("collection", sets, q), ...shaped("series_of_books", bookCollections, q)]),
        more: [sets.length ? ["Every collection", "#/collections"] : null, bookCollections.length ? ["Every book", "#/books"] : null],
        unsearched: true,
      },
      { key: "people", name: "People", items: best(shaped("person", people, q)) },
      { key: "artists", name: "Artists", items: best(shaped("artist", artists.items, q)), total: artists.total, more: [["Every artist", `#/music/artists?${words}`]] },
      { key: "albums", name: "Albums", items: best(shaped("album", albums.items, q)), total: albums.total, more: [["Every album", `#/music/albums?${words}`]] },
      { key: "songs", name: "Songs", items: best(shaped("song", songs.items, q)), total: songs.total, more: [["Every song", `#/music/songs?${words}`]] },
      { key: "playlists", name: "Playlists", ...cut(shaped("playlist", named(playlists), q)), more: [["Every playlist", "#/music/playlists"]], unsearched: true },
      { key: "books", name: "Books and comics", ...cut(booksFor(titlesOf(books, new Map()), q)), more: [["Every book and comic", `#/books?${words}`]] },
    ];
    return groups
      .filter((g) => g.items.length)
      .map((g) => {
        const total = g.total ?? g.items.length;
        return { ...g, total, more: total > g.items.length ? (g.more ?? []).filter(Boolean) : [] };
      });
  };
}
