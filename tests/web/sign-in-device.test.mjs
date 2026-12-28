import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const web = (name) => readFileSync(new URL(`../../src/web/${name}`, import.meta.url), "utf8");

test("signing out takes the strip away, and signing in starts it", () => {
  const app = web("app.js");
  const signIn = app.slice(app.indexOf("function signIn("), app.indexOf("const OIDC_OUTCOMES"));
  assert.match(signIn, /forgetDevices\(\);/);
  const start = app.slice(app.indexOf("function startSession("), app.indexOf('getElementById("sign-out")'));
  assert.match(start, /watchForDevices\(\);/);
});

test("the sign-in page never says whether the person named was asked", () => {
  const page = web("sign-in-code.js");
  assert.match(page, /If you're at home and \$\{username\} has Melete open somewhere/);
  assert.match(page, /username \? \{ device_name: deviceName, username \} : \{ device_name: deviceName \}/);
});
