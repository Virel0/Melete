// Choosing which file to play from a file list (src/web/file-choice.js). Run by
// tests/web_logic.rs: `node --test tests/web/file-choice.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/file-choice.js", import.meta.url), "utf8");
const { fileChoice, playHref, playedAs } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

const episode = { series: 7, season: 2, episode: 4 };
const files = [
  { id: 31, path: "Show/Show - S02E04 - Title.mkv" },
  { id: 32, path: "Show/[Group] Show - 016 [1080p].mkv" },
];

test("each row of an episode's several files plays that file as the episode", () => {
  assert.deepEqual(
    files.map((f) => fileChoice(f, episode, files.length)),
    [
      { href: "#/play/31?series=7&season=2&episode=4", label: "Play Show - S02E04 - Title.mkv" },
      { href: "#/play/32?series=7&season=2&episode=4", label: "Play [Group] Show - 016 [1080p].mkv" },
    ],
  );
});

test("a movie's rows play their file as the movie", () => {
  assert.deepEqual(fileChoice({ id: 5, path: "Film (2001)/Film.Director's.Cut.mkv" }, { movie: 3 }, 2), {
    href: "#/play/5?movie=3",
    label: "Play Film.Director's.Cut.mkv",
  });
});

test("one file, or nothing to play it as, has no Play of its own", () => {
  assert.equal(fileChoice(files[0], episode, 1), null);
  assert.equal(fileChoice(files[0], null, 2), null);
});

test("the play request says what the file is played as, and nothing else", () => {
  const params = (hash) => new URLSearchParams(hash.split("?")[1]);
  assert.equal(playedAs(params(playHref(31, episode, true))), "?series=7&season=2&episode=4");
  assert.equal(playedAs(params("#/play/5?movie=3")), "?movie=3");
  assert.equal(playedAs(params("#/play/9?series=7")), "?series=7");
  assert.equal(playedAs(new URLSearchParams()), "");
  assert.equal(playedAs(params("#/play/9?series=7&season=null&episode=undefined&start=0")), "?series=7");
});
