// What a season on a series' Manage page says of its files: how many of its episodes are on
// disk, and the state that shows it. `here` is the season as GET /series/{id} lists it (its
// episodes in the order the series follows, and the files' episodes), or nothing when none of
// it is on disk; `ordered` says whether the series has an order to go by (`hasOrder`). A
// season the order doesn't have holds files named for another order: it shows as not in this
// order, never as complete. And the words for choosing another order. No imports, so Node's tests load it as it is.

const number = new Intl.NumberFormat();
const episodes = (n) => `${number.format(n)} ${n === 1 ? "episode" : "episodes"}`;

// Whether a series (GET /series/{id}) has an order to go by: it's matched, and the order's
// episodes are in.
export function hasOrder(series) {
  return Boolean(series?.episode_order) && (series.seasons ?? []).some((s) => s.episodes > 0);
}

export function seasonCount(here, ordered) {
  if (!here) return { words: "Nothing on disk", state: "missing" };
  if (ordered && here.episodes === 0) {
    return { words: `${episodes(here.available)} on disk, not in this episode order`, state: "waiting" };
  }
  return {
    words: `${here.available} of ${episodes(here.episodes || here.available)}`,
    state: here.available >= here.episodes ? "have" : "missing",
  };
}

// TMDB's types of episode groups in a few words, and how usual it is for files to be named by
// one: the lower, the more usual.
const ORDERS = {
  1: ["as it aired", 1],
  2: ["absolute", 5],
  3: ["as it's on disc", 4],
  4: ["as it's streamed", 3],
  5: ["story arcs", 6],
  6: ["seasons", 1],
  7: ["as it aired", 1],
};
const parts = (n, one, many) => `${number.format(n)} ${n === 1 ? one : many}`;

// What an episode group is, for choosing it: "one list of 1,180 episodes", "55 arcs, 1,219
// episodes", or, for a few seasons, how many episodes each has.
export function groupSize(group) {
  const counts = group.seasons.map((s) => s.episodes);
  const all = episodes(counts.reduce((sum, n) => sum + n, 0));
  if (!counts.length) return "no episodes";
  if (counts.length === 1) return `one list of ${all}`;
  if (group.kind === 5) return `${parts(counts.length, "arc", "arcs")}, ${all}`;
  if (counts.length > 6) return `${parts(counts.length, "season", "seasons")}, ${all}`;
  return `${parts(counts.length, "season", "seasons")} of ${counts.slice(0, -1).join(", ")} and ${counts.at(-1)} episodes`;
}

// What kind of order a group is, when TMDB says.
export function groupKind(group) {
  return ORDERS[group.kind]?.[0] ?? null;
}

// The groups with the likeliest first: the one suggested, those that hold the most of the
// files' episodes, then those files are most usually named by.
export function likeliestFirst(groups, suggested) {
  const usual = (g) => ORDERS[g.kind]?.[1] ?? 7;
  return [...groups].sort(
    (a, b) =>
      (b.group_id === suggested) - (a.group_id === suggested) ||
      b.exact - a.exact ||
      b.covered - a.covered ||
      usual(a) - usual(b) ||
      a.name.localeCompare(b.name),
  );
}
