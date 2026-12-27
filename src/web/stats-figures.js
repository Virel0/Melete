// What the stats pages (stats.js) work out for themselves: which seconds a period covers, the
// browser's clock as the server asks for it, and figures in words. No imports, so Node's tests
// load it as it is.

const DAY = 86400;
const WEEKDAYS = 7;

const seconds = (date) => Math.floor(date.getTime() / 1000);

export const PERIODS = [
  ["month", "This month"],
  ["year", "This year"],
  ["last", "Last year"],
  ["all", "All time"],
];

// What a period covers, in Unix seconds, and what it's compared with: as much of the month or
// year before, so half a year isn't held against a whole one. All time has no start and nothing
// before it.
export function span(period, now = new Date()) {
  const [year, month] = [now.getFullYear(), now.getMonth()];
  if (period === "all") return { from: null, to: null, before: null };
  if (period === "last") {
    const [first, start, end] = [year - 2, year - 1, year].map((y) => seconds(new Date(y, 0, 1)));
    return { from: start, to: end, before: { from: first, to: start, words: `in ${year - 2}` } };
  }
  if (period === "year") {
    // 29 February has no day of its own the year before: the moment March began there.
    const then = new Date(now);
    then.setFullYear(year - 1);
    return {
      from: seconds(new Date(year, 0, 1)),
      to: null,
      before: { from: seconds(new Date(year - 1, 0, 1)), to: seconds(then), words: `by this day in ${year - 1}` },
    };
  }
  const start = new Date(year, month, 1);
  const earlier = new Date(year, month - 1, 1);
  // The month before may be shorter: its end is as far as it goes.
  const then = new Date(year, month - 1, now.getDate(), now.getHours(), now.getMinutes(), now.getSeconds());
  const name = new Intl.DateTimeFormat(undefined, { month: "long" }).format(earlier);
  return {
    from: seconds(start),
    to: null,
    before: { from: seconds(earlier), to: Math.min(seconds(then), seconds(start)), words: `by this day in ${name}` },
  };
}

// The offset from UTC when a stretch of time begins, and where it changes until `to`, as the
// stats routes take them. `offsetAt` answers for a moment in Unix seconds.
export function clockQuery(from, to, offsetAt = (at) => -new Date(at * 1000).getTimezoneOffset()) {
  const changes = [];
  const first = offsetAt(from);
  let [at, offset] = [from, first];
  while (at < to) {
    const next = Math.min(at + 7 * DAY, to);
    if (offsetAt(next) !== offset) {
      // The very second it changes in: the first with another offset.
      let [low, high] = [at, next];
      while (high - low > 1) {
        const mid = Math.floor((low + high) / 2);
        if (offsetAt(mid) === offset) low = mid;
        else high = mid;
      }
      offset = offsetAt(high);
      changes.push(`${high}:${offset}`);
      at = high;
    } else {
      at = next;
    }
  }
  return { offset_minutes: String(first), ...(changes.length ? { offset_changes: changes.slice(-200).join(",") } : {}) };
}

const count = (n, one) => `${n.toLocaleString()} ${one}${n === 1 ? "" : "s"}`;

// "9 days, 3 hours", "5 hours, 12 minutes", "42 minutes": the two largest parts.
export function longTime(minutes) {
  const [days, hours, rest] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24, minutes % 60];
  const parts = days ? [[days, "day"], [hours, "hour"]] : hours ? [[hours, "hour"], [rest, "minute"]] : [[rest, "minute"]];
  return parts.filter(([n], i) => n || !i).map(([n, one]) => count(n, one)).join(", ");
}

// "59 h", "3 h 10 min", "45 min": whole hours from ten on.
export function shortTime(minutes) {
  if (minutes < 60) return `${minutes} min`;
  if (minutes >= 600) return `${Math.round(minutes / 60).toLocaleString()} h`;
  return `${Math.floor(minutes / 60)} h${minutes % 60 ? ` ${minutes % 60} min` : ""}`;
}

// "That's 22 hours more than by this day in 2027.", or null with nothing to compare.
export function compared(minutes, before, words) {
  if (!before) return null;
  const apart = Math.abs(minutes - before);
  if (apart < 30) return `That's about as much as ${words}.`;
  const about = apart < 600 ? longTime(apart) : count(Math.round(apart / 60), "hour");
  return `That's ${about} ${minutes > before ? "more" : "less"} than ${words}.`;
}

// A share in whole per cent, or null of nothing.
export const share = (part, whole) => (whole ? Math.min(100, Math.round((100 * part) / whole)) : null);

const pad = (n) => String(n).padStart(2, "0");

// The columns a period is drawn as: a month's days, a year's months, and for all time the
// months of its first year on, or its years once there are more than twelve. Each has its key
// ("2028-03-14", "2028-03", "2028"), its minutes, and the days with any time under it.
export function columns(period, { days, months }, now = new Date()) {
  const under = (key) => days.filter((d) => d.date.startsWith(key));
  const total = (key) => under(key).reduce((sum, d) => sum + d.minutes, 0);
  const year = now.getFullYear();
  if (period === "month") {
    const month = `${year}-${pad(now.getMonth() + 1)}`;
    const last = new Date(year, now.getMonth() + 1, 0).getDate();
    return Array.from({ length: last }, (_, i) => `${month}-${pad(i + 1)}`).map((key) => ({ key, minutes: total(key), days: under(key) }));
  }
  const monthly = new Map(months.map((m) => [m.month, m.minutes]));
  const ofMonths = (keys) => keys.map((key) => ({ key, minutes: monthly.get(key) ?? 0, days: under(key) }));
  if (period !== "all") {
    const which = period === "last" ? year - 1 : year;
    return ofMonths(Array.from({ length: 12 }, (_, i) => `${which}-${pad(i + 1)}`));
  }
  if (!months.length) return [];
  const [firstYear, firstMonth] = months[0].month.split("-").map(Number);
  const spanned = (year - firstYear) * 12 + now.getMonth() + 1 - firstMonth + 1;
  if (spanned <= 12) {
    return ofMonths(
      Array.from({ length: Math.max(spanned, 1) }, (_, i) => {
        const at = new Date(firstYear, firstMonth - 1 + i, 1);
        return `${at.getFullYear()}-${pad(at.getMonth() + 1)}`;
      }),
    );
  }
  return Array.from({ length: year - firstYear + 1 }, (_, i) => String(firstYear + i)).map((key) => ({
    key,
    minutes: months.filter((m) => m.month.startsWith(key)).reduce((sum, m) => sum + m.minutes, 0),
    days: under(key),
  }));
}

// The day with the most time among `days`, the latest of a tie; null of none.
export const longestDay = (days) => days.reduce((best, d) => (!best || d.minutes >= best.minutes ? d : best), null);

// The hour of the week with the most time, as { day (0 is Monday), hour }; null with none.
export function favouriteHour(week) {
  let best = null;
  for (let day = 0; day < WEEKDAYS; day += 1) {
    week[day].forEach((minutes, hour) => {
      if (minutes > (best?.minutes ?? 0)) best = { day, hour, minutes };
    });
  }
  return best;
}

// The yearly Replay opens on 1 December of its year, and stays.
export const replayOpens = (year, now) => year < now.getFullYear() || (year === now.getFullYear() && now.getMonth() === 11);
// The last year whose Replay is open.
export const replayYear = (now) => now.getFullYear() - (now.getMonth() === 11 ? 0 : 1);
// The year whose Replay is news: December's, and in January the one just ended; else null.
export const replayInSeason = (now) => ([0, 11].includes(now.getMonth()) ? replayYear(now) : null);
