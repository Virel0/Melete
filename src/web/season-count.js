// What a season on a series' Manage page says of its files: how many of its episodes are on
// disk, and the state that shows it. `here` is the season as GET /series/{id} lists it (its
// episodes in the order the series follows, and the files' episodes), or nothing when none of
// it is on disk; `ordered` says whether the series has an order to go by (`hasOrder`). A
// season the order doesn't have holds files named for another order: it shows as not in this
// order, never as complete. No imports, so Node's tests load it as it is.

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
