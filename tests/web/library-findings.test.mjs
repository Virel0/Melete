// Picking files that don't look right and moving them to the trash (src/web/library-findings.js).
// Run by tests/web_logic.rs: `node --test tests/web/library-findings.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../src/web/library-findings.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");
class SignedOut extends Error {}

// A page part with only what moving needs: what it's told is drawn and said.
function report(found, answer) {
  const sent = [];
  const element = () => ({ hidden: false, childNodes: [], replaceChildren(...nodes) { this.childNodes = nodes; }, append() {}, addEventListener() {}, focus() {}, querySelector: () => null, querySelectorAll: () => [] });
  const { moveAll, canMove } = runInNewContext(source + "\n({ moveAll, canMove })", {
    SignedOut, announce() {}, confirmInline() {}, group() {}, failed() {}, size: String, number: { format: String },
    plural: (n, one, many) => `${n} ${n === 1 ? one : many}`,
    h: (tag, props, ...words) => Object.assign(element(), { text: tag === "a" ? words.join("") : "" }),
    api: async (path, { body }) => { sent.push([path, body.ids.length]); return answer(body.ids, sent.length); },
  });
  const page = { ctx: { signedOut() { page.out = true; } }, box: element(), bar: element(), said: element(), found, dismissed: false, open: new Set(), picked: new Set(found.map((f) => f.id)) };
  const said = () => page.said.childNodes.map((n) => n.text ?? n).join("");
  return { page, sent, said, canMove, move: () => moveAll(page, found) };
}
const files = (n) => Array.from({ length: n }, (_, i) => ({ id: i + 1, library: "films", path: `f${i + 1}`, kind: "leftover", why: "half a file", size: 1 }));
const all = (ids) => ({ moved: ids.length, size: ids.length, left: [] });

test("files go a hundred at a time, and leave the list", async () => {
  const r = report(files(250), all);
  await r.move();
  assert.deepEqual(r.sent.map(([, n]) => n), [100, 100, 50]);
  assert.equal(r.sent[0][0], "/admin/library-findings/trash");
  assert.equal(r.page.found.length, 0);
  assert.equal(r.page.picked.size, 0);
  assert.equal(r.said(), "Moved 250 files to the trash. Open the trash");
});

test("one that stays is still listed and picked, with the reason", async () => {
  const r = report(files(2), () => ({ moved: 1, size: 1, left: [{ id: 2, path: "f2", why: "it changed" }] }));
  await r.move();
  assert.deepEqual(r.page.found.map((f) => f.id), [2]);
  assert.deepEqual([...r.page.picked], [2]);
  assert.equal(r.said(), "Moved 1 file to the trash. Open the trash. Left where it is: f2 (it changed).");
});

test("a request that fails half way says what went, and one that fails at once is only an error", async () => {
  const fails = () => { throw new Error("no answer"); };
  const half = report(files(150), (ids, nth) => (nth === 1 ? all(ids) : fails()));
  await half.move();
  assert.equal(half.page.found.length, 50);
  assert.match(half.said(), /^Moved 100 files .* The rest \(no answer\)\.$/);
  const none = report(files(3), fails);
  await assert.rejects(none.move(), /no answer/);
  assert.equal(none.page.found.length, 3);
  const out = report(files(3), () => { throw new SignedOut(); });
  await out.move();
  assert.equal(out.page.out, true);
});

test("a folder and what was dismissed can't be picked", () => {
  const { page, canMove } = report(files(1), all);
  assert.equal(canMove(page, page.found[0]), true);
  assert.equal(canMove(page, { kind: "empty_folder" }), false);
  assert.equal(canMove({ ...page, dismissed: true }, page.found[0]), false);
});

test("every kind the server lists has its own heading", () => {
  const kinds = runInNewContext(`${source}\nKINDS.map((k) => k.key)`, {});
  const api = JSON.parse(readFileSync(new URL("../../src/api/openapi.json", import.meta.url), "utf8"));
  assert.deepEqual([...kinds], api.components.schemas.LibraryFinding.properties.kind.enum);
});
