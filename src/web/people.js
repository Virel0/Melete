// Who's in a title and who made it, a person's titles in the library, the collections the
// library has titles from, and one collection's films and series.

import { SignedOut, announce, api, failure, h, loading, metaRow, plural, show } from "/web/lib.js";
import { art, titleCard } from "/web/cards.js";
import { generation, signIn } from "/web/page-state.js";
import { hold, release } from "/web/page-parts.js";
import { madeActions } from "/web/manage-collections.js";

// "Erin Van Der Test" → "ET", "Dee" → "D": the letters standing in for a missing picture.
function initials(name) {
  const words = name.split(/\s+/).filter(Boolean);
  const first = (word) => [...(word ?? "")][0] ?? "";
  return (first(words[0]) + (words.length > 1 ? first(words.at(-1)) : "")).toUpperCase() || "?";
}

// A small round picture of someone in the credits, read only as it nears the screen; their
// initials when there's none, or it can't be read. The name beside it says who it is.
function face(name, src) {
  const letters = () => h("span", { class: "avatar avatar-credit avatar-none", "aria-hidden": "true" }, initials(name));
  if (!src) return letters();
  const img = h("img", { class: "avatar avatar-credit", src, alt: "", loading: "lazy", decoding: "async" });
  img.addEventListener("error", () => img.replaceWith(letters()), { once: true });
  return img;
}

// One person in a title's credits: their picture and name, linking to their page, and what
// they did.
function personItem(name, personId, what, profile) {
  return h(
    "li",
    {},
    h("span", { class: "path" }, h("a", { class: "credit", href: `#/people/${personId}` }, face(name, profile), h("span", { class: "credit-name" }, name))),
    what ? h("span", { class: "size" }, what) : null,
  );
}

// A collection's page: TMDB's by its id, one made in Melete under `made/`.
export function collectionHref(c) {
  return c.made ? `#/collections/made/${c.id}` : `#/collections/${c.id}`;
}

// A title's collections, cast and crew, from its credits; null when there are none.
export function creditsSection(credits) {
  const { cast, crew } = credits;
  const collections = credits.collections ?? [];
  if (!cast.length && !crew.length && !collections.length) return null;
  const links = collections.flatMap((c, i) => [i ? ", " : "", h("a", { href: collectionHref(c) }, c.name)]);
  return h(
    "section",
    { "aria-labelledby": "credits-head" },
    h("h2", { id: "credits-head" }, "Cast and crew"),
    collections.length ? h("p", {}, "Part of ", ...links, ".") : null,
    crew.length ? h("h3", {}, "Made by") : null,
    crew.length ? h("ul", { class: "files credits" }, crew.map((c) => personItem(c.name, c.person_id, c.job, c.profile))) : null,
    cast.length ? h("h3", {}, "Cast") : null,
    cast.length ? h("ul", { class: "files credits" }, cast.map((c) => personItem(c.name, c.person_id, c.character, c.profile))) : null,
  );
}

// A person's page: their picture and their titles in the library, with what they did in each.
export async function personPage(id, gen) {
  show("Person", loading("this person"));
  const p = await api(`/people/${id}`);
  if (gen !== generation) return;
  const roles = (t) => [...t.characters.map((c) => `as ${c}`), ...t.jobs].join(", ");
  show(
    p.name,
    h(
      "div",
      { class: "title-head" },
      p.profile ? h("div", { class: "poster" }, h("img", { src: p.profile, alt: "" })) : null,
      h(
        "div",
        { class: "facts" },
        h("h1", {}, p.name),
        metaRow([plural(p.titles.length, "title in the library", "titles in the library")]),
      ),
    ),
    p.titles.length
      ? h(
          "ul",
          { class: "grid" },
          p.titles.map((t) => {
            const card = titleCard(t.kind === "movie" ? "movies" : "series", t);
            const what = roles(t);
            if (what) card.querySelector(".card").append(h("div", { class: "meta" }, what));
            return card;
          }),
        )
      : h("p", { class: "status" }, "None of their titles is in the library now."),
  );
}

const STATES = { requested: "Requested", requestable: "Not in the library" };

// "3 films and a series": what a collection holds that's in the library.
function holds(c) {
  const films = c.films ? plural(c.films, "film", "films") : null;
  const series = c.series === 1 ? "a series" : c.series ? `${c.series} series` : null;
  return [films, series].filter(Boolean).join(" and ") || "Nothing in it yet";
}

