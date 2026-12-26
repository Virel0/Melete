import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const code = readFileSync(new URL("../../src/web/service-fields.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");

function h(tag, props = {}, ...children) {
  const target = new EventTarget();
  return Object.assign(target, props, {
    tag, children,
    append(...more) { children.push(...more); },
    focus() { target.focused = true; },
  });
}
const field = (_, label, input) => ({
  input, box: h("div", {}, label, input),
  clear() { input.issue = null; },
  fail(reason) { input.issue = reason; },
});
const { input, setupAddress, values } = runInNewContext(
  code + "\n({input, setupAddress, values})", { h, field, URL, Event },
);
const HOST = "MELETE_SEEDBOX_HOST";
const PORT = "MELETE_SEEDBOX_PORT";
const WEB = "MELETE_DELUGE_URL";
function make(name, value, locked = false) {
  return input({}, { name, label: name, value, from: locked ? "environment" : "settings",
    input: name === PORT ? "number" : "text", set: true });
}
function form(locked) {
  const host = make(HOST, "previous.example", locked === HOST);
  const port = make(PORT, "22", locked === PORT);
  const inputs = [[HOST, host], [PORT, port]];
  setupAddress(inputs);
  return { host, port, inputs, button: host.box.children.find((c) => c.tag === "button") };
}

test("a provider address only edits both fields after an explicit split", () => {
  for (const [address, expected, number] of [
    ["download.example:2222", "download.example", "2222"],
    ["[fd7a:115c:a1e0::7]:22", "fd7a:115c:a1e0::7", "22"],
    ["192.0.2.5:65535", "192.0.2.5", "65535"],
  ]) {
    const { host, port, inputs, button } = form();
    assert.equal(button.type, "button");
    const changed = [];
    for (const [name, f] of inputs) f.input.addEventListener("input", (e) => {
      if (e.bubbles) changed.push(name);
    });
    host.input.value = address;
    host.input.dispatchEvent(new Event("input"));
    assert.equal(button.hidden, false);
    assert.equal(port.input.value, "22");
    assert.throws(() => values(inputs), /SFTP host/);
    button.dispatchEvent(new Event("click"));
    assert.equal(button.hidden, true);
    assert.equal(port.input.focused, true);
    assert.deepEqual(changed, [HOST, PORT]);
    assert.deepEqual(structuredClone(values(inputs)), { [HOST]: expected, [PORT]: number });
  }
});

test("locked fields, ambiguous IPv6 and invalid ports are never auto-filled", () => {
  for (const key of [HOST, PORT]) assert.equal(form(key).button, undefined);
  const { host, port, inputs, button } = form();
  for (const value of ["box:0", "box:65536", "box:1:22", "box:abc", "bad.example:22/downloads", "fd7a:115c:a1e0::22"]) {
    host.input.value = value;
    host.input.dispatchEvent(new Event("input"));
    assert.equal(button.hidden, true);
    button.dispatchEvent(new Event("click"));
    assert.equal(host.input.value, value);
    assert.equal(port.input.value, "22");
  }
  assert.equal(values(inputs)[HOST], "fd7a:115c:a1e0::22");
  host.input.value = "box.example:5555";
  port.input.disabled = true;
  button.dispatchEvent(new Event("click"));
  assert.equal(port.input.value, "22");
});

test("reject provider login links on paste and on every settings read without echoing them", () => {
  for (const [name, link] of [
    [HOST, "sftp://login:private@box.example:2222"], [HOST, "private@box.example"],
    [PORT, "https://private@box.example"], [WEB, "https://login:private@box.example/"],
    [WEB, "https://box.example/?session=private"], [WEB, "https://box.example/#private"],
  ]) {
    const f = make(name, "");
    const paste = new Event("paste", { cancelable: true });
    paste.clipboardData = { getData: () => link };
    f.input.dispatchEvent(paste);
    assert.ok(paste.defaultPrevented);
    assert.doesNotMatch(f.input.issue, /private/);
    f.input.value = link;
    assert.throws(() => values([[name, f]]), (err) => !err.message.includes("private"));
  }
  assert.equal(make(WEB, "https://box.example/deluge").read(), "https://box.example/deluge");
  assert.equal(make(WEB, "http://[::1]:8112").read(), "http://[::1]:8112");
});
