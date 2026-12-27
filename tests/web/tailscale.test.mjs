import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../src/web/tailscale.js", import.meta.url), "utf8")
  .replace(/^import .*;$/gm, "").replace(/^export /gm, "");

function setup(api) {
  const fields = {};
  const handlers = {};
  let result;
  function h(tag, properties, ...children) {
    assert.notEqual(tag, "a");
    const node = {
      ...properties, children,
      addEventListener(name, fn) { handlers[name] = fn; },
      replaceChildren(...nodes) { this.children = nodes; },
      reset() { for (const input of Object.values(fields)) input.value = ""; },
    };
    if (properties.role === "status") result = node;
    return node;
  }
  const field = (id, label, input) => ({ box: fields[id] = input });
  const render = runInNewContext(source + "\ntailscale", { api, h, field, group: () => {}, SignedOut: Error });
  render({ current: () => true });
  fields["ts-server"].value = "100.84.7.1";
  fields["ts-device"].value = "100.84.7.2";
  fields["ts-access"].value = "music";
  return {
    fields,
    check: () => handlers.submit({ preventDefault() {} }),
    edit: handlers.input,
    collapse: handlers.toggle,
    displayed: () => JSON.stringify(result.children),
  };
}

test("only explicit checks send addresses and edits clear the private preview", async () => {
  const calls = [];
  const page = setup(async (...args) => {
    calls.push(args);
    return { current_parts: ["music", "video"], max_bitrate: 8000000, matched: true, rule: "tailscale-1 100.84.7.2 video max=4M" };
  });
  page.fields["ts-access"].value = "video";
  page.edit();
  page.fields["ts-limit"].value = 4;
  assert.equal(calls.length, 0);
  await page.check();
  assert.deepEqual(structuredClone(calls), [["/tunnel/tailscale", { method: "POST", body: {
    server: "100.84.7.1", device: "100.84.7.2", port: 8100, access: "video", video_mbps: 4,
  } }]]);
  assert.match(page.displayed(), /first match wins/);
  assert.match(page.displayed(), /8 Mbps/);
  assert.match(page.displayed(), /max=4M/);
  page.edit();
  assert.equal(page.displayed(), "[]");
});

test("no suggestions for proxies or stale device checks", async () => {
  const page = setup(async () => ({ trusted_proxy: true, rule: null }));
  const pending = page.check();
  page.fields["ts-device"].value = "100.84.7.3";
  page.edit();
  await pending;
  assert.equal(page.displayed(), "[]");
  await page.check();
  assert.match(page.displayed(), /trusted proxy/);
  assert.doesNotMatch(page.displayed(), /MELETE_WAYS_IN/);
});


test("collapsing the setup panel forgets the addresses and result", async () => {
  const page = setup(async () => ({ current_parts: ["music"], unrestricted: true, rule: "tailscale-1 100.84.7.2 music" }));
  await page.check();
  assert.match(page.displayed(), /lock yourself out/);
  page.collapse();
  assert.equal(page.fields["ts-server"].value, "");
  assert.equal(page.fields["ts-device"].value, "");
  assert.equal(page.displayed(), "[]");
});

test("local diagnosis requires a separate checkbox, uses fixed messages and forgets opt-in on collapse", async () => {
  const calls = [];
  const page = setup(async (url, request) => {
    calls.push({url, request});
    return {
      local_status: "running_match", current_parts: ["music"],
      rule: "tailscale-1 100.84.7.2 music", hostname: "private-name",
    };
  });
  page.fields["ts-local"].checked = true;
  page.edit();
  assert.equal(calls.length, 0);
  await page.check();
  assert.equal(calls[0].url, "/tunnel/tailscale");
  assert.equal(calls[0].request.body.local_status, true);
  assert.match(page.displayed(), /reports the entered server IP/);
  assert.match(page.displayed(), /MELETE_WAYS_IN/);
  assert.doesNotMatch(page.displayed(), /private-name/);
  page.collapse();
  assert.equal(page.fields["ts-local"].checked, false);
  assert.equal(page.displayed(), "[]");
});

