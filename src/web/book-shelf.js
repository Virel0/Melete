// What the Books pages work out from the library (GET /books/library) and your places in it
// (GET /books/progress): the titles to show, a comic's volumes together as one and each book on
// its own; which are read; what's next in each series; and what you may like. Nothing here
// touches the page, and nothing is asked of any service: suggestions come from your own reading.

// Through this much of a book it counts as read, as in your stats: few turn its very last page.
const READ_FROM = 0.95;
// Suggestions at most in a row.
const MOST = 12;

// How far you are in an edition: "read", "reading" or "unread".
export function readingOf(entry, places) {
  const far = places.get(entry.id)?.totalProgression ?? 0;
  return far >= READ_FROM ? "read" : far > 0 ? "reading" : "unread";
}

const readAt = (entry, places) => places.get(entry.id)?.updated ?? 0;
// The library has no dates; editions are numbered in the order scans found them.
const newest = (title) => Math.max(...title.entries.map((e) => Number(e.id)));

// The library's titles, in its order: a comic series is one, with its volumes in order, and
// each book is one. Each: { key, kind, name, author, entries, read, state, at }.
export function titlesOf(library, places) {
  const titles = new Map();
  for (const entry of library) {
    const comic = entry.kind === "manga";
    // The same series in two libraries (in colour, say) stays two.
    const key = comic ? `comic ${entry.library_id} ${entry.series}` : `book ${entry.id}`;
    if (!titles.has(key)) {
      titles.set(key, { key, kind: entry.kind, name: comic ? entry.series : entry.title, author: entry.author, entries: [] });
    }
    titles.get(key).entries.push(entry);
  }
  return [...titles.values()].map((title) => {
    const states = title.entries.map((e) => readingOf(e, places));
    const read = states.filter((s) => s === "read").length;
    const state = read === states.length ? "read" : states.every((s) => s === "unread") ? "unread" : "reading";
    return { ...title, read, state, at: Math.max(...title.entries.map((e) => readAt(e, places))) };
  });
}

// Whether an entry of a title is a single chapter, not a volume.
const isChapter = (entry) => Boolean(entry.number?.startsWith("c"));

// "3 of 12 volumes read", "12 volumes", "Read", "40% read", or null for a book not started.
export function countOf(title, places) {
  const all = title.entries.length;
  if (title.kind !== "manga" || all === 1) {
    if (title.state === "read") return "Read";
    if (title.state === "unread") return null;
    return `${Math.round(places.get(title.entries[0].id).totalProgression * 100)}% read`;
  }
  const chapters = title.entries.filter(isChapter).length;
  const noun = chapters === all ? "chapters" : chapters ? "volumes and chapters" : "volumes";
  if (title.state === "read") return `All ${all} read`;
  return title.read ? `${title.read} of ${all} ${noun} read` : `${all} ${noun}`;
}

// The edition Read or Continue opens: the one being read last, else the first one not read, else
// (all read) the first. { entry, going } where `going` says it was started.
export function openAt(title, places) {
  const going = title.entries
    .filter((e) => readingOf(e, places) === "reading")
    .sort((a, b) => readAt(b, places) - readAt(a, places))[0];
  if (going) return { entry: going, going: true };
  return { entry: title.entries.find((e) => readingOf(e, places) !== "read") ?? title.entries[0], going: false };
}

const SORTS = {
  title: () => 0,
  author: (a, b) => (a.author === null) - (b.author === null) || (a.author ?? "").localeCompare(b.author ?? "", undefined, { sensitivity: "base" }),
  newest: (a, b) => newest(b) - newest(a),
  read: (a, b) => b.at - a.at,
};

// The titles matching `q` (words in a title, its series or an author), `kind` ("book", "manga"
// or "" for both) and `show` ("unread", "reading", "read" or ""), sorted; ties keep their order.
// `fold` is how words are compared (places.js's `folded`, as the search everywhere does).
export function narrowed(titles, { q = "", kind = "", show = "", sort = "title", fold = (text) => text.toLowerCase() } = {}) {
  const typed = fold(q) ? fold : (text) => text.toLowerCase();
  const words = typed(q).split(/\s+/).filter(Boolean);
  const joined = words.join("");
  // Each word in one or another of its names, or all of them run together in one ("Spider-Man").
  const fits = (t) => {
    const about = [t.name, ...t.entries.flatMap((e) => [e.series, e.title, ...e.authors])].filter(Boolean).map(typed);
    const all = about.join(" ");
    return words.every((w) => all.includes(w)) || about.some((name) => name.replaceAll(" ", "").includes(joined));
  };
  return titles
    .filter((t) => (!kind || t.kind === kind) && (!show || t.state === show))
    .filter((t) => !words.length || fits(t))
    .sort(SORTS[sort] ?? SORTS.title);
}

