// What a guest's page opens with for an invite link (src/web/guest-invite.js). Run by
// tests/web_logic.rs: `node --test tests/web/guest-invite.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/guest-invite.js", import.meta.url), "utf8");
const { DEAD_LINK, inviteIn, opening, withoutInvite } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

test("a usable invite opens the name form", () => {
  assert.equal(opening(true, false), "join");
  assert.equal(opening(true, true), "join");
});

test("a dead invite shows one line, unless this browser is in a party already", () => {
  assert.equal(opening(false, false), "dead");
  assert.equal(opening(false, true), "party");
  assert.equal(DEAD_LINK, "This link doesn't work. Ask for a new one.");
});

test("the invite in an address is the whole link's code or nothing", () => {
  assert.equal(inviteIn("#/guest/mpi_0a1b"), "mpi_0a1b");
  for (const none of ["#/guest", "#/guest/", "#/guest/x", "#/guestfoo", "#/guest/mpi_0a1b/x", "#/guest/mpi_ZZ", ""]) {
    assert.equal(inviteIn(none), null, none);
  }
});

test("the guests' address without an invite shows a stranger only the dead link", () => {
  // `#/guest` too: it's what the party's page goes by, so anyone can type it.
  for (const hash of ["", "#/", "#/guest", "#/guest/x", "#/movies"]) {
    assert.equal(withoutInvite(hash, false), "dead", hash);
  }
  assert.equal(withoutInvite("#/guest", true), "party");
  assert.equal(withoutInvite("#/movies", true), "move");
  assert.equal(withoutInvite("", true), "move");
});

