// What the Songs page says of the hourly searches: how many songs wait, when the next searches
// are made, and about how long until each has been searched for once.

import { plural } from "/web/lib.js";

// `s` is GET /wanted/songs/searching; `when` puts a time in words.
export function hourly(s, when) {
  if (!s.set_up) return ["Songs are searched for on Soulseek, and slskd isn't set up, so nothing is searched for. It's under Outside services."];
  if (!s.first && !s.again) return ["Every wanted song is here or on its way."];
  const lines = [];
  if (s.first) {
    const hours = Math.ceil(s.first / s.first_per_run);
    lines.push(
      `${plural(s.first, "song hasn't", "songs haven't")} been searched for yet. Melete searches for up to ${s.first_per_run} of them an hour, so ${hours > 1 ? `each has been searched for once in about ${hours} hours` : "they're all in the next searches"}.`,
    );
  }
  if (s.again) {
    lines.push(`Soulseek had nothing right for ${plural(s.again, "song", "songs")} so far. Each is searched for again a day apart, three times, then once a month.`);
  }
  lines.push(s.next_at ? `Next searches: ${when(s.next_at)}.` : "It's searching now, or about to.");
  return lines;
}
