// Your reading preferences, which every app asks for books by: the colour manga is asked for in
// when a request doesn't say. A part of Your account.

import { field, form, group } from "/web/forms.js";
import { api, h } from "/web/lib.js";
import { COLOURS } from "/web/book-asking.js";

export async function readingGroup() {
  const saved = await api("/me/reading");
  const colour = field(
    "manga-colour",
    "Manga colour",
    h(
      "select",
      {},
      h("option", { value: "", selected: saved.manga_colour === null }, "As the admins set it"),
      COLOURS.map(([value, words]) => h("option", { value, selected: value === saved.manga_colour }, words)),
    ),
    "Some manga have a coloured edition. This is what your manga requests ask for unless you choose when asking.",
  );
  const saving = form([colour], "Save reading", async () => {
    await api("/me/reading", { method: "PUT", body: { manga_colour: colour.input.value || null } });
    return "Saved.";
  });
  return group("Reading", saving);
}
