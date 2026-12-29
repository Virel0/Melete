// Your stats (#/stats, #/stats/anime…): what you watched, read and listened to, a page for each
// of anime, movies, shows, books and music, over a period in the address (`?period=month`): the
// headline and favourites first, then figures, time by month, genres and the like, and the hours
// of the week. Always open, and kept up to date: asked for again each minute while on screen,
// and when you come back to it, without losing your place.
//
// Everything comes from your own history (`/me/stats/…`, and `/music/replay` for music's top
// lists), which nobody else can ask about. A title can be left out of all of it here, and let
// back in at the end of the page.

import { art } from "/web/cards.js";
import { drawnArt } from "/web/drawn-art.js";
import { icon } from "/web/icons.js";
import { SignedOut, announce, api, h, languageName, number, plural, show } from "/web/lib.js";
import { cover } from "/web/music-parts.js";
import { emptyState, failed, hold, placeholders, release, unlessEmpty } from "/web/page-parts.js";
import { PERIODS, clockQuery, columns, compared, longTime, replayInSeason, share, shortTime, span } from "/web/stats-figures.js";
import { asTables, facts, lead, longDate, shares, timeChart, weekHours } from "/web/stats-parts.js";

const EVERY = 60_000;
// How many of each top list.
const TOP = 5;
// How far back clock changes are listed for all time.
const YEARS_BACK = 20 * 366 * 86400;
const STORE = "melete.stats-kind";

const KINDS = {
  movies: { name: "Movies", doing: "watching movies", nothing: "watched", rank: "Rank your movies", way: { href: "#/movies", label: "Go to Movies" }, build: watched },
  shows: { name: "Shows", doing: "watching shows", nothing: "watched", rank: "Rank your shows", way: { href: "#/shows", label: "Go to Shows" }, build: watched },
  anime: { name: "Anime", doing: "watching anime", nothing: "watched", rank: "Rank your anime", way: { href: "#/anime", label: "Go to Anime" }, build: watched },
  books: { name: "Books", doing: "reading and listening", nothing: "read", rank: "Rank your books", way: { href: "#/books", label: "Go to Books" }, build: read },
  music: { name: "Music", doing: "listening to music", nothing: "played", rank: "Rank your albums", way: { href: "#/music", label: "Go to Listen" }, build: heard },
};

export const isStatsKind = (kind) => Object.hasOwn(KINDS, kind);

// The kind looked at last in this browser, for the page's plain address.
function lastKind(kind) {
  try {
    if (kind) localStorage.setItem(STORE, kind);
    return localStorage.getItem(STORE);
  } catch {
    return kind;
  }
}

const query = (from, to, more = {}) => {
  const now = Math.floor(Date.now() / 1000);
  const asked = new URLSearchParams({ ...clockQuery(from ?? now - YEARS_BACK, to ?? now), ...more });
  if (from !== null) asked.set("from", String(from));
  if (to !== null) asked.set("to", String(to));
  return asked;
};

// A period's figures of a kind, the time in the one before, and what's left out.
async function load(kind, period) {
  const { from, to, before } = span(period);
  const path = kind === "music" ? "/me/stats/listening" : kind === "books" ? "/me/stats/reading" : "/me/stats/watching";
  const of = path.endsWith("watching") ? { kind } : {};
  const top = new URLSearchParams({ limit: String(TOP), offset_minutes: clockQuery(from ?? 0, from ?? 0).offset_minutes });
  if (from !== null) top.set("from", String(from));
  if (to !== null) top.set("to", String(to));
  const [said, earlier, out, music, kept] = await Promise.all([
    api(`${path}?${query(from, to, { ...of, limit: String(TOP) })}`),
    before ? api(`${path}?${query(before.from, before.to, { ...of, limit: "1" })}`) : null,
    api("/me/history/left-out"),
    kind === "music" ? api(`/music/replay?${top}`) : null,
    kind === "music" ? null : api("/me/history"),
  ]);
  return { said, earlier: earlier && { minutes: earlier.minutes, words: before.words }, out: out.items, music, keeping: kept?.keeping ?? true, from };
}

