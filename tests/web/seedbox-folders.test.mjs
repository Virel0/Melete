import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = ["service-fields", "services"].map((name) =>
  readFileSync(new URL("../../src/web/" + name + ".js", import.meta.url), "utf8")
    .replace(/^import .*;$/gm, "").replace(/^export /gm, ""),
).join("\n");

function setup(response, disabled = false) {
  const calls = [];
  const h = (tag, props, ...children) => ({
    tag, ...props, children,
    addEventListener(name, fn) { this["on" + name] = fn; },
    append(...extra) { this.children.push(...extra); },
    replaceChildren(...next) { this.children = next; },
    dispatchEvent(event) { this["on" + event.type](); },
    focus() {},
  });
  const api = async (...args) => {
    calls.push(structuredClone(args));
    return response;
  };
  const fields = { HOST: "sftp.example", PASSWORD: undefined, PATHS: "old", STATELESS: "off" };
  const inputs = Object.entries(fields).map(([name, value]) => {
    const box = h("div", { value, disabled: name === "PATHS" && disabled });
    return ["MELETE_SEEDBOX_" + name, { box, input: box, read: () => box.value }];
  });
  const render = runInNewContext(source + "\nfolderDiscovery", { h, api, Event });
  const [, option, button, result] = render({ current: () => true }, inputs).children;
  const field = (name) => inputs.find(([key]) => key === "MELETE_SEEDBOX_" + name)[1].input;
  return {
    calls, field, check: option.children[0],
    find: button.onclick,
    offered: () => result.children.filter((n) => n.tag === "button"),
    displayed: () => JSON.stringify(result.children),
  };
}

const completed = "/data/Downloads/Completed=/Downloads/Completed";

test("only explicit discovery sends SFTP fields and applying a suggestion only edits the form", async () => {
  const page = setup({ completed, active: null, separate: true });
  assert.equal(page.calls.length, 0);
  await page.find();
  assert.deepEqual(page.calls, [["/settings/seedbox-folders", { method: "POST", body: {
    values: { MELETE_SEEDBOX_HOST: "sftp.example" },
  } }]]);
  assert.match(page.displayed(), /does not cover active downloads/);
  assert.equal(page.field("PATHS").value, "old");
  assert.equal(page.offered().length, 1);
  page.offered()[0].onclick();
  assert.equal(page.field("PATHS").value, completed);
  assert.equal(page.calls.length, 1);
  assert.doesNotMatch(page.displayed(), /\/Downloads/);
});

test("discard results if the administrator edits a field and never override a locked mapping", async () => {
  const page = setup({ completed }, true);
  const pending = page.find();
  page.field("HOST").oninput();
  await pending;
  assert.equal(page.displayed(), "[]");
  await page.find();
  assert.match(page.displayed(), /\/Downloads/);
  assert.equal(page.offered().length, 0);
  page.field("HOST").onchange();
  assert.equal(page.displayed(), "[]");
});

test("only offer an outer active folder if both sides have the same relative paths", async () => {
  for (const [active, count] of [
    ["/data/Downloads=/Downloads", 2],
    ["/data/Downloads=/Other", 1],
    ["/data/Downloads/Incomplete=/Downloads/Incomplete", 1],
  ]) {
    const page = setup({ active, completed, separate: true });
    await page.find();
    assert.equal(page.offered().length, count);
  }
  const ambiguous = setup({ completed, ambiguous: true });
  await ambiguous.find();
  assert.doesNotMatch(ambiguous.displayed(), /\/Downloads/);
  assert.equal(ambiguous.offered().length, 0);
});

test("cleanup is opt-in and the selected folder keeps its own warning after applying", async () => {
  const page = setup({ completed, active: "/data/Downloads=/Downloads", separate: true,
    cleanup: { completed: "no_overlap", active: "shared" } });
  await page.find();
  assert.doesNotMatch(page.displayed(), /shared destination|Another torrent/);
  page.check.checked = true;
  page.check.onchange();
  assert.equal(page.displayed(), "[]");
  await page.find();
  assert.equal(page.calls[1][1].body.check_cleanup, true);
  assert.match(page.displayed(), /No shared destination.*requires permission.*Another torrent/);
  page.offered()[1].onclick();
  assert.match(page.displayed(), /Another torrent/);
  assert.doesNotMatch(page.displayed(), /No shared destination/);
  assert.equal(page.calls.length, 2);
});

test("missing and unrecognized checks stay inconclusive and stale responses are discarded", async () => {
  for (const cleanup of [undefined, { completed: "unknown" }, { completed: "/private" }]) {
    const page = setup({ completed, cleanup });
    page.check.checked = true;
    await page.find();
    assert.match(page.displayed(), /Could not verify cleanup/);
    assert.doesNotMatch(page.displayed(), /\/private/);
    const pending = page.find();
    page.check.checked = false;
    page.check.onchange();
    await pending;
    assert.equal(page.displayed(), "[]");
  }
});
