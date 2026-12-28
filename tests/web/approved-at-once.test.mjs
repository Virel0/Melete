import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const source = readFileSync(new URL("../../src/web/approved-at-once.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { AT_ONCE, askedSaid, changed } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

test("ticking one kind keeps the others as they were", () => {
  const user = { approved_services: ["movies", "manga"] };
  assert.deepEqual(changed(user, "books", true), { approved_services: ["movies", "books", "manga"] });
  assert.deepEqual(changed(user, "manga", false), { approved_services: ["movies"] });
});

test("taking one kind from everything leaves the rest", () => {
  const user = { requests_approved: true, approved_services: AT_ONCE.map(([key]) => key) };
  assert.equal(changed(user, "anime", false).approved_services.length, AT_ONCE.length - 1);
  assert.deepEqual(changed(user, "all", false), { requests_approved: false });
});

test("asking says why it waits when it should have gone through", () => {
  assert.equal(askedSaid({ state: "approved", title: "One" }, "is on its way."), "Approved: One is on its way.");
  assert.match(askedSaid({ state: "requested", title: "One", waits_because: "there's no comics library" }, ""), /waits for an admin: there's no comics library\.$/);
  assert.equal(askedSaid({ state: "requested", title: "One", waits_because: null }, ""), "Asked for One. An admin will decide.");
});
