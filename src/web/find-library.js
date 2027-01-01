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

// Books by what they're called, their series or who wrote them. A series' books come by it.
export function booksFor(titles, q) {
  return titles
    .map((t) => {
      const by = Math.max(closeness(t.author ?? "", q), closeness(t.entries[0].series ?? "", q));
      // Under a book by that name, when only its writer or series is.
      return { ...SHAPES.book(t), score: Math.max(closeness(t.name, q), by ? Math.min(by, 4) : 0) };
    })
    .filter((b) => b.score > 0);
}

// A search of the library, keeping what's few (playlists, collections, the books) between
// searches. Answers groups in a set order, each { key, name, items, total, all }, its items
// closest first; `all` is the list with every one of them, when there's one. A group nothing
// fits is left out.
export function librarySearch() {
  const once = {};
  // Something a user may be kept from (music, books) is left out quietly.
  const quiet = (path, empty) =>
    api(path).catch((err) => {
      if (err instanceof SignedOut) throw err;
      return empty;
    });
  const kept = (path) => (once[path] ??= quiet(path, []).then((all) => (Array.isArray(all) ? all : [])));

  return async function find(q, limit) {
    const query = new URLSearchParams({ q, limit: String(limit) });
    const none = { items: [], total: 0 };
    const [movies, series, people, collections, artists, albums, songs, playlists, books] = await Promise.all([
      api(`/movies?${query}`),
      api(`/series?${query}`),
      quiet(`/people?${query}`, []),
      kept("/collections"),
      quiet(`/music/artists?${query}`, none),
      quiet(`/music/albums?${query}`, none),
      quiet(`/music/tracks?${query}&q_in=track&sort=title`, none),
      kept("/playlists"),
      kept("/books/library"),
    ]);
    const named = (all) => all.filter((x) => closeness(x.name, q) > 0);
    const words = new URLSearchParams({ q });
    const bookCollections = bookSeries(books).map((s) => collectionOf(s, new Map()));
    const groups = [
      {
        key: "titles",
        name: "Films and shows",
        items: best([...shaped("movie", movies.items, q), ...shaped("series", series.items, q)]),
        total: movies.total + series.total,
        more: [movies.total > limit ? ["Every film", `#/movies?${words}`] : null, series.total > limit ? ["Every show", `#/shows?${words}`] : null],
      },
      { key: "collections", name: "Collections", items: best([...shaped("collection", named(collections), q), ...shaped("series_of_books", named(bookCollections), q)]) },
      { key: "people", name: "People", items: best(shaped("person", people, q)) },
      { key: "artists", name: "Artists", items: best(shaped("artist", artists.items, q)), total: artists.total, more: [["Every artist", `#/music/artists?${words}`]] },
      { key: "albums", name: "Albums", items: best(shaped("album", albums.items, q)), total: albums.total, more: [["Every album", `#/music/albums?${words}`]] },
      { key: "songs", name: "Songs", items: best(shaped("song", songs.items, q)), total: songs.total, more: [["Every song", `#/music/songs?${words}`]] },
      { key: "playlists", name: "Playlists", items: best(shaped("playlist", named(playlists), q)) },
      { key: "books", name: "Books and comics", items: best(booksFor(titlesOf(books, new Map()), q)) },
    ];
    return groups
      .filter((g) => g.items.length)
      .map((g) => {
        const total = g.total ?? g.items.length;
        return { ...g, total, more: total > g.items.length ? (g.more ?? []).filter(Boolean) : [] };
      });
  };
}
