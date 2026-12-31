// Where a song that was asked for is in the library, in words and a link: the queue, the Songs
// page and an artist's page in Manage say it the same way. The library may have it under other
// names than it was asked for by, so the album it's on is named and linked, not just "here".

import { h } from "/web/lib.js";

// The album a song is on, in Listen, with the song picked out.
export const albumHref = (track) => `#/music/albums/${track.album_id}?track=${track.track_id}`;

// What's said of an arrived song (one of GET /wanted/songs/arrived): the mark and words for its
// state, and what's worth adding.
export function standingOf(song) {
  const { track } = song;
  switch (song.standing) {
    case "here": {
      const renamed = track.title.toLowerCase() === song.title.toLowerCase() ? "" : `, there as “${track.title}”`;
      return { mark: "have", words: "In the library", note: `On “${track.album}” by ${track.album_artist}${renamed}.` };
    }
    case "waiting":
      return { mark: "coming", words: "In place, waiting for the scan", note: "It shows once the music library is scanned." };
    case "unseen":
      return { mark: "missing", words: "Not found by the scan", note: `Its file was put in place${song.file ? ` (${song.file})` : ""}, but the library scan since then didn't find it.` };
    default:
      return { mark: "missing", words: "Its album came without it", note: "The album it's on came in without this song, so it's searched for on its own." };
  }
}

// The same as a paragraph, with a link to where it is.
export function whereNote(song) {
  const { note } = standingOf(song);
  return h("p", { class: "note" }, note, song.track ? [" ", h("a", { href: albumHref(song.track), "aria-label": `Show ${song.title} in Listen` }, "Show it in Listen")] : null);
}

// The arrived songs by the wanted song's id.
export const bySong = (arrived) => new Map(arrived.map((s) => [s.wanted_song_id, s]));
