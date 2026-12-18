// Asking for a book, an audiobook or a comic or manga series by its name: a book by its title
// and author, a series all of it, from a volume on, or some volumes. Part of Requests' Ask for
// something; finding them by search comes with the book services.

import { field, form, group } from "/web/forms.js";
import { announce, api, h } from "/web/lib.js";
import { volumesAsked } from "/web/book-volumes.js";

// What can be asked for here, and the request kind each is.
const ASKABLE = [
  ["book", "Book", "book"],
  ["audiobook", "Audiobook", "audiobook"],
  ["comic", "Comic series", "comic"],
  ["manga", "Manga series", "comic"],
];

export const COLOURS = [
  ["colour", "In colour"],
  ["black_and_white", "Black and white"],
  ["either", "Either"],
];

// Every request kind, books' too: the web UI lists them all (apps get only the kinds they name).
export const ALL_KINDS = "movie,series,artist,album,song,book,audiobook,comic";

function said(asked) {
  if (asked.state === "approved") return `Approved: ${asked.title} is wanted now.`;
  return `Asked for ${asked.title}. An admin will decide.`;
}

export function bookAsking(ctx) {
  const what = field("ask-book-kind", "What", h("select", {}, ASKABLE.map(([key, name]) => h("option", { value: key }, name))));
  const title = field("ask-book-title", "Title", h("input", { autocomplete: "off", maxlength: 300 }));
  const author = field("ask-book-author", "Author", h("input", { autocomplete: "off", maxlength: 300 }));
  const isbn = field("ask-book-isbn", "ISBN (optional)", h("input", { autocomplete: "off", inputmode: "numeric", maxlength: 20 }), "Pins down the book when the title is shared.");
  const volumes = field(
    "ask-book-volumes",
    "Volumes (optional)",
    h("input", { autocomplete: "off", maxlength: 300 }),
    "Empty for all of it, 5+ for volume 5 on, or a list like 1-3, 7.",
  );
  const followBox = h("input", { type: "checkbox", id: "ask-book-follow", checked: true });
  const follow = { box: h("div", { class: "check" }, followBox, h("label", { for: followBox.id }, "Also want new volumes as they come out")), input: followBox, clear() {} };
  const colour = field(
    "ask-book-colour",
    "Colour",
    h("select", {}, h("option", { value: "" }, "As set in your account"), COLOURS.map(([value, name]) => h("option", { value }, name))),
    "Some manga have a coloured edition.",
  );
  const language = field(
    "ask-book-language",
    "Language (optional)",
    h("input", { autocomplete: "off", maxlength: 20, class: "year" }),
    "A code like en or fr. Empty for the languages set in your account.",
  );

  const shape = () => {
    const k = what.input.value;
    const series = k === "comic" || k === "manga";
    title.box.querySelector("label").textContent = series ? "Series" : "Title";
    author.box.hidden = isbn.box.hidden = series;
    volumes.box.hidden = follow.box.hidden = !series;
    colour.box.hidden = k !== "manga";
  };
  what.input.addEventListener("change", shape);
  shape();

  const asking = form([what, title, author, isbn, volumes, follow, colour, language], "Ask for it", async () => {
    const [, , kind] = ASKABLE.find(([key]) => key === what.input.value);
    const body = { kind, title: title.input.value.trim() };
    if (!body.title) title.fail(kind === "comic" ? "Enter the series' name." : "Enter the title.");
    if (kind === "comic") {
      const asked = volumesAsked(volumes.input.value);
      if (asked.error) volumes.fail(asked.error);
      Object.assign(body, asked.error ? {} : asked, { follow: followBox.checked, manga: what.input.value === "manga" });
      if (body.manga && colour.input.value) body.colour = colour.input.value;
    } else {
      body.author = author.input.value.trim();
      if (!body.author) author.fail("Enter who it's by.");
      if (isbn.input.value.trim()) body.isbn = isbn.input.value.trim();
    }
    if (language.input.value.trim()) body.language = language.input.value.trim();
    if (asking.querySelector("[aria-invalid=true]")) return null;
    const asked = await api("/requests/books", { method: "POST", body });
    if (!ctx.current()) return null;
    announce(said(asked));
    return said(asked);
  });
  return group(
    "Books, audiobooks and comics",
    h("p", { class: "note" }, "Ask for one by its name. An admin decides, unless your requests go straight through."),
    asking,
  );
}
