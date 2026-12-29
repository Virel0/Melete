// Formats, among Books' settings in Manage: which formats a download of a book, an audiobook
// and a comic may be, best first, and whether manga wanted in colour may be black and white
// when no coloured release is found; and whether what was downloaded is upgraded.

import { field, form, group } from "/web/forms.js";
import { api, h } from "/web/lib.js";

// Each kind's formats, as the server takes them. MOBI and AZW3 aren't read, so never listed.
const KINDS = [
  ["books", "Books", ["EPUB", "PDF"]],
  ["audiobooks", "Audiobooks", ["M4B", "MP3", "M4A", "FLAC"]],
  ["comics", "Comics and manga", ["CBZ", "CBR", "CB7", "PDF"]],
];
const PLACES = ["First choice", "Second", "Third", "Fourth"];

// The formats picked, best first, from each place's choice ("" for none): or why they can't be
// saved, and at which place.
export function ranking(picked) {
  const chosen = [];
  for (const [at, format] of picked.entries()) {
    if (!format) continue;
    if (chosen.includes(format)) return { at, error: `${format} is chosen already.` };
    chosen.push(format);
  }
  return chosen.length ? { formats: chosen } : { at: 0, error: "Choose one format at least." };
}

export async function bookFormats(ctx) {
  const [now, upgrades] = await Promise.all([api("/requests/settings/book-releases"), api("/requests/settings/book-upgrades")]);
  if (!ctx.current()) return [];
  const kinds = KINDS.map(([key, name, formats]) => {
    const places = formats.map((_, at) =>
      field(
        `formats-${key}-${at}`,
        PLACES[at],
        h("select", {}, h("option", { value: "" }, "None"), formats.map((f) => h("option", { value: f, selected: now[key][at] === f }, f))),
      ),
    );
    return { key, name, places };
  });
  const box = h("input", { type: "checkbox", id: "formats-colour", checked: now.colour_fallback });
  const colour = { box: h("div", { class: "check" }, box, h("label", { for: box.id }, "Take black and white when no coloured release is found")), input: box, clear() {} };
  const parts = kinds.map(({ key, name, places }) => ({
    box: h(
      "section",
      { class: "subgroup", role: "group", "aria-labelledby": `formats-${key}` },
      h("h3", { id: `formats-${key}` }, name),
      h("div", { class: "format-places" }, places.map((p) => p.box)),
      key === "comics" ? colour.box : null,
    ),
    input: places[0].input,
    clear: () => places.forEach((p) => p.clear()),
  }));
  const save = form(parts, "Save formats", async () => {
    const body = { colour_fallback: box.checked };
    for (const { key, places } of kinds) {
      const picked = ranking(places.map((p) => p.input.value));
      if (picked.error) {
        places[picked.at].fail(picked.error);
        return null;
      }
      body[key] = picked.formats;
    }
    await api("/requests/settings/book-releases", { method: "PUT", body });
    return "Saved.";
  });
  return [
    group(
      "Formats",
      h("p", { class: "note" }, "What a download may be, best first. One in a format that isn't chosen is never taken. MOBI and AZW3 can't be read, so they aren't offered."),
      save,
    ),
    group("Upgrades", ...upgrading(upgrades.on)),
  ];
}

// Whether a better copy of a downloaded book or volume is looked for, and what becomes of the old.
function upgrading(on) {
  const box = h("input", { type: "checkbox", id: "upgrade-books", checked: on, "aria-describedby": "upgrade-books-about" });
  const part = { box: h("div", { class: "check" }, box, h("label", { for: box.id }, "Replace downloads with better copies")), input: box, clear() {} };
  return [
    h("p", { class: "note", id: "upgrade-books-about" }, "Looks for a book in a format ranked above the one it came in, and for coloured copies of manga volumes taken in black and white. Once the better copy can be read, the old one goes to the library's trash for 30 days, where you can put it back. Only files Melete downloaded are replaced, never one somebody is partway through or has highlights or bookmarks in. Audiobooks aren't upgraded."),
    form([part], "Save upgrades", async () => {
      await api("/requests/settings/book-upgrades", { method: "PUT", body: { on: box.checked } });
      return box.checked ? "Saved. Better copies are looked for from now on." : "Saved. Nothing more is replaced.";
    }),
  ];
}
