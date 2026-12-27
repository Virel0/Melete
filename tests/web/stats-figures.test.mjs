import assert from "node:assert/strict";
import { test } from "node:test";

import { clockQuery, columns, compared, favouriteHour, longTime, longestDay, replayInSeason, replayOpens, replayYear, share, shortTime, span } from "../../src/web/stats-figures.js";

const at = (...parts) => Math.floor(new Date(...parts).getTime() / 1000);

test("a period is held against as much of the one before", () => {
  const now = new Date(2028, 2, 31, 15, 0, 0);
  const year = span("year", now);
  assert.deepEqual([year.from, year.to], [at(2028, 0, 1), null]);
  assert.deepEqual([year.before.from, year.before.to], [at(2027, 0, 1), at(2027, 2, 31, 15)]);
  // February has no 31st: all of it, and none of March.
  const month = span("month", now);
  assert.deepEqual([month.from, month.before.from, month.before.to], [at(2028, 2, 1), at(2028, 1, 1), at(2028, 2, 1)]);
  const last = span("last", now);
  assert.deepEqual([last.from, last.to], [at(2027, 0, 1), at(2028, 0, 1)]);
  assert.deepEqual([last.before.from, last.before.to], [at(2026, 0, 1), at(2027, 0, 1)]);
  assert.deepEqual(span("all", now), { from: null, to: null, before: null });
  // In January the month before is in the year before.
  assert.equal(span("month", new Date(2028, 0, 10)).before.from, at(2027, 11, 1));
});

test("clock changes are found to the second", () => {
  const [spring, autumn] = [1_800_000_123, 1_815_000_456];
  const offsetAt = (t) => (t >= spring && t < autumn ? 120 : 60);
  assert.deepEqual(clockQuery(1_790_000_000, 1_820_000_000, offsetAt), {
    offset_minutes: "60",
    offset_changes: `${spring}:120,${autumn}:60`,
  });
  assert.deepEqual(clockQuery(1_790_000_000, 1_791_000_000, offsetAt), { offset_minutes: "60" });
});

test("time is said in its two largest parts", () => {
  assert.equal(longTime(9 * 1440 + 3 * 60 + 5), "9 days, 3 hours");
  assert.equal(longTime(1440 + 5), "1 day");
  assert.equal(longTime(61), "1 hour, 1 minute");
  assert.equal(longTime(0), "0 minutes");
  assert.deepEqual([45, 190, 180, 599, 600, 3540].map(shortTime), ["45 min", "3 h 10 min", "3 h", "9 h 59 min", "10 h", "59 h"]);
});

test("a comparison says which way, and nothing with nothing before", () => {
  assert.equal(compared(6000, 4680, "in 2027"), "That's 22 hours more than in 2027.");
  assert.equal(compared(60, 150, "in 2027"), "That's 1 hour, 30 minutes less than in 2027.");
  assert.equal(compared(600, 610, "in 2027"), "That's about as much as in 2027.");
  assert.equal(compared(600, 0, "in 2027"), null);
  assert.deepEqual([share(17, 20), share(3, 2), share(0, 0)], [85, 100, null]);
});

test("every day or month of a period has its column, empty ones too", () => {
  const now = new Date(2028, 1, 10);
  const days = [{ date: "2027-12-31", minutes: 5 }, { date: "2028-02-03", minutes: 40 }, { date: "2028-02-09", minutes: 40 }];
  const months = [{ month: "2027-12", minutes: 5 }, { month: "2028-02", minutes: 80 }];
  const month = columns("month", { days, months }, now);
  assert.deepEqual([month.length, month[2].minutes, month[3].minutes], [29, 40, 0]);
  const year = columns("year", { days, months }, now);
  assert.deepEqual([year.length, year[1].key, year[1].minutes, year[1].days.length], [12, "2028-02", 80, 2]);
  assert.equal(columns("last", { days, months }, now)[11].minutes, 5);
  assert.deepEqual(columns("all", { days, months }, now).map((c) => c.key), ["2027-12", "2028-01", "2028-02"]);
  // Over a year is drawn by the year.
  const older = [{ month: "2026-05", minutes: 7 }, ...months];
  assert.deepEqual(columns("all", { days, months: older }, now).map((c) => [c.key, c.minutes]), [["2026", 7], ["2027", 5], ["2028", 80]]);
  assert.deepEqual(columns("all", { days: [], months: [] }, now), []);
  assert.equal(longestDay(days).date, "2028-02-09");
});

test("the favourite hour is the one with the most time", () => {
  const week = Array.from({ length: 7 }, () => Array(24).fill(0));
  assert.equal(favouriteHour(week), null);
  week[6][21] = 90;
  week[2][8] = 30;
  assert.deepEqual(favouriteHour(week), { day: 6, hour: 21, minutes: 90 });
});

test("a year's Replay opens on 1 December and is news until the end of January", () => {
  const [november, december, january, february] = [new Date(2028, 10, 30, 23, 59), new Date(2028, 11, 1), new Date(2029, 0, 31, 23), new Date(2029, 1, 1)];
  assert.deepEqual([november, december, january].map((now) => replayOpens(2028, now)), [false, true, true]);
  assert.deepEqual([replayOpens(2027, november), replayOpens(2029, december)], [true, false]);
  assert.deepEqual([november, december, january].map(replayYear), [2027, 2028, 2028]);
  assert.deepEqual([november, december, january, february].map(replayInSeason), [null, 2028, 2028, null]);
});