export async function statsPage(id, params, ctx) {
  const last = lastKind();
  const kind = id ?? (isStatsKind(last ?? "") ? last : "movies");
  const about = { ...KINDS[kind], key: kind };
  lastKind(kind);
  const period = PERIODS.some(([key]) => key === params.get("period")) ? params.get("period") : "year";
  const link = (k, p) => `#/stats/${k}?period=${p}`;
  const tabs = (label, extra, items) =>
    h("nav", { class: `tabs ${extra}`.trim(), "aria-label": label }, items.map(([href, name, here]) => h("a", { href, "aria-current": here ? "page" : null }, name)));
  const head = h(
    "div",
    { class: "stats-head" },
    tabs("Stats of", "", Object.entries(KINDS).map(([k, { name }]) => [link(k, period), name, k === kind])),
    tabs("Period", "stats-period", PERIODS.map(([p, name]) => [link(kind, p), name, p === period])),
  );
  const body = h("div", { class: "stats" }, h("h1", {}, about.name), placeholders("your stats", { kind: "lines" }));
  show(`${about.name} stats`, head, body);

  // What stays as it was when the figures are drawn again.
  const view = { period, chosen: null, tables: false, undo: null };
  let drawn = null;
  const draw = (answer) => {
    const focused = body.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    body.replaceChildren(...page(about, answer, view, leave).filter(Boolean));
    if (focused) body.querySelector(`[data-key="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
  };
  let asked = 0;
  const refresh = async () => {
    const mine = ++asked;
    const answer = await load(kind, period);
    if (!ctx.current() || mine !== asked) return;
    // Nothing new leaves the page alone.
    const same = JSON.stringify(answer);
    if (same === drawn) return;
    drawn = same;
    draw(answer);
  };
  // Keeps a title out (`out`), or lets it back in, and shows the figures without it.
  const leave = async (button, title, out) => {
    if (!hold(button)) return;
    try {
      await api(`/me/history/left-out/${title.kind}/${title.id}`, { method: out ? "PUT" : "DELETE" });
      // What was left out: a manga's volume leaves out its whole series, say.
      const first = out ? (await api("/me/history/left-out")).items[0] : null;
      view.undo = first ? { kind: first.kind, id: first.id, name: first.title?.title ?? title.name } : null;
      drawn = null;
      await refresh();
      if (!ctx.current()) return;
      announce(out ? `${view.undo?.name ?? title.name} is left out of your stats` : `${title.name} counts in your stats again`);
      (body.querySelector('[data-key="undo"]') ?? document.getElementById("main")).focus({ preventScroll: true });
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      release(button);
      announce(`Couldn't change your stats: ${err.message}`);
    }
  };

  const start = async () => {
    try {
      await refresh();
    } catch (err) {
      if (err instanceof SignedOut) throw err;
      if (ctx.current()) body.replaceChildren(h("h1", {}, about.name), failed("your stats", err, () => start().catch(() => ctx.signedOut())));
    }
  };
  await start();
  if (!ctx.current()) return;
  // One that fails leaves what's on screen; the next may work.
  const again = () => {
    if (document.hidden) return;
    refresh().catch((err) => err instanceof SignedOut && ctx.current() && ctx.signedOut());
  };
  const timer = setInterval(again, EVERY);
  document.addEventListener("visibilitychange", again);
  ctx.onLeave(() => {
    clearInterval(timer);
    document.removeEventListener("visibilitychange", again);
  });
}

// Where the year's Replay is, or when it opens.
function replayPart(now = new Date()) {
  const open = replayInSeason(now);
  return h(
    "section",
    {},
    h("h2", {}, "Your Replay"),
    h("p", { class: "note" }, `Your year as a story, with films, shows, books and music together. It opens on 1 December and stays.`),
    h("a", { class: "button quiet", "data-key": "replay", href: "#/replay" }, open ? `Play your ${open} Replay` : "Look back at a year"),
  );
}

function page(about, answer, view, leave) {
  const { said, earlier, out, keeping } = answer;
  const undo = view.undo && undoLine(view.undo, leave);
  // Music has nothing to leave out.
  const rest = about.key === "music" ? null : leftOut(out, leave);
  if (!said.minutes && !said.started && !said.plays) {
    const when = { month: "this month", year: "this year", last: "last year", all: "yet" }[view.period];
    const sentence = keeping
      ? `Nothing ${about.nothing} ${when}. Your stats fill in by themselves as you go.`
      : `Nothing ${about.nothing} ${when}. Your history isn't being kept, so nothing new will count.`;
    const way = keeping ? about.way : { href: "#/settings/account", label: "Your history settings" };
    return [h("h1", {}, about.name), undo, emptyState(sentence, way), rest];
  }
  const { pictures, favourite, figures, titles, breakdowns } = about.build(answer, leave);
  const cols = columns(view.period, said);
  const chart = said.minutes ? timeChart(cols, { chosen: view.chosen, choose: (key) => (view.chosen = key) }) : null;
  const sentence = [earlier && compared(said.minutes, earlier.minutes, earlier.words), favourite].filter(Boolean).join(" ");
  return [
    lead(`${longTime(said.minutes)} ${about.doing}`, sentence, pictures, h("a", { class: "button quiet", "data-key": "ranking", href: `#/stats/${about.key}/ranking` }, about.rank)),
    facts(figures),
    undo,
    h("div", { class: "stats-two" }, chart, titles),
    h("div", { class: "stats-two" }, breakdowns),
    weekHours(said.week),
    chart && asTables(cols, said.week, { open: view.tables, toggled: (open) => (view.tables = open) }),
    replayPart(),
    rest,
  ];
}

