import assert from "node:assert/strict";
import { test } from "node:test";

import { addresses, byPurpose, changed, columns, parameters, wouldStop } from "../../src/web/firewall-figures.js";

const at = (...parts) => Math.floor(new Date(...parts).getTime() / 1000);
const sent = (purpose, requests, failed = 0, refused = 0) => ({ purpose, requests, failed, refused });

test("a day is its last 24 hours, the one under way last", () => {
  const now = new Date(2028, 2, 15, 9, 40);
  const cols = columns(
    [
      { at: at(2028, 2, 14, 9), purposes: [sent("tmdb", 50)] },
      { at: at(2028, 2, 14, 10), purposes: [sent("tmdb", 2, 1), sent("indexers", 3, 0, 4)] },
      { at: at(2028, 2, 15, 9), purposes: [sent("indexers", 7)] },
    ],
    "day",
    "",
    now,
  );
  assert.equal(cols.length, 24);
  assert.deepEqual(cols[0], { at: at(2028, 2, 14, 10), requests: 5, failed: 1, refused: 4 });
  assert.deepEqual(cols.at(-1), { at: at(2028, 2, 15, 9), requests: 7, failed: 0, refused: 0 });
  assert.equal(cols.reduce((sum, c) => sum + c.requests, 0), 12, "what's older than a day isn't in it");
});

test("a week is the days as they fall here, and can be of one purpose", () => {
  const now = new Date(2028, 2, 15, 9, 40);
  const hours = [
    { at: at(2028, 2, 8, 23), purposes: [sent("tmdb", 50)] },
    { at: at(2028, 2, 9, 0), purposes: [sent("tmdb", 1), sent("indexers", 2)] },
    { at: at(2028, 2, 9, 23), purposes: [sent("tmdb", 4)] },
    { at: at(2028, 2, 15, 0), purposes: [sent("tmdb", 8)] },
  ];
  const cols = columns(hours, "week", "tmdb", now);
  assert.deepEqual(
    cols.map((c) => c.requests),
    [5, 0, 0, 0, 0, 0, 8],
  );
});

test("purposes come with the most first, and only those that sent or were refused", () => {
  const purposes = ["tmdb", "indexers", "webhook", "slskd"].map((key) => ({ key, name: key }));
  const hours = [
    { at: 100, purposes: [sent("slskd", 9)] },
    { at: 200, purposes: [sent("tmdb", 1), sent("webhook", 0, 0, 3)] },
    { at: 300, purposes: [sent("indexers", 5), sent("gone", 5)] },
  ];
  assert.deepEqual(
    byPurpose({ purposes, hours }, 200).map((p) => [p.key, p.requests, p.refused]),
    [
      ["indexers", 5, 0],
      ["tmdb", 1, 0],
      ["webhook", 0, 3],
    ],
  );
});

const host = (name, more = {}) => ({ host: name, allowed: false, in_use: false, refused: 0, refused_at: null, ...more });

test("refused addresses come first, and what nothing uses is set apart", () => {
  const list = addresses([
    { key: "tmdb", name: "TMDB", hosts: [host("idle.example.org"), host("used.example.org", { in_use: true, allowed: true }), host("kept.example.org", { allowed: true })] },
    { key: "indexers", name: "Indexers", hosts: [host("refused.example.org", { refused: 2 }), host("since-allowed.example.org", { refused: 2, allowed: true })] },
  ]);
  assert.deepEqual(
    list.map((a) => [a.host, a.idle]),
    [
      ["refused.example.org", false],
      ["used.example.org", false],
      ["kept.example.org", false],
      ["since-allowed.example.org", false],
      ["idle.example.org", true],
    ],
  );
});

test("what would stop is what's in use and not covered by a tick for the same thing", () => {
  const list = [
    { purpose: "indexers", host: "one.example.org", in_use: true },
    { purpose: "indexers", host: "*.example.org", in_use: false },
    { purpose: "tmdb", host: "two.example.org", in_use: true },
    { purpose: "indexers", host: "example.org", in_use: true },
    { purpose: "tmdb", host: "unused.example.org", in_use: false },
  ];
  const stops = wouldStop(list, (a) => a.host === "*.example.org");
  assert.deepEqual(
    stops.map((a) => a.host),
    ["two.example.org", "example.org"],
    "a wildcard is of its own purpose, and not the bare name",
  );
  assert.deepEqual(wouldStop(list, (a) => a.in_use), []);
});

test("saving sends only what changed", () => {
  const list = [
    { purpose: "tmdb", host: "a.example.org", allowed: true, name: "TMDB" },
    { purpose: "tmdb", host: "b.example.org", allowed: false, name: "TMDB" },
    { purpose: "tmdb", host: "c.example.org", allowed: true, name: "TMDB" },
  ];
  assert.deepEqual(changed(list, (a) => a.host !== "a.example.org"), {
    allow: [{ purpose: "tmdb", host: "b.example.org" }],
    forbid: [{ purpose: "tmdb", host: "a.example.org" }],
  });
});

test("a request's parameters in a line say how many were left out", () => {
  assert.equal(parameters([]), "");
  assert.equal(
    parameters([
      { name: "query", value: "a film" },
      { name: "api_key", value: null },
      { name: "year", value: "" },
    ]),
    "query = a film, year = , 1 left out",
  );
});
