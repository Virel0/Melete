// What a guest's page opens with for an invite link (src/web/guest-invite.js). Run by
// tests/web_logic.rs: `node --test tests/web/guest-invite.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/guest-invite.js", import.meta.url), "utf8");
const { DEAD_LINK, opening } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

test("a usable invite opens the name form", () => {
  assert.equal(opening(true, false), "join");
  assert.equal(opening(true, true), "join");
});

test("a dead invite shows one line, unless this browser is in a party already", () => {
  assert.equal(opening(false, false), "dead");
  assert.equal(opening(false, true), "party");
  assert.equal(DEAD_LINK, "This link doesn't work. Ask for a new one.");
});
