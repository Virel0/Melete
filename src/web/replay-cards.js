// The cards of a yearly Replay (replay.js), each from the server's figures (`GET /me/replay`):
// cardOf(key, story, played) gives { name, wide, picture, nodes }, its name for screen readers,
// a class for its layout, whose picture lies behind it and what's on it. `played` keeps what was
// guessed. The words are Melete's; which cards there are and their order come from the server.

import { art } from "/web/cards.js";
import { h, number, plural } from "/web/lib.js";
import { longTime, shortTime } from "/web/stats-figures.js";

const PASTIMES = {
  anime: { name: "Anime", more: "You watched more anime", less: "You watched less anime" },
  movies: { name: "Movies", more: "You watched more movies", less: "You watched fewer movies" },
  shows: { name: "Shows", more: "You watched more shows", less: "You watched fewer shows" },
  books: { name: "Books", more: "You read more", less: "You read less" },
  music: { name: "Music", more: "You listened to more music", less: "You listened to less music" },
};

const formatted = (options) => (date) => new Intl.DateTimeFormat(undefined, options).format(date);
const monthName = formatted({ month: "long" });
const monthLetter = formatted({ month: "narrow" });
const dayName = formatted({ day: "numeric", month: "long" });
const weekdayName = formatted({ weekday: "long", day: "numeric", month: "long" });
const hourName = formatted({ hour: "numeric" });
// "2028-02-13" as a local date.
const dateOf = (text) => {
  const [y, m, d] = text.split("-").map(Number);
  return new Date(y, m - 1, d);
};
const atHour = (hour) => hourName(new Date(2024, 0, 1, hour));

const picture = (title) => {
  const box = art(title.poster ?? title.cover ?? title.portrait ?? null, title.title ?? title.name);
  if (title.kind === "album" || !title.kind) box.classList.add("square");
  return box;
};
const heading = (...words) => h("h2", {}, words);
const words = (...said) => h("p", {}, said);
const big = (value, unit) => h("p", { class: value.length > 6 ? "replay-big long" : "replay-big" }, value, unit ? h("small", {}, unit) : null);

// What a title took: "148 episodes and 2 days, 11 hours".
function took({ title, minutes, finished }) {
  const counted = {
    series: finished && plural(finished, "episode", "episodes"),
    book_series: finished && plural(finished, "book", "books"),
    album: finished && plural(finished, "song played", "songs played"),
  }[title.kind];
  return [counted, longTime(minutes)].filter(Boolean).join(" and ");
}

// Bars of time per pastime, most first.
function parts(list) {
  const most = Math.max(...list.map((p) => p.minutes), 1);
  return h(
    "ul",
    { class: "replay-parts" },
    list.map(({ pastime, minutes }) => {
      const bar = h("span", { class: "replay-bar", "aria-hidden": "true" });
      bar.style.setProperty("--part", String(minutes / most));
      return h("li", {}, h("span", {}, PASTIMES[pastime].name), bar, h("span", {}, shortTime(minutes)));
    }),
  );
}

// The hours of the day around a dial, midnight at the top; the fullest in the accent.
function dial({ minutes, fullest }) {
  const NS = "http://www.w3.org/2000/svg";
  const make = (tag, attributes, text) => {
    const el = document.createElementNS(NS, tag);
    for (const [name, value] of Object.entries(attributes)) el.setAttribute(name, value);
    if (text) el.textContent = text;
    return el;
  };
  const most = Math.max(...minutes, 1);
  const svg = make("svg", { viewBox: "-110 -110 220 220", class: "replay-dial", role: "img", "aria-label": `Time by the hour of the day, most at ${atHour(fullest)}` });
  minutes.forEach((m, hour) => {
    const long = 4 + (56 * m) / most;
    svg.append(make("rect", { x: -7, y: -40 - long, width: 14, height: long, rx: 3, transform: `rotate(${hour * 15})`, class: hour === fullest ? "fullest" : "" }));
  });
  for (const hour of [0, 6, 12, 18]) {
    const turn = (hour * Math.PI) / 12;
    svg.append(make("text", { x: Math.sin(turn) * 28, y: -Math.cos(turn) * 28 + 5, "text-anchor": "middle" }, String(hour)));
  }
  return svg;
}

