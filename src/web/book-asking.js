// Asking for a book, an audiobook or a comic or manga series by its name: a book by its title
// and author, a series all of it, from a volume on, or some volumes. A book or audiobook can
// also be found on Open Library, and a manga series on MangaUpdates, when those are on, and
// asked for as what was found. Part of Requests' Ask for something.

import { field, form, group } from "/web/forms.js";
import { SignedOut, announce, api, h } from "/web/lib.js";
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
  if (asked.state === "approved") return `Approved: ${asked.title} is being looked for. Follow it under Your requests.`;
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
    author.box.hidden = isbn.box.hidden = find.hidden = series;
    found.replaceChildren();
    volumes.box.hidden = follow.box.hidden = !series;
    colour.box.hidden = findManga.hidden = k !== "manga";
  };
  const found = h("div", { class: "results", "aria-live": "polite" });
  const find = h("button", { type: "button", class: "quiet" }, "Find it on Open Library");
  find.addEventListener("click", () => findWork(ctx, { what, title, author, language }, found));
  const findManga = h("button", { type: "button", class: "quiet" }, "Find it on MangaUpdates");
  findManga.addEventListener("click", () => findSeries(ctx, { title, volumes, followBox, colour, language }, found));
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
    h("div", { class: "form-actions" }, find, findManga),
    found,
  );
}

// Works on Open Library by the title and author typed, each with a button to ask for it.
async function findWork(ctx, { what, title, author, language }, found) {
  const kind = what.input.value;
  const q = title.input.value.trim();
  if (!q) {
    title.fail("Enter the title to look for.");
    return title.input.focus();
  }
  title.clear();
  const params = new URLSearchParams({ kind, q });
  if (author.input.value.trim()) params.set("author", author.input.value.trim());
  found.replaceChildren(h("p", { class: "status" }, "Looking…"));
  let works;
  try {
    works = await api(`/requests/search/books?${params}`);
  } catch (err) {
    if (err instanceof SignedOut) return ctx.signedOut();
    return found.replaceChildren(h("p", { class: "status" }, err.message));
  }
  if (!ctx.current()) return;
  const row = (w) =>
    foundRow(ctx, {
      title: w.title,
      facts: [`by ${w.author}`, w.year ? String(w.year) : null, w.wanted && !w.in_library ? "Wanted" : null],
      asked: w.requested,
      here: w.in_library,
      body: () => {
        const body = { kind, title: w.title, author: w.author, ol_work_id: w.ol_work_id };
        if (language.input.value.trim()) body.language = language.input.value.trim();
        return body;
      },
    });
  found.replaceChildren(
    works.length
      ? h("ul", { class: "rows", "aria-label": "Found on Open Library" }, works.map(row))
      : h("p", { class: "status" }, "Nothing found on Open Library. Try fewer words, or ask for it by name above."),
    h("p", { class: "note" }, "Found on Open Library (openlibrary.org)."),
  );
}

// A row found by a search, with what it is and a button to ask for it with `body`, or why
// there's no need.
function foundRow(ctx, { title, facts, asked, here, body }) {
  const result = h("span", { class: "note", role: "status" });
  const actions = h("div", { class: "row-actions" });
  if (asked) actions.append(h("a", { class: "badge", href: "#/requests/mine" }, "You asked for this"));
  else if (here) actions.append(h("span", { class: "badge" }, "In your library"));
  else {
    const ask = h("button", { type: "button" }, "Ask for it");
    ask.addEventListener("click", async () => {
      const sent = body();
      if (!sent) return;
      ask.disabled = true;
      try {
        const done = await api("/requests/books", { method: "POST", body: sent });
        announce(said(done));
        actions.replaceChildren(h("a", { class: "badge", href: "#/requests/mine" }, "See your requests"), result);
        result.textContent = said(done);
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        result.textContent = err.message;
        ask.disabled = false;
      }
    });
    actions.append(ask, result);
  }
  return h("li", {}, h("div", {}, h("strong", {}, title), h("p", { class: "note" }, facts.filter(Boolean).join(", "))), actions);
}

// Manga series on MangaUpdates by the title typed, each asked for with the volumes, following
// and colour chosen in the form.
async function findSeries(ctx, { title, volumes, followBox, colour, language }, found) {
  const q = title.input.value.trim();
  if (!q) {
    title.fail("Enter the series to look for.");
    return title.input.focus();
  }
  title.clear();
  found.replaceChildren(h("p", { class: "status" }, "Looking…"));
  let series;
  try {
    series = await api(`/requests/search/manga?${new URLSearchParams({ q })}`);
  } catch (err) {
    if (err instanceof SignedOut) return ctx.signedOut();
    return found.replaceChildren(h("p", { class: "status" }, err.message));
  }
  if (!ctx.current()) return;
  const body = (s) => () => {
    const asked = volumesAsked(volumes.input.value);
    volumes.clear();
    if (asked.error) {
      volumes.fail(asked.error);
      volumes.input.focus();
      return null;
    }
    const sent = { kind: "comic", title: s.title, mu_series_id: s.mu_series_id, manga: true, ...asked };
    if (!followBox.checked) sent.follow = false;
    if (colour.input.value) sent.colour = colour.input.value;
    if (language.input.value.trim()) sent.language = language.input.value.trim();
    return sent;
  };
  const row = (s) =>
    foundRow(ctx, {
      title: s.title,
      facts: [s.kind, s.year ? String(s.year) : null, s.volumes_in_library ? `${s.volumes_in_library} in your library` : null, s.wanted ? "Wanted" : null],
      asked: s.requested,
      here: false,
      body: body(s),
    });
  found.replaceChildren(
    series.length
      ? h("ul", { class: "rows", "aria-label": "Found on MangaUpdates" }, series.map(row))
      : h("p", { class: "status" }, "Nothing found on MangaUpdates. Try fewer words, or ask for it by name above."),
    h("p", { class: "note" }, "Series data from MangaUpdates (mangaupdates.com)."),
  );
}
