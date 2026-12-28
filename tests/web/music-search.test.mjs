import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = readFileSync(new URL("../../src/web/music-search.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const fakes = `
export const asked = [];
const api = async (path) => (asked.push(path), path.includes("/music?") ? { source: "Deezer", results: [1] } : [2]);
const h = (tag, attrs, ...children) => ({
  tag, attrs, children, textContent: children.filter((c) => typeof c === "string").join(""),
  addEventListener(name, run) { this[name] = run; },
});`;
const { asked, askedBy, asking, elsewhere, isMusic, keptLooking, resultId, searchMusic } = await import(`data:text/javascript,${encodeURIComponent(fakes + source)}`);

const deezers = { kind: "album", deezer_id: 7, tmdb_id: null, mb_release_group_id: null, mb_artist_id: null };
const theirs = { kind: "album", deezer_id: null, mb_release_group_id: "group", mb_artist_id: "artist" };

test("music is searched where the server says, and on MusicBrainz when pressed for", async () => {
  const params = new URLSearchParams({ kind: "song", q: "a b" });
  assert.deepEqual(await searchMusic(params), { source: "Deezer", results: [1] });
  assert.deepEqual(await searchMusic(params, { musicbrainz: true }), { source: "MusicBrainz", results: [2] });
  assert.deepEqual(asked, ["/requests/search/music?kind=song&q=a+b", "/requests/search?kind=song&q=a+b"]);
  assert.deepEqual([isMusic("song"), isMusic("movie")], [true, false]);
});

test("a result is asked for by Deezer's id alone, or its kind's own", () => {
  assert.deepEqual(askedBy(deezers), { deezer_id: 7 });
  assert.deepEqual(askedBy(theirs), { mb_release_group_id: "group" });
  assert.deepEqual(askedBy({ kind: "series", tmdb_id: 3 }), { tmdb_id: 3 });
});

test("results are told apart whichever service found them", () => {
  assert.equal(resultId(deezers), "deezer-7");
  assert.equal(resultId(theirs), "group");
  assert.equal(resultId({ kind: "artist", mb_artist_id: "artist" }), "artist");
  assert.equal(resultId({ kind: "song", title: "Heard on Soulseek" }), undefined);
});

test("only what has to be found on MusicBrainz first says it takes a while", () => {
  assert.match(asking(deezers, "Asking…"), /Finding it on MusicBrainz first/);
  assert.equal(asking({ ...deezers, kind: "song" }, "Asking…"), "Asking…");
  assert.equal(asking(theirs, "Asking…"), "Asking…");
});

test("MusicBrainz is offered under Deezer's results only while it's on", () => {
  const button = (found) => elsewhere(found, () => {})?.children?.some((c) => c.tag === "button") ?? false;
  assert.equal(button({ source: "Deezer", musicbrainz: true }), true);
  assert.equal(button({ source: "Deezer", musicbrainz: false }), false);
  assert.equal(elsewhere({ source: "MusicBrainz", musicbrainz: true }, () => {}), "");
});

test("a search of MusicBrainz that fails says why beside its button, to press again", async () => {
  let fail;
  const line = elsewhere({ source: "Deezer", musicbrainz: true }, () => new Promise((_, no) => (fail = no)));
  const [button, said] = ["button", "span"].map((tag) => line.children.find((c) => c.tag === tag));
  const pressed = button.click();
  assert.equal(button.disabled, true);
  assert.match(said.textContent, /Searching MusicBrainz/);
  fail(new Error("MusicBrainz is busy."));
  await pressed;
  assert.equal(button.disabled, false);
  assert.equal(said.textContent, " MusicBrainz is busy.");
});

test("what MusicBrainz didn't answer about is said to be looked up, and a request isn't", () => {
  assert.match(keptLooking({ state: "looking_up", title: "Stick Season" }), /keeps looking Stick Season up there/);
  assert.equal(keptLooking({ state: "approved", title: "Stick Season" }), null);
});
