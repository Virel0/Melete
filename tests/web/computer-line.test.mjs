// What Manage's Status page says of the computer Melete runs on (src/web/system-status.js). Run
// by tests/web_logic.rs: `node --test tests/web/computer-line.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/system-status.js", import.meta.url), "utf8");
// The page's own parts aren't needed for one line of words.
const parts = `const plural = (n, one, many) => \`\${n} \${n === 1 ? one : many}\`;
const size = (bytes) => \`\${(bytes / 2 ** 30).toFixed(1)} GB\`;
const h = (tag, attributes, words) => words;
const AREAS = [], group = null, SignedOut = Error, api = null, currentHealth = null, stateLabel = null, ago = null;
`;
const { computerLine } = await import(`data:text/javascript,${encodeURIComponent(parts + source.replace(/^import .*$/gm, ""))}`);
const about = { cores: 4, memory: 8 * 2 ** 30, conversions: 4, on_processor: 2, graphics_card: false };

test("a small computer's line says how many it converts on its processor", () => {
  assert.equal(computerLine({ value: about }), "4 cores and 8.0 GB of memory. Converts up to 4 videos at once, 2 of them on the processor.");
});

test("a limit that isn't lower goes unsaid, and a graphics card is named", () => {
  assert.equal(computerLine({ value: { ...about, cores: 1, memory: null, conversions: 1, on_processor: 1 } }), "1 core. Converts up to 1 video at once.");
  assert.equal(computerLine({ value: { ...about, graphics_card: true } }), "4 cores and 8.0 GB of memory. Converts up to 4 videos at once, on the graphics card.");
  assert.match(computerLine({ err: new Error("no") }), /Couldn't read the computer/);
});
