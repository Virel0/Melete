// Every script the page is made of can be read, and imports only names the script it imports
// from has: one that can't be, or doesn't, stops the whole page from loading, and the other tests
// read each script on its own. Run by tests/web_logic.rs: `node --test tests/web/modules.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";

const folder = new URL("../../src/web/", import.meta.url);
const scripts = new Map(
  readdirSync(folder)
    .filter((name) => name.endsWith(".js"))
    .map((name) => [name, readFileSync(new URL(name, folder), "utf8")]),
);

// Reads it as a module without running it: its first import, of a page address, can't be
// followed here, and one with no imports is given such an import.
async function unreadable(source) {
  const only = `import "/web/nothing.js";\n${source}`;
  try {
    await import(`data:text/javascript,${encodeURIComponent(only)}`);
  } catch (err) {
    return err instanceof SyntaxError ? err.message : null;
  }
  return "it ran";
}

function exported(source) {
  const names = new Set([...source.matchAll(/^export\s+(?:async\s+)?(?:function\*?|const|let|class)\s+([\w$]+)/gm)].map((m) => m[1]));
  for (const [, list] of source.matchAll(/^export\s*\{([^}]*)\}/gm)) {
    for (const part of list.split(",")) if (part.trim()) names.add(part.trim().split(/\s+as\s+/).at(-1));
  }
  return names;
}

test("a script that names something twice can't be read", async () => {
  assert.match(await unreadable('import { a } from "/web/a.js";\nfunction a() {}'), /already been declared/);
  assert.equal(await unreadable("export const a = 1;"), null);
});

test("every script can be read", async () => {
  const wrong = await Promise.all([...scripts].map(async ([name, source]) => [name, await unreadable(source)]));
  assert.deepEqual(wrong.filter(([, why]) => why), []);
});

test("every name imported is one the other script has", () => {
  const missing = [];
  for (const [name, source] of scripts) {
    for (const [, list, from] of source.matchAll(/^(?:import|export)\s*\{([^}]*)\}\s*from\s*"\/web\/([\w-]+\.js)"/gm)) {
      const has = exported(scripts.get(from) ?? "");
      for (const part of list.split(",")) {
        const wanted = part.trim().split(/\s+as\s+/)[0];
        if (wanted && !has.has(wanted)) missing.push(`${name}: ${wanted} from ${from}`);
      }
    }
  }
  assert.deepEqual(missing, []);
});
