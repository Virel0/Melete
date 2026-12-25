import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../src/web/player-progress.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");

/// What the player reports 30 seconds into a file with these audio tracks and this choice.
function reported(media, choice) {
  const sent = [];
  const { report } = runInNewContext(source + "\n({ startReports })", {
    api: async (path, options) => sent.push({ path, ...options }),
    SignedOut: class extends Error {},
    setInterval: () => 0,
    addEventListener() {},
  }).startReports({
    fileId: 4, keepsProgress: true, mode: {}, info: { media }, choice,
    video: { currentTime: 30, duration: 100, addEventListener() {} },
  }, false);
  report();
  return sent;
}

test("the language heard is the chosen track's, else the file's default", () => {
  const audio = [{ index: 1, language: "jpn" }, { index: 2, language: "eng", default: true }, { index: 3 }];
  const [sent] = reported({ audio }, { audio: 1 });
  assert.equal(sent.path, "/files/4/progress");
  assert.equal(sent.body.position_seconds, 30);
  assert.equal(sent.body.audio_language, "jpn");
  assert.equal(reported({ audio }, { audio: null })[0].body.audio_language, "eng");
  assert.equal(reported({ audio }, { audio: 3 })[0].body.audio_language, null);
  assert.equal(reported({ audio: audio.slice(0, 1) }, {})[0].body.audio_language, "jpn");
});

test("a file without audio or not probed still reports its place", () => {
  for (const media of [null, { audio: [] }]) {
    const [sent] = reported(media, { audio: null });
    assert.equal(sent.body.position_seconds, 30);
    assert.equal(sent.body.audio_language, null);
  }
});
