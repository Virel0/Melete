// What's said under a book just asked for (src/web/asked-now.js). Run by tests/web_logic.rs:
// `node --test tests/web/asked-now.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/asked-now.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { stillSearching } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

test("a request is followed until its first search is over", () => {
  const asked = (state, step, message) => ({ state, progress: step && { step, message } });
  assert.equal(stillSearching(asked("approved", "searching", "searching for it now")), true);
  assert.equal(stillSearching(asked("approved", "searching", "1 volume is here; searching for it now")), false, "some of it is here: said at once");
  assert.equal(stillSearching(asked("approved", "searching", "searched, and nothing was found; looking out for a release")), false);
  assert.equal(stillSearching(asked("approved", "downloading", null)), false);
  assert.equal(stillSearching(asked("requested", null)), false, "an admin decides first");
});
