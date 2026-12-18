// Where approved book, audiobook, comic and manga requests go, and the colour manga is asked
// for in when the requester has no preference of their own. Part of Requests' Where they go.

import { field, form } from "/web/forms.js";
import { api, h } from "/web/lib.js";
import { COLOURS } from "/web/book-asking.js";

const KINDS = [
  ["books", "Books", "books"],
  ["audiobooks", "Audiobooks", "audiobooks"],
  ["comics", "Comics", "comics"],
  ["manga", "Manga", "comics"],
];

// One section for each kind, from the libraries (`libraries`, with their categories in
// `browsed`).
export async function bookDefaults(libraries, browsed) {
  const { defaults } = await api("/requests/settings/books");
  return KINDS.map(([kind, name, libraryKind]) => {
    const now = defaults.find((d) => d.kind === kind) ?? {};
    const manga = browsed.filter((l) => l.kind === "comics" && l.category === "manga");
    const fallback =
      kind !== "manga"
        ? `The only ${libraryKind} library`
        : manga.length === 1
          ? `${manga[0].name}, the manga library`
          : "Where comics go";
    const library = field(
      `defaults-${kind}-library`,
      "Library",
      h(
        "select",
        {},
        h("option", { value: "" }, fallback),
        libraries.filter((l) => l.kind === libraryKind).map((l) => h("option", { value: l.id, selected: l.id === now.library_id }, l.name)),
      ),
    );
    const colour =
      kind === "manga"
        ? field(
            "defaults-manga-colour",
            "Colour",
            h("select", {}, COLOURS.map(([value, words]) => h("option", { value, selected: value === (now.colour ?? "either") }, words))),
            "What manga is asked for in when the requester hasn't chosen in their account.",
          )
        : null;
    const save = form([library, colour].filter(Boolean), `Save ${name.toLowerCase()}`, async () => {
      const body = { library_id: library.input.value ? Number(library.input.value) : null, colour: colour ? colour.input.value : null };
      await api(`/requests/settings/books/${kind}`, { method: "PUT", body });
      return "Saved.";
    });
    return h("section", { class: "subgroup", "aria-labelledby": `defaults-${kind}` }, h("h3", { id: `defaults-${kind}` }, name), save);
  });
}
