import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const h = "const h = (tag, attrs, ...inside) => ({ tag, attrs, inside: inside.flat(9).filter((x) => x !== null) });";
const source = readFileSync(new URL("../../src/web/songs-here.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { bySong, standingOf, whereNote } = await import(`data:text/javascript,${encodeURIComponent(h + source)}`);

const track = { track_id: 11, title: "Track 04", artist: "Various", album_id: 7, album: "Now 99", album_artist: "Various Artists" };
const song = (over) => ({ wanted_song_id: 2, title: "Creep", artist: "Radiohead", wanted_album_id: null, standing: "here", track, file: "Radiohead/Singles/Creep.flac", ...over });

test("a song filed under other names says which, and links there", () => {
  const { mark, words, note } = standingOf(song({}));
  assert.deepEqual([mark, words], ["have", "In the library"]);
  assert.equal(note, "On “Now 99” by Various Artists, there as “Track 04”.");
  const link = whereNote(song({})).inside.find((x) => x.tag === "a");
  assert.equal(link.attrs.href, "#/music/albums/7?track=11");
});

test("a song under its own name isn't said to be renamed", () => {
  const own = { ...track, title: "creep", album: "Pablo Honey", album_artist: "Radiohead" };
  assert.equal(standingOf(song({ track: own })).note, "On “Pablo Honey” by Radiohead.");
});

test("a song that isn't in the library yet is never said to be", () => {
  for (const standing of ["waiting", "unseen", "not_on_album"]) {
    const s = song({ standing, track: null });
    assert.notEqual(standingOf(s).words, "In the library");
    assert.ok(!whereNote(s).inside.some((x) => x.tag === "a"), standing);
  }
  assert.match(standingOf(song({ standing: "unseen", track: null })).note, /Radiohead\/Singles\/Creep\.flac/);
});

test("songs are found by the wanted song's id", () => {
  assert.equal(bySong([song({})]).get(2).title, "Creep");
});
