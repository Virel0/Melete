// The pieces a stats page (stats.js) is built from, each from plain figures:
//
// - lead(title, sentence, pictures, more): the headline, with the favourites' pictures beside it
//   and `more` (a link, say) under it.
// - facts(items): figures side by side, each { name, value, detail }; nulls are left out.
// - timeChart(cols, { chosen, choose }): time per day, month or year as columns, one of
//   which is chosen (a press, or the arrow keys) and told about under them.
// - shares(heading, items): time per genre, studio and so on, as bars, most first.
// - weekHours(week): the hours of the week, stronger colour for more time.
// - asTables(cols, week, { open, toggled }): the same as tables, for whoever would rather read them.
//
// Sizes and colours go through the style object: the page's policy refuses style attributes.

import { h } from "/web/lib.js";
import { unlessEmpty } from "/web/page-parts.js";
import { favouriteHour, longTime, longestDay, shortTime } from "/web/stats-figures.js";

const format = (options) => {
  const formatter = new Intl.DateTimeFormat(undefined, options);
  return (date) => formatter.format(date);
};
const dayWords = format({ weekday: "long", day: "numeric", month: "long" });
const dayOnly = format({ day: "numeric", month: "long" });
const monthWords = format({ month: "long", year: "numeric" });
const monthShort = format({ month: "short" });
const hourWords = format({ hour: "numeric", minute: "2-digit" });
const weekdayWords = format({ weekday: "long" });
const weekdayShort = format({ weekday: "short" });

// "2028-03-14" or "2028-03" as a local date.
const dateOf = (key) => {
  const [y, m, d] = key.split("-").map(Number);
  return new Date(y, (m ?? 1) - 1, d ?? 1);
};
// Monday, 1 January 2024, and the days after it.
const weekday = (i) => new Date(2024, 0, 1 + i);
const oclock = (hour) => hourWords(new Date(2024, 0, 1, hour));

export const longDate = (date) => dayWords(dateOf(date));

// A column's whole name: "Friday, 14 March", "March 2028" or "2028".
const columnName = (key) => (key.length === 10 ? dayWords(dateOf(key)) : key.length === 7 ? monthWords(dateOf(key)) : key);
// Its label under it: every fifth day, else each month or year.
function columnLabel(key) {
  if (key.length === 7) return monthShort(dateOf(key));
  if (key.length === 4) return key;
  const day = dateOf(key).getDate();
  return day === 1 || day % 5 === 0 ? String(day) : "";
}

export function lead(title, sentence, pictures, more = null) {
  return h(
    "header",
    { class: "stats-lead" },
    h("div", {}, h("h1", {}, title), sentence ? h("p", {}, sentence) : null, more),
    unlessEmpty(pictures, (all) => h("div", { class: "stats-wall", "data-count": String(all.length), "aria-hidden": "true" }, all)),
  );
}

export function facts(items) {
  return h(
    "dl",
    { class: "stats-facts" },
    items.filter(Boolean).map(({ name, value, detail }) =>
      h("div", {}, h("dt", {}, name), h("dd", {}, value, detail ? h("small", {}, detail) : null)),
    ),
  );
}

// What's told about a column: its time, how that compares with the one before, its longest day.
function told(cols, at, first = "") {
  const { key, minutes, days } = cols[at];
  if (!minutes) return `${columnName(key)}: nothing.`;
  const said = [`${first}${columnName(key)}: ${longTime(minutes)}.`];
  if (key.length === 10) return said[0];
  const before = cols[at - 1];
  if (before?.minutes) said.push(`${minutes >= before.minutes ? "Up" : "Down"} from ${shortTime(before.minutes)} in ${columnName(before.key)}.`);
  const longest = longestDay(days);
  if (longest) said.push(`Longest day: ${dayOnly(dateOf(longest.date))}, ${shortTime(longest.minutes)}.`);
  return said.join(" ");
}

const HEADINGS = { 10: "Day by day", 7: "Month by month", 4: "Year by year" };