test("a requested check with no local match withholds the suggestion even on an old server", async () => {
  for (const local_status of [undefined, "running_mismatch", "unavailable", "sign_in", "busy", "private daemon output"]) {
    const page = setup(async () => ({ local_status, current_parts: [], rule: "stale rule" }));
    page.fields["ts-local"].checked = true;
    await page.check();
    assert.match(page.displayed(), /No rule suggested/);
    assert.doesNotMatch(page.displayed(), /stale rule|private daemon output|MELETE_WAYS_IN/);
  }
});

test("finding one server address requires the local check and clears on close", async () => {
  const calls = [];
  const page = setup(async (_, request) => {
    calls.push(request.body);
    return { current_parts: [], local_status: "running_match", server: "100.84.7.1:8100" };
  });
  const server = page.fields["ts-server"];
  server.value = "";
  assert.equal(server.required, true);
  page.fields["ts-local"].checked = true;
  page.edit();
  assert.equal(server.required, false);
  assert.equal(calls.length, 0);
  await page.check();
  assert.equal(calls[0].server, "auto");
  assert.equal(calls[0].local_status, true);
  assert.match(page.displayed(), /100\.84\.7\.1:8100/);
  assert.equal(server.value, "");
  page.collapse();
  assert.equal(server.required, true);
  assert.equal(page.displayed(), "[]");
  assert.equal(page.fields["ts-local"].checked, false);
});

test("using this device never sends the inactive IP and resets on close", async () => {
  const calls = [];
  const page = setup(async (_, request) => {
    calls.push(request.body);
    return { connection: "tailnet_range", same_peer: true, current_parts: [],
      server: "100.84.7.1:8100", rule: "tailscale-1 100.84.7.5 music", local_status: "running_match" };
  });
  const device = page.fields["ts-device"];
  const current = page.fields["ts-current"];
  current.checked = true;
  page.fields["ts-local"].checked = true;
  page.fields["ts-server"].value = "";
  page.edit();
  assert.equal(device.disabled, true);
  assert.equal(device.required, false);
  assert.equal(calls.length, 0);
  await page.check();
  assert.deepEqual(structuredClone(calls), [{ server: "auto", this_device: true,
    port: 8100, access: "music", video_mbps: 0, local_status: true }]);
  assert.match(page.displayed(), /100\.84\.7\.5 music/);
  assert.doesNotMatch(page.displayed(), /100\.84\.7\.2/);
  current.checked = false;
  page.edit();
  assert.equal(page.displayed(), "[]");
  assert.equal(device.disabled, false);
  current.checked = true;
  page.edit();
  page.collapse();
  assert.equal(current.checked, false);
  assert.equal(device.required, true);
  assert.equal(device.disabled, false);
});

test("a current-device request requires a confirmed match and never trusts a proxy response", async () => {
  for (const connection of [undefined, "proxy", "loopback", "forwarded", "other", "tailnet_range"]) {
    const page = setup(async () => ({ connection, current_parts: [],
      same_peer: connection !== "tailnet_range", rule: "unsafe entry" }));
    page.fields["ts-current"].checked = true;
    await page.check();
    assert.match(page.displayed(), /No rule suggested/);
    assert.doesNotMatch(page.displayed(), /unsafe entry/);
  }
});

test("manual previews distinguish shared paths from the requested device", async () => {
  for (const [connection, warning] of [["loopback", /local path/], ["proxy", /apply to the proxy/], ["forwarded", /signs of forwarding/]]) {
    const page = setup(async () => ({ connection, current_parts: ["music"], same_peer: false,
      rule: "direct only" }));
    await page.check();
    assert.match(page.displayed(), warning);
    assert.match(page.displayed(), /direct only/);
    assert.doesNotMatch(page.displayed(), /connection address matches/);
  }
});

test("a forwarded address matching the entered device cannot suggest a shared rule", async () => {
  const page = setup(async () => ({ connection: "forwarded", same_peer: true,
    current_parts: ["video"], rule: "shared rule" }));
  await page.check();
  assert.match(page.displayed(), /No rule suggested/);
  assert.doesNotMatch(page.displayed(), /shared rule|turn off the local check/);
});