// `#/collections`: each collection the library has a title from, as a poster card with how many
// of its films and series are in, by name.
export async function collectionsPage(gen) {
  show("Collections", loading("the collections"));
  const collections = await api("/collections");
  if (gen !== generation) return;
  const card = (c) =>
    h(
      "li",
      {},
      h(
        "a",
        { class: "card", href: collectionHref(c) },
        art(c.poster, c.name),
        h("div", { class: "title" }, c.name),
        h("div", { class: "meta" }, holds(c)),
      ),
    );
  show(
    "Collections",
    h("h1", {}, "Collections"),
    collections.length
      ? h("ul", { class: "grid" }, collections.map(card))
      : h("p", { class: "note" }, "No collections yet. When a film in the library is part of a series of films, like a trilogy, its collection shows here."),
  );
}

// A collection's page: its films and series in release order, those in the library linking to
// them, and Ask for it under the films it hasn't that nobody has asked for. TMDB's is
// `#/collections/{id}`, one made in Melete `#/collections/made/{id}`. An admin can take out
// what was added by hand: anything in one made in Melete, and a series in TMDB's.
export async function collectionPage(id, gen, { made = false, admin = false } = {}) {
  const path = made ? `/collections/made/${id}` : `/collections/${id}`;
  show("Collection", loading("the collection"));
  const c = await api(path);
  if (gen !== generation) return;
  const reload = () => collectionPage(id, gen, { made, admin });
  // The outcome is said in place, the film's state follows, and focus goes to the link that
  // takes the button's place.
  const askFor = (item, state) => {
    const said = h("p", { class: "meta", role: "status" });
    const button = h("button", { type: "button", class: "quiet", "aria-label": `Ask for ${item.title}` }, "Ask for it");
    button.addEventListener("click", async () => {
      if (!hold(button)) return;
      said.textContent = "Asking…";
      try {
        const asked = await api("/requests", { method: "POST", body: { kind: "movie", tmdb_id: item.tmdb_id } });
        said.textContent =
          asked.state === "approved" ? `Approved: ${asked.title} is on its way.` : `Asked for ${asked.title}. An admin will decide.`;
        state.textContent = STATES.requested;
        const mine = h("a", { href: "#/requests/mine" }, "See your requests");
        button.replaceWith(mine);
        mine.focus();
      } catch (err) {
        if (err instanceof SignedOut) return signIn("Your session ended. Sign in again.");
        said.textContent = err.message;
        release(button);
      }
    });
    return h("div", { class: "card-ask" }, button, said);
  };
  // Remove, for what an admin added: the title stays in the library.
  const removeButton = (item) => {
    if (!admin || !item.library_id || !(c.made || item.kind === "series")) return null;
    const said = h("p", { class: "meta", role: "status" });
    const button = h("button", { type: "button", class: "tertiary", "aria-label": `Remove ${item.title} from ${c.name}` }, "Remove");
    button.addEventListener("click", async () => {
      if (!hold(button)) return;
      const which = item.kind === "series" ? "series_id" : "movie_id";
      try {
        await api(`${path}/titles?${which}=${item.library_id}`, { method: "DELETE" });
        announce(`Removed ${item.title} from ${c.name}`);
        // A collection left with nothing in the library is gone: back to the list of them.
        reload().catch((err) => {
          if (gen !== generation) return;
          if (err instanceof SignedOut) return signIn("Your session ended. Sign in again.");
          if (err.status === 404) location.hash = "#/collections";
          else show("Error", failure(err, reload));
        });
      } catch (err) {
        if (err instanceof SignedOut) return signIn("Your session ended. Sign in again.");
        said.textContent = err.message;
        release(button);
      }
    });
    return h("div", { class: "card-ask" }, button, said);
  };
  const film = (item) => {
    const facts = [h("div", { class: "title" }, item.title), item.year ? h("div", { class: "meta" }, String(item.year)) : null];
    if (item.state === "playable") {
      const href = `#/${item.kind === "series" ? "series" : "movies"}/${item.library_id}`;
      return h("li", {}, h("a", { class: "card", href }, art(item.poster), ...facts), removeButton(item));
    }
    const state = h("div", { class: "meta" }, STATES[item.state] ?? "");
    const card = h("div", { class: "card" }, art(item.poster), ...facts, state);
    return h("li", {}, card, item.state === "requestable" ? askFor(item, state) : null);
  };
  const note = c.made || c.all_films ? null : "Only the films in the library are shown.";
  show(
    c.name,
    h("h1", {}, c.name),
    admin && c.made ? madeActions(c, () => signIn("Your session ended. Sign in again."), reload) : null,
    note ? h("p", { class: "note" }, note) : null,
    c.items.length
      ? h("ul", { class: "grid" }, c.items.map(film))
      : h("p", { class: "note" }, "Nothing in it yet. Add films and series to it from their pages under Manage."),
  );
}