export function timeChart(cols, { chosen, choose }) {
  const most = Math.max(...cols.map((c) => c.minutes));
  const busiest = cols.findLastIndex((c) => c.minutes === most);
  let at = cols.findIndex((c) => c.key === chosen);
  const readout = h("p", { class: "stats-readout", role: "status" });
  const daily = cols[0].key.length === 10;
  const buttons = cols.map((c) => {
    const bar = h("span", { class: "stats-bar" });
    bar.style.setProperty("--part", most ? String(c.minutes / most) : "0");
    return h(
      "button",
      { type: "button", "data-key": `col-${c.key}`, "aria-label": `${columnName(c.key)}: ${c.minutes ? shortTime(c.minutes) : "nothing"}`, title: `${columnName(c.key)}: ${c.minutes ? shortTime(c.minutes) : "nothing"}` },
      daily ? null : h("span", { class: "stats-value" }, c.minutes ? shortTime(c.minutes) : ""),
      bar,
      h("span", { class: "stats-label" }, columnLabel(c.key)),
    );
  });
  const mark = () => {
    const stop = at < 0 ? busiest : at;
    buttons.forEach((b, i) => {
      b.setAttribute("aria-pressed", String(i === at));
      b.tabIndex = i === stop ? 0 : -1;
      b.classList.toggle("busiest", i === busiest && most > 0);
    });
    readout.textContent = at < 0 ? told(cols, busiest, daily ? "Most on " : "Most in ") : told(cols, at);
  };
  const pick = (i, press = false) => {
    at = press && i === at ? -1 : i;
    choose(at < 0 ? null : cols[at].key);
    mark();
  };
  buttons.forEach((b, i) => b.addEventListener("click", () => pick(i, true)));
  const row = h("div", { class: `stats-columns${daily ? " daily" : ""}`, role: "group", "aria-label": HEADINGS[cols[0].key.length] }, buttons);
  row.addEventListener("keydown", (event) => {
    const from = buttons.indexOf(event.target);
    const to = { ArrowLeft: from - 1, ArrowRight: from + 1, Home: 0, End: buttons.length - 1 }[event.key];
    if (from < 0 || to === undefined) return;
    event.preventDefault();
    if (!buttons[to]) return;
    pick(to);
    buttons[to].focus();
  });
  mark();
  return h("section", {}, h("h2", {}, HEADINGS[cols[0].key.length]), row, readout);
}

export function shares(heading, items) {
  return unlessEmpty(items, () => {
    const most = Math.max(...items.map((i) => i.minutes));
    return h(
      "section",
      {},
      h("h2", {}, heading),
      h(
        "ul",
        { class: "stats-shares" },
        items.map(({ name, minutes }) => {
          const bar = h("span", { class: "stats-share", "aria-hidden": "true" }, h("span", {}));
          bar.firstChild.style.setProperty("width", `${most ? (100 * minutes) / most : 0}%`);
          return h("li", {}, h("span", { class: "clip", title: name }, name), bar, h("span", { class: "stats-time" }, shortTime(minutes)));
        }),
      ),
    );
  });
}

export function weekHours(week) {
  const best = favouriteHour(week);
  if (!best) return null;
  const favourite = `${weekdayWords(weekday(best.day))} at ${oclock(best.hour)}`;
  const cells = week.flatMap((hours, day) => [
    h("span", {}, weekdayShort(weekday(day))),
    ...hours.map((minutes, hour) => {
      const cell = h("i", { title: `${weekdayWords(weekday(day))}, ${oclock(hour)}: ${minutes ? shortTime(minutes) : "nothing"}` });
      cell.style.setProperty("--part", `${minutes ? Math.round(15 + (85 * minutes) / best.minutes) : 0}%`);
      return cell;
    }),
  ]);
  const key = [0, 20, 45, 70, 100].map((part) => {
    const cell = h("i", {});
    cell.style.setProperty("--part", `${part}%`);
    return cell;
  });
  return h(
    "section",
    {},
    h("h2", {}, "Hours of the week"),
    h("p", { class: "note" }, `Your favourite hour is ${favourite}.`),
    h(
      "div",
      { class: "stats-week", role: "img", "aria-label": `Time in each hour of the week, most on ${favourite}. The tables below have each day's.` },
      cells,
      h("span", {}),
      [0, 6, 12, 18].map((hour) => h("span", { class: "stats-hour" }, oclock(hour))),
    ),
    h("p", { class: "stats-key", "aria-hidden": "true" }, "Less", key, "More"),
  );
}

export function asTables(cols, week, { open, toggled }) {
  const table = (caption, first, rows) =>
    h(
      "table",
      {},
      h("caption", {}, caption),
      h("thead", {}, h("tr", {}, h("th", { scope: "col" }, first), h("th", { scope: "col" }, "Time"))),
      h("tbody", {}, rows.map(([name, minutes]) => h("tr", {}, h("th", { scope: "row" }, name), h("td", {}, minutes ? shortTime(minutes) : "0")))),
    );
  const box = h(
    "details",
    { class: "stats-tables", open },
    h("summary", { "data-key": "tables" }, "Show as tables"),
    h(
      "div",
      {},
      table(HEADINGS[cols[0].key.length], cols[0].key.length === 10 ? "Day" : cols[0].key.length === 7 ? "Month" : "Year", cols.map((c) => [columnName(c.key), c.minutes])),
      table("Days of the week", "Day", week.map((hours, day) => [weekdayWords(weekday(day)), hours.reduce((a, b) => a + b, 0)])),
    ),
  );
  box.addEventListener("toggle", () => toggled(box.open));
  return box;
}