const cards = {
  opening: ({ year, over, top }) => ({
    name: "Opening",
    picture: top?.title,
    nodes: [big(String(year)), heading(over ? "Films, stories and songs. Here's your year." : "Films, stories and songs. Here's your year so far.")],
  }),
  total: ({ total, over, top_five: five, top }) => {
    const [days, hours] = [Math.floor(total.minutes / 1440), Math.floor((total.minutes % 1440) / 60)];
    const late = total.parts.filter((p) => p.since).map((p) => ({ name: PASTIMES[p.pastime].name, since: dayName(dateOf(p.since)) }));
    return {
      name: "Total time",
      wide: "beside",
      picture: (five?.[1] ?? top)?.title,
      nodes: [
        h(
          "div",
          {},
          words(over ? "You spent" : "So far you've spent"),
          days ? big(number.format(days), `${days === 1 ? "day" : "days"}${hours ? ` and ${plural(hours, "hour", "hours")}` : ""}`) : big(number.format(hours), hours === 1 ? "hour" : "hours"),
          words(`On ${plural(total.days, "day", "days")} of the year.`),
          // What Melete only began to keep during the year holds only part of it.
          late.length ? h("p", { class: "replay-note" }, `${late.map((l) => `${l.name} from ${l.since}`).join(", ")}: that's when the record begins.`) : null,
        ),
        parts(total.parts),
      ],
    };
  },
  guess: ({ guess, top }, played) => {
    const right = (t) => t.kind === top.title.kind && t.id === top.title.id;
    const said = h("p", { role: "status" }, "Pick one.");
    const buttons = guess.titles.map((t) => h("button", { type: "button" }, picture(t), h("span", {}, t.title)));
    const reveal = () => {
      const guessed = guess.titles[played.guess];
      said.textContent = right(guessed) ? "That's the one." : `It was ${top.title.title}.`;
      buttons.forEach((b, i) => {
        b.setAttribute("aria-pressed", String(i === played.guess));
        b.classList.toggle("answer", right(guess.titles[i]));
      });
    };
    buttons.forEach((b, i) =>
      b.addEventListener("click", () => {
        played.guess = i;
        reveal();
      }),
    );
    if (played.guess !== undefined) reveal();
    return { name: "A guess", nodes: [heading("Which one took most of your time?"), h("div", { class: "replay-guess" }, buttons), said] };
  },
  top: ({ top }) => ({
    name: "Your top title",
    wide: "beside art",
    picture: top.title,
    nodes: [picture(top.title), h("div", {}, heading(top.title.title), words(`${took(top)}. The last time was ${dayName(dateOf(top.last_on))}.`))],
  }),
  top_five: ({ top_five: five }) => ({
    name: "Your favourites",
    picture: five[1].title,
    nodes: [heading(`Your top ${["three", "four", "five"][five.length - 3]}`), list(five.map((t) => [t.title, t.title.title, shortTime(t.minutes)]))],
  }),
  music: ({ music }) => {
    const song = music.top_songs[0];
    return {
      name: "Your music",
      picture: { ...music.top_artists[0].artist },
      nodes: [
        heading("The artists you played most"),
        list(music.top_artists.map(({ artist, plays }) => [artist, artist.name, plural(plays, "play", "plays")])),
        song ? words(`Your song of the year: ${song.track.title}, ${plural(song.plays, "play", "plays")}.`) : null,
      ],
    };
  },
  listening_age: ({ year, listening_age: { age, from_year: from, to_year: to, top_songs: songs } }) => ({
    name: "Your listening age",
    wide: "beside",
    picture: songs[0]?.track,
    nodes: [
      h(
        "div",
        {},
        words("Your listening age is"),
        big(String(age)),
        words(`You played music from ${from} to ${to} the most. Someone who was 18 in the middle of that is ${age} in ${year}.`),
      ),
      songs.length ? list(songs.map(({ track, plays }) => [track, track.title, plural(plays, "play", "plays")])) : null,
    ],
  }),
  months: ({ year, months, top_five: five, top }) => {
    const most = Math.max(...months.minutes, 1);
    const month = (i) => monthName(new Date(year, i, 1));
    const chart = h(
      "div",
      { class: "replay-months", role: "img", "aria-label": months.minutes.map((m, i) => `${month(i)} ${shortTime(m)}`).join(", ") },
      months.minutes.map((m, i) => {
        const bar = h("span", { class: "replay-column" });
        bar.style.setProperty("--part", String(m / most));
        return h("div", { class: i === months.fullest - 1 ? "fullest" : null }, bar, h("span", {}, monthLetter(new Date(year, i, 1))));
      }),
    );
    return {
      name: "Month by month",
      picture: (five?.[2] ?? top)?.title,
      nodes: [heading(`${month(months.fullest - 1)} was your fullest month`), words(`${longTime(most)}, more than any other.`), chart],
    };
  },
  hours: ({ hours, top_five: five, top }) => {
    const at = hours.fullest;
    const when = at < 5 ? "You're a night owl" : at < 11 ? "Mornings are yours" : at < 17 ? "Afternoons are yours" : at < 21 ? "Evenings are yours" : "You come alive late";
    return {
      name: "Time of day",
      wide: "beside",
      picture: (five?.[3] ?? top)?.title,
      nodes: [dial(hours), h("div", {}, heading(when), words(`The hour from ${atHour(at)} was your fullest, all year round.`))],
    };
  },
  surprise: ({ surprise: { what, date, amount, title }, top }) => {
    const day = weekdayName(dateOf(date));
    const [value, unit, said] =
      what === "episodes_in_a_day"
        ? [number.format(amount), "episodes in a day", `${day} belonged to ${title?.title ?? "one series"}`]
        : what === "long_sitting"
          ? [shortTime(amount), "in one sitting", `${day}, with ${title?.title ?? "one book"}`]
          : [shortTime(amount), "in one day", `${day} was your fullest day`];
    return { name: "One day", picture: title ?? top?.title, nodes: [big(value, unit), heading(said)] };
  },
  last_year: ({ year, over, last_year: { parts: changed }, top }) => {
    const [first, ...rest] = changed;
    const line = ({ minutes, last_minutes: before }) => `${longTime(minutes)}, ${minutes === before ? "as before" : `${minutes > before ? "up" : "down"} from ${longTime(before)}`}`;
    const change = first.minutes - first.last_minutes;
    return {
      name: "Against the year before",
      picture: top?.title,
      nodes: [
        // The biggest change comes first, so with none here there's none at all.
        heading(change ? `${PASTIMES[first.pastime][change > 0 ? "more" : "less"]} than in ${year - 1}` : `Just as much as in ${year - 1}`),
        change ? big(`${change > 0 ? "+" : "−"}${shortTime(Math.abs(change))}`) : null,
        words(`${line(first)}${over ? "" : " by this day"}.`),
        rest.length ? h("p", { class: "replay-note" }, `${rest.map((p) => `${PASTIMES[p.pastime].name}: ${shortTime(p.minutes)}, from ${shortTime(p.last_minutes)}`).join(". ")}.`) : null,
      ],
    };
  },
  ranked: ({ ranked: { titles } }) => ({
    name: "Your own ranking",
    picture: titles[0],
    nodes: [heading(titles.length > 1 ? "And the ones you ranked highest" : "And the one you ranked highest"), list(titles.map((t) => [t, t.title, t.by ?? (t.year ? String(t.year) : "")])), words("Your order, not a count of hours.")],
  }),
  summary: ({ year, over, summary, top }) => ({
    name: "Your year in short",
    picture: top?.title,
    nodes: [
      heading(over ? `Your ${year}` : `Your ${year}, so far`),
      h(
        "dl",
        { class: "replay-summed" },
        [["Everything", longTime(summary.minutes)], ["Days with something on", number.format(summary.days)], ...summary.parts.map((p) => [PASTIMES[p.pastime].name, p.top?.title.title ?? shortTime(p.minutes)])].map(([name, value]) =>
          h("div", {}, h("dt", {}, name), h("dd", {}, value)),
        ),
      ),
    ],
  }),
};

function list(items) {
  return h(
    "ol",
    { class: "replay-list" },
    items.map(([of, name, detail]) => h("li", {}, picture(of), h("span", { class: "clip" }, name), h("span", { class: "clip" }, detail))),
  );
}

// The story's cards by key, an opening before the server's. One this page doesn't know is left out.
export const cardKeys = (story) => (story.cards.length ? ["opening", ...story.cards.filter((key) => Object.hasOwn(cards, key))] : []);
export const cardOf = (key, story, played) => cards[key](story, played);
