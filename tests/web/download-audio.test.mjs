import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../src/web/wanted-downloads.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");
const render = runInNewContext(source + "\ndownloadRow", {
  when: String,
  checking: () => false,
  h: (tag, props, ...children) => ({ tag, props, children }),
});
function row(state, audio_cue) {
  return render({ state, season: null, added_at: 0, title: "film", audio_cue }, null, null).children[0].children;
}

test("only an imported row with a recent listening cue invites review", () => {
  const cue = "00:00:41.002 (sudden change)";
  const notes = row("imported", cue).filter(node => node?.children?.includes(cue));
  assert.equal(notes.length, 1);
  assert.equal(notes[0].tag, "p");
  assert.equal(notes[0].children[0].tag, "strong");
  assert.match(notes[0].children.at(-1), /short samples of the first audio track/);
  for (const state of ["downloading", "completed", "failed", "transferring"]) {
    assert.doesNotMatch(JSON.stringify(row(state, cue)), /Listen to check|sudden change/);
  }
  assert.doesNotMatch(JSON.stringify(row("imported")), /Listen to check/);
});

test("a listening cue is plain text", () => {
  const cue = "<tag>";
  const note = row("imported", cue).find(node => node?.children?.includes(cue));
  assert.equal(note.children[1], cue);
  assert.equal(note.props.innerHTML, undefined);
});
