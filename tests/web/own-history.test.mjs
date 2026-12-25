import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../src/web/own-history.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");

// The section with `kept` as the server's answer: what it called, its fields and its question.
async function section(kept) {
  const calls = [];
  const fields = {};
  let submit, asked;
  const h = (tag, props, ...nodes) => ({
    tag, ...props, nodes: nodes.flat(), focus() {}, replaceChildren() {},
    addEventListener(name, fn) { this["on" + name] = fn; },
  });
  const { ownHistoryGroup } = runInNewContext(source + "\n({ ownHistoryGroup })", {
    h, Date: class extends Date { static now() { return 10_000_000_000; } }, announce() {},
    api: async (path, options) => {
      calls.push([options?.method ?? "GET", path, options?.body]);
      return options?.method === "DELETE" ? { deleted: 2 } : kept;
    },
    field: (id, label, input) => (fields[id] = { input, box: input }),
    checkField: (id, label, checked) => (fields[id] = { input: { checked } }),
    form: (_, __, run) => (submit = run),
    group: (title, ...parts) => parts,
    confirmInline: (_, question) => (asked = question),
  });
  const [, summary, , , , actions] = await ownHistoryGroup();
  return { calls, fields, summary, submit: () => submit(), ask: () => (actions.nodes[0].onclick(), asked) };
}

test("a kind with nothing kept isn't counted", async () => {
  assert.match((await section({ ...some, sittings: 0 })).summary.textContent, /^1 viewing, since /);
  assert.match((await section({ ...some, viewings: 0 })).summary.textContent, /^2 sittings with a book, since /);
  assert.equal((await section({ ...some, viewings: 0, sittings: 0 })).summary.textContent, "Nothing kept yet.");
});

const some = { keeping: true, viewings: 1, sittings: 2, since: 1_000_000 };

test("it says what's kept, and saves the choice", async () => {
  const s = await section(some);
  assert.match(s.summary.textContent, /^1 viewing and 2 sittings with a book, since /);
  assert.equal(s.fields["keep-history"].input.checked, true);
  s.fields["keep-history"].input.checked = false;
  assert.equal(await s.submit(), "Saved.");
  assert.equal(JSON.stringify(s.calls.at(-1)), JSON.stringify(["PUT", "/me/history", { keeping: false }]));
});

test("deleting asks first, and asks for exactly the period chosen", async () => {
  for (const [value, query] of [["hour", "from=9996400"], ["day", "from=9913600"], ["month", "from=7408000"], ["all", "all=true"]]) {
    const s = await section(some);
    s.fields["forget-history"].input.value = value;
    const asked = s.ask();
    assert.equal(s.calls.length, 1, "nothing is deleted before the answer");
    assert.match(asked.question, value === "all" ? /since the beginning/ : /from the last/);
    await asked.run();
    assert.equal(s.calls[1].slice(0, 2).join(" "), `DELETE /me/history?${query}`);
  }
});
