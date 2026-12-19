// Playing a chosen file when a movie or an episode has several, and saying to the server what a
// file is played as. No imports, so tests/web runs it as it is.
//
// - playHref(fileId, context, fromStart): the player's address for a file, with what it belongs
//   to (`{ movie }`, or `{ series, season, episode }`).
// - fileChoice(file, context, count): one file-list row's Play link (its address and label),
//   when its title or episode has more than one file; null otherwise.
// - playedAs(params): the play request's query from the player's address, saying what the file
//   is played as, so the server refuses one that isn't that title's or episode's any more.

const ASKED = ["movie", "series", "season", "episode"];

export function playHref(fileId, context, fromStart = false) {
  const params = new URLSearchParams(context);
  if (fromStart) params.set("start", "0");
  return `#/play/${fileId}?${params}`;
}

export function fileChoice(file, context, count) {
  if (!context || count < 2) return null;
  const name = file.path.split("/").pop();
  return { href: playHref(file.id, context), label: `Play ${name}` };
}

export function playedAs(params) {
  const asked = new URLSearchParams();
  for (const key of ASKED) {
    const value = params.get(key);
    // Only ids and numbers: an address made from a missing one ("episode=null") asks nothing.
    if (value !== null && /^\d+$/.test(value)) asked.set(key, value);
  }
  const query = asked.toString();
  return query ? `?${query}` : "";
}
