// Filler in a series' episode list and in what plays next. An episode is as GET
// /series/{id}/seasons/{season} lists it: its `filler` is what the series' filler data says it
// is ("filler", "mixed", "anime-canon", "canon"), or null when it has no mark. Someone who skips
// filler in a series passes over only "filler" going forward: mixed, anime-canon and canon
// episodes are story, and so is one without a mark, so data out of date can only mean a filler
// episode plays, never that a story episode is skipped. No imports, so Node's tests load it as
// it is.

// The tag an episode's row carries, whether or not filler is skipped: "Filler", "Mixed" (part
// filler, part story, so never skipped), or null.
export function fillerTag(e) {
  if (e.filler === "filler") return "Filler";
  if (e.filler === "mixed") return "Mixed";
  return null;
}

// The credit a series' filler data asks for (its `filler_source`, from GET /series/{id}) in
// pieces to show: text, and { text, href } where it names the data or its licence, so each
// links its page as the words say it (a web address written out after the name is left off).
// Only web pages are linked.
export function creditParts(source) {
  const web = (href) => typeof href === "string" && /^https?:\/\//.test(href);
  let parts = [web(source.url) ? source.credit.replace(` (${source.url})`, "") : source.credit];
  for (const [text, href] of [
    [source.name, source.url],
    [source.licence?.name, source.licence?.url],
  ]) {
    if (!text || !web(href)) continue;
    const i = parts.findIndex((p) => typeof p === "string" && p.includes(text));
    if (i < 0) continue;
    const at = parts[i].indexOf(text);
    parts = [...parts.slice(0, i), parts[i].slice(0, at), { text, href }, parts[i].slice(at + text.length), ...parts.slice(i + 1)];
  }
  return parts.filter((p) => p !== "");
}

// The episode with a file just after `past` in `episodes` (`later`), or just before it; from
// the season's start (or end) when `past` is null. Going forward while `skipping`, a filler
// episode is passed over; going back, nothing is. Null when there's none.
export function nearEpisode(episodes, past, later, skipping = false) {
  const found = episodes.filter((e) => {
    if (!e.files.length) return false;
    if (past !== null && (later ? e.episode <= past : e.episode >= past)) return false;
    return !(later && skipping && e.filler === "filler");
  });
  return (later ? found[0] : found.at(-1)) ?? null;
}

// The next episode found by `find(skipping)`, asked afresh each time whether filler is skipped
// (in a watch party that's the party's switch, which can be turned or come to be known while an
// episode plays): each answer is found once and kept; a failed one is asked again next time.
export function nextBySkipping(find) {
  const found = new Map();
  return (skipping) => {
    const key = Boolean(skipping);
    if (!found.has(key)) found.set(key, Promise.resolve(key).then(find).catch((err) => (found.delete(key), Promise.reject(err))));
    return found.get(key);
  };
}
