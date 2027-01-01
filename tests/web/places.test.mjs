import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const stubs = "const serviceHref = (s) => `#/admin/system/services/${s.key}`; const api = async () => globalThis.services;";
const source = readFileSync(new URL("../../src/web/places.js", import.meta.url), "utf8").replace(/^import .*$/gm, "");
const { closeness, findPlaces, folded, placesFor, settingPlaces } = await import(`data:text/javascript,${encodeURIComponent(stubs + source)}`);

test("the closer a name fits, the higher it comes", () => {
  const order = ["Dune", "Dune: Part Two", "Children of Dune", "Sanddunes", "Part Two: Dune World"].map((n) => closeness(n, "dune"));
  assert.deepEqual(order, [6, 5, 4, 3, 4]);
  assert.equal(closeness("Arrival", "dune"), 0);
  assert.equal(closeness("Arrival", "  "), 0);
});

test("accents, case, punctuation and a leading article don't count", () => {
  assert.equal(folded("Amélie’s Spider-Man!"), "amelies spider man");
  assert.equal(closeness("The Matrix", "matrix"), 6);
  assert.equal(closeness("Spider-Man", "spiderman"), 3);
  assert.equal(closeness("葬送のフリーレン", "フリーレン"), 3);
});

test("words typed in any order are found, and the words a place is also known by", () => {
  assert.equal(closeness("Movies: quality profiles", "profiles movies"), 2);
  assert.equal(closeness("Indexers", "prowlarr trackers", "prowlarr trackers torznab"), 1);
  assert.equal(closeness("Find", "ind"), 3);
  assert.equal(closeness("Trash", "ind", "find it"), 0);
});

test("an admin finds what others aren't offered", () => {
  const names = (admin, q) => findPlaces(placesFor(admin), q).map((p) => p.name);
  assert.equal(names(true, "backups")[0], "Backups");
  assert.deepEqual(names(false, "backups"), []);
  assert.equal(names(false, "change password")[0], "Change your password");
});

test("each setting is found by its own name and by whose it is", async () => {
  globalThis.services = [{ key: "scans", name: "Library scans", group: "Library", purpose: "Find new files", fields: [{ label: "How often" }, { label: "Library scans" }] }];
  const places = await settingPlaces();
  assert.deepEqual(places.map((p) => p.name), ["Library scans", "How often"]);
  assert.equal(findPlaces(places, "how often")[0].of, "Library scans");
  assert.equal(findPlaces(places, "scans often")[0].name, "How often");
});

test("a place listed twice under one name is shown once", () => {
  const twice = [{ name: "Trash", href: "#/t" }, { name: "Trash", href: "#/t" }, { name: "Trash", href: "#/u" }];
  assert.equal(findPlaces(twice, "trash").length, 2);
});