// ---------- What each kind shows ----------

const fact = (name, value, detail = null) => ({ name, value: typeof value === "number" ? number.format(value) : value, detail });
const busiest = ({ busiest_day: day }) => day && fact("Longest day", shortTime(day.minutes), longDate(day.date));

function watched({ said }, leave) {
  const films = said.top_titles.every((t) => t.title.kind === "movie");
  const [one, many] = films ? ["film", "films"] : ["episode", "episodes"];
  const run = said.longest_run;
  const top = said.top_titles[0];
  // One language by several codes ("ja", "jpn") is one line.
  const audio = new Map();
  for (const { name, minutes } of said.audio) audio.set(languageName(name), (audio.get(languageName(name)) ?? 0) + minutes);
  return {
    pictures: said.top_titles.map((t) => art(t.title.poster, t.title.title)),
    favourite: top?.minutes ? `You spent the most time with ${top.title.title}: ${longTime(top.minutes)}.` : null,
    figures: [
      fact(films ? "Films finished" : "Episodes finished", said.finished),
      films ? null : fact("Titles", said.titles),
      fact("Finished", `${share(said.finished, said.started) ?? 0}%`, `of the ${plural(said.started, one, many)} you started`),
      said.again ? fact("Watched again", said.again, said.again === 1 ? one : many) : null,
      run && fact("Longest run", `${run.episodes} in a day`, `${run.title.title}, ${longDate(run.date)}`),
      busiest(said),
    ],
    titles: titleList("Most time with", said.top_titles.map(({ title, minutes, finished }) => ({
      picture: art(title.poster, title.title),
      name: title.title,
      href: `#/${title.kind === "movie" ? "movies" : "series"}/${title.id}`,
      detail: title.kind === "movie" ? (finished ? "Finished" : "Not finished") : `${plural(finished, "episode", "episodes")} finished`,
      time: shortTime(minutes),
      out: { kind: title.kind, id: title.id, name: title.title },
    })), leave),
    breakdowns: [
      shares("Genres", said.genres),
      shares("Studios and networks", said.studios),
      shares("Directors", said.directors),
      shares("Who you saw most", said.cast),
      several("When it came out", said.decades.map(({ decade, minutes }) => ({ name: `${decade}s`, minutes })).sort((a, b) => b.minutes - a.minutes).slice(0, TOP)),
      several("Audio language", [...audio].map(([name, minutes]) => ({ name, minutes }))),
    ],
  };
}

// A breakdown that says something only when there is more than one to tell apart.
const several = (heading, items) => (items.length > 1 ? shares(heading, items) : null);

const FORMS = { audiobooks: "Audiobooks", books: "Books", comics: "Comics", manga: "Manga" };

// An edition's cover, drawn from its title when it has none.
function bookCover({ edition_id: id, title }) {
  const box = art(`/api/v1/books/editions/${id}/cover.jpg`, title);
  const img = box.querySelector("img");
  img.addEventListener("error", () => img.replaceWith(drawnArt(title, { named: true })), { once: true });
  return box;
}

function read({ said }, leave) {
  const top = said.top_titles[0];
  const sitting = said.longest_sitting;
  return {
    pictures: said.top_titles.map((t) => bookCover(t.title)),
    favourite: top?.minutes ? `You spent the most time with ${top.title.title}: ${longTime(top.minutes)}.` : null,
    figures: [
      fact("Finished", said.finished, `of the ${number.format(said.started)} you read from`),
      said.pages ? fact("Pages", said.pages, "in comics and PDFs") : null,
      fact("Sittings", said.sittings),
      sitting && fact("Longest sitting", shortTime(sitting.minutes), [sitting.title?.title, longDate(sitting.date)].filter(Boolean).join(", ")),
      said.again ? fact("Read again", said.again) : null,
      busiest(said),
    ],
    titles: titleList("Most time with", said.top_titles.map(({ title, minutes, finished }) => ({
      picture: bookCover(title),
      name: title.title,
      href: `#/books/${title.edition_id}`,
      detail: [title.authors.join(", ") || title.series, finished ? "finished" : null].filter(Boolean).join(", "),
      time: shortTime(minutes),
      out: { kind: "edition", id: title.edition_id, name: title.title },
    })), leave),
    breakdowns: [
      several("What you read", said.forms.map(({ form, minutes }) => ({ name: FORMS[form] ?? form, minutes })).sort((a, b) => b.minutes - a.minutes)),
      shares("Authors", said.authors),
      shares("Genres", said.genres),
    ],
  };
}