// Every book series with more than one book here (copies of one book are one), by name:
// [{ name, entries, placed }], in order, the first `placed` of them known to be. The books it gives
// no number come last, but for one the series is named after, which is number 1 while no other is.
export function bookSeries(library) {
  const series = new Map();
  const named = [];
  for (const e of library) {
    if (e.kind !== "book") continue;
    const key = `${e.library_id} ${e.series}`;
    // A book in no series carries its own title as one; so does one its series is named after.
    if (e.series === e.title && e.number === null) {
      named.push([key, e]);
      continue;
    }
    if (!series.has(key)) series.set(key, { name: e.series, entries: [] });
    series.get(key).entries.push(e);
  }
  // It's in the series of that name when another book there is by its author.
  for (const [key, e] of named) {
    const entries = series.get(key)?.entries;
    const by = new Set(e.authors.map(authorKey));
    if (entries?.some((o) => o.authors.some((a) => by.has(authorKey(a))))) entries.push(e);
  }
  return [...series.values()]
    .filter((s) => differentBooks(s.entries) > 1)
    .map((s) => {
      const first = s.entries.some((e) => e.number !== null && Number(e.number) === 1);
      const LAST = 3;
      const place = (e) => (e.number === null ? (!first && e.title === s.name ? 1 : LAST) : Number(e.number) < 1 ? 0 : 2);
      return { ...s, entries: s.entries.sort((a, b) => place(a) - place(b)), placed: s.entries.filter((e) => place(e) < LAST).length };
    });
}

// Which book of its series each of these is, the same for copies of one: its title and number. One
// without a number is the only book called that, or null when several are and it could be any.
function whichBook(entries) {
  const numbers = new Map(entries.map((e) => [e.title, new Set()]));
  for (const e of entries) if (e.number !== null) numbers.get(e.title).add(e.number);
  return (e) => {
    const of = [...numbers.get(e.title)];
    return e.number === null && of.length > 1 ? null : JSON.stringify([e.title, e.number ?? of[0] ?? null]);
  };
}

// How many books these are, copies of one being one.
const differentBooks = (entries) => new Set(entries.map(whichBook(entries)).filter((b) => b !== null)).size;

// An author's name as compared, whichever way round and spaced it's written: "Rowling, J.K." is
// "J. K. Rowling".
const authorKey = (name) => (name.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? [name]).sort().join(" ");

// A series of books as a title to show and open, by its first book's cover and page.
export function collectionOf({ name, entries }, places) {
  const read = entries.filter((e) => readingOf(e, places) === "read").length;
  // The first spelling the right way round is the one shown.
  const names = entries.map((e) => e.author).filter(Boolean);
  const several = new Set(names.map(authorKey)).size > 1;
  return { name, entries, read, author: several ? "Several authors" : names.find((n) => !n.includes(",")) ?? names[0] ?? null };
}

// Next in the series you've read some of: the first not read after the last one read, for a
// series with nothing being read now; the series read last first. A book without a number isn't
// known to come next, nor where having read it leaves you, unless it's the first.
export function nextUp(library, places) {
  const comics = titlesOf(library, places).filter((t) => t.kind === "manga" && t.entries.length > 1);
  const next = [];
  for (const { entries, placed = entries.length } of [...comics, ...bookSeries(library)]) {
    if (entries.some((e) => readingOf(e, places) === "reading")) continue;
    // Having read one copy of a book is having read it.
    const which = entries[0].kind === "book" ? whichBook(entries) : (e) => e.id;
    const read = new Set(entries.filter((e) => readingOf(e, places) === "read").map(which));
    const unread = entries.slice(0, placed).map((e) => !read.has(which(e)));
    const last = unread.lastIndexOf(false);
    const entry = last < 0 ? null : entries[unread.indexOf(true, last)];
    if (entry) next.push({ entry, at: Math.max(...entries.map((e) => readAt(e, places))) });
  }
  return next.sort((a, b) => b.at - a.at).slice(0, MOST).map((n) => n.entry);
}

// Titles not started by authors you've read, those of the author read last first; `skip` holds
// the ids of editions shown already.
export function byAuthorsRead(titles, skip = new Set()) {
  const authors = new Map();
  for (const t of titles) {
    if (t.state === "unread") continue;
    for (const name of t.entries.flatMap((e) => e.authors)) authors.set(name, Math.max(authors.get(name) ?? 0, t.at));
  }
  const last = (t) => Math.max(0, ...t.entries.flatMap((e) => e.authors).map((name) => authors.get(name) ?? 0));
  return titles
    .filter((t) => t.state === "unread" && last(t) > 0 && !t.entries.some((e) => skip.has(e.id)))
    .sort((a, b) => last(b) - last(a))
    .slice(0, MOST);
}

// Other titles that share an author with `title`.
export function alsoBy(title, titles) {
  const authors = new Set(title.entries.flatMap((e) => e.authors));
  return titles.filter((t) => t.key !== title.key && t.entries.some((e) => e.authors.some((a) => authors.has(a)))).slice(0, MOST);
}
