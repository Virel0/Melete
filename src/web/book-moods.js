// The moods of a book's or comic's chapters (#/books/{id}/moods, admins only): one for each
// chapter, and how strong it is, set by hand for the reader apps to set their light and sound by.
// Those from the file beside the book are shown until an admin saves their own. Scenes inside a
// chapter come from that file or the API; they're kept as they are and counted here.

import { SignedOut, api, h, plural, show } from "/web/lib.js";
import { form } from "/web/forms.js";
import { failed, placeholders } from "/web/page-parts.js";
import { moodRows, moodsOf, readerKind } from "/web/book-places.js";

const MOODS = [
  ["", "None"],
  ["calm", "Calm"],
  ["warm", "Warm"],
  ["joyful", "Joyful"],
  ["sad", "Sad"],
  ["tense", "Tense"],
  ["dark", "Dark"],
  ["eerie", "Eerie"],
  ["grand", "Grand"],
];
const STRENGTHS = [
  [1, "Faint"],
  [2, "Clear"],
  [3, "Strong"],
];

const options = (list, chosen) => list.map(([value, name]) => h("option", { value: String(value), selected: value === chosen }, name));

// One chapter's row: what's chosen is written to `row`.
function chapterRow(row, i) {
  const mood = h("select", { id: `mood-${i}` }, options(MOODS, row.mood ?? ""));
  const strength = h("select", { id: `strength-${i}`, "aria-label": `How strong, ${row.title}`, hidden: !row.mood }, options(STRENGTHS, row.intensity));
  mood.addEventListener("change", () => {
    row.mood = mood.value || null;
    strength.hidden = !row.mood;
  });
  strength.addEventListener("change", () => (row.intensity = Number(strength.value)));
  return h(
    "li",
    {},
    h("div", {}, h("label", { for: `mood-${i}` }, row.title), row.scenes ? h("p", { class: "note" }, `Also ${plural(row.scenes, "scene", "scenes")} inside it, kept when you save.`) : null),
    h("div", { class: "mood-choice" }, mood, strength),
  );
}

export async function bookMoods(id, ctx) {
  const heading = h("h1", {}, "Moods");
  if (!ctx.admin) return show("Moods", heading, h("p", { class: "status" }, "Only an admin can set a book's moods."));
  show("Moods", heading, placeholders("the chapters", { kind: "rows" }));
  let manifest, kept;
  try {
    [manifest, kept] = await Promise.all([api(`/books/editions/${id}/manifest.json`), api(`/books/editions/${id}/moods`)]);
  } catch (err) {
    if (!ctx.current()) return;
    if (err.status && err.status !== 404) return show("Moods", heading, failed("the moods", err, () => bookMoods(id, ctx)));
    throw err;
  }
  if (!ctx.current()) return;
  const text = readerKind(manifest) === "text";
  const rows = moodRows(manifest, kept.moods);
  const from = h("p", { class: "note" });
  const say = () => (from.textContent = kept.from === "file" ? "These come from the file beside it. Saving keeps your own instead." : "");
  say();
  const el = form([{ box: h("ul", { class: "rows mood-rows" }, rows.map(chapterRow)), clear() {} }], "Save moods", async () => {
    const mine = moodsOf(rows, kept.moods);
    try {
      kept = await api(`/manage/books/editions/${id}/moods`, { method: "PUT", body: { moods: mine } });
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      throw err;
    }
    // With none of its own left, it's back to its file's.
    if (kept.from === "file") {
      bookMoods(id, ctx);
      return null;
    }
    say();
    return "Saved.";
  });
  const title = manifest.metadata.title;
  show(
    `Moods – ${title}`,
    h("div", { class: "reader-head" }, h("a", { class: "button tertiary", href: `#/books/${id}` }, text ? "Back to the book" : "Back to the comic"), h("h1", { class: "clip" }, `Moods in ${title}`)),
    h("p", {}, "Choose what each chapter feels like. Reader apps can set their light and sound by it; this web reader doesn't."),
    from,
    el,
  );
}