function heard({ said, music, from }) {
  const age = said.listening_age;
  // Someone's first listens would call every artist they know new.
  const listened = from !== null && said.since && new Date(`${said.since}T00:00:00`) < new Date(from * 1000);
  const { decided, finished } = music.finish;
  const top = music.top_artists[0];
  const plays = (n) => plural(n, "play", "plays");
  const square = (src, name) => cover(src, "", name);
  const songs = music.top_songs.map(({ track, plays: n }) => ({
    picture: square(track.cover, track.title),
    name: track.title,
    href: track.album_id ? `#/music/albums/${track.album_id}` : null,
    detail: track.artist ?? track.album_artist,
    time: plays(n),
  }));
  const albums = music.top_albums.map(({ album, plays: n }) => ({
    picture: square(album.cover, album.title),
    name: album.title,
    href: `#/music/albums/${album.id}`,
    detail: album.artist,
    time: plays(n),
  }));
  const artist = (a, detail, time) => ({ picture: square(a.portrait, a.name), name: a.name, href: `#/music/artists/${a.id}`, detail, time });
  return {
    pictures: music.top_albums.map(({ album }) => square(album.cover, album.title)),
    favourite: top ? `You played ${top.artist.name} the most: ${plays(top.plays)}.` : null,
    figures: [
      fact("Plays", said.plays),
      fact("Songs", music.songs),
      fact("Artists", music.artists),
      listened && said.new_artists ? fact("New artists", said.new_artists, "first played in this time") : null,
      decided >= 3 ? fact("Played to the end", `${share(finished, decided)}%`) : null,
      busiest(said),
      age && fact("Listening age", age.age, `from playing ${age.from_year} to ${age.to_year} most`),
    ],
    titles: titleList("Artists you played most", music.top_artists.map(({ artist: a, plays: n }) => artist(a, null, plays(n)))),
    breakdowns: [
      titleList("Songs", songs),
      titleList("Albums", albums),
      shares("Genres", said.genres),
      listened ? titleList("New to you", said.top_new_artists.map((n) => artist(n.artist, `First played ${longDate(n.first_played)}`, plays(n.plays)))) : null,
    ],
  };
}

// ---------- Titles, and leaving one out ----------

function titleList(heading, items, leave = null) {
  return unlessEmpty(items, () =>
    h(
      "section",
      {},
      h("h2", {}, heading),
      h(
        "ol",
        { class: "stats-titles" },
        items.map(({ picture, name, href, detail, time, out }) =>
          h(
            "li",
            {},
            picture,
            h("div", {}, href ? h("a", { href, class: "clip", title: name, "data-key": `title-${href}` }, name) : h("span", { class: "clip", title: name }, name), detail ? h("span", { class: "meta clip", title: detail }, detail) : null),
            h("span", { class: "stats-time" }, time),
            out && leave ? outButton(out, leave) : null,
          ),
        ),
      ),
    ),
  );
}

function outButton(out, leave) {
  const label = `Leave ${out.name} out of your stats`;
  const button = h("button", { type: "button", class: "icon", "aria-label": label, title: "Leave out of your stats", "data-key": `out-${out.kind}-${out.id}` }, icon("hide"));
  button.addEventListener("click", () => leave(button, out, true));
  return button;
}

function backButton(title, words, key, leave) {
  const button = h("button", { type: "button", class: "quiet", "data-key": key, "aria-label": `${words}: ${title.name}` }, words);
  button.addEventListener("click", () => leave(button, title, false));
  return button;
}

const undoLine = (title, leave) =>
  h("div", { class: "stats-undo" }, h("p", {}, `${title.name} is left out of your stats.`), backButton(title, "Undo", "undo", leave));

// Everything kept out, whichever of the pages it counts on, each with the way back.
function leftOut(items, leave) {
  return unlessEmpty(items, () =>
    h(
      "section",
      {},
      h("h2", {}, "Left out of your stats"),
      h("p", { class: "note" }, "Your history of these is still kept. Let one back in and all of it counts again."),
      h(
        "ul",
        { class: "stats-out" },
        items.map(({ kind, id, title }) => {
          const name = title?.title ?? "A title you can no longer open";
          return h("li", {}, h("span", {}, name), backButton({ kind, id, name }, "Let back in", `in-${kind}-${id}`, leave));
        }),
      ),
    ),
  );
}
