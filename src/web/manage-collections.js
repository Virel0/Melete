// Putting collections together, for admins. In Manage, a title's Collections panel: the
// collections it's in, each with Remove, and adding it to one, or to a new one made by name. On a
// collection made in Melete, Rename and Delete.
//
// - collectionsPanel(ctx, title): the panel for `title`, { movie_id } or { series_id } with its
//   `title`; a film joins collections made in Melete, a series TMDB's too.
// - madeActions(c, signedOut, reload): Rename and Delete… for collection `c` made in Melete.

import { SignedOut, announce, api, h } from "/web/lib.js";
import { askFirst } from "/web/manage-parts.js";

// A collection's API path, and its page's: TMDB's by its id, one made in Melete under `made/`.
const pathOf = (c) => (c.made ? `/collections/made/${c.id}` : `/collections/${c.id}`);
const hrefOf = (c) => `#${pathOf(c)}`;
const keyOf = (c) => `${c.made ? "made" : "tmdb"}:${c.id}`;

export function collectionsPanel(ctx, title) {
  const series = Boolean(title.series_id);
  const which = series ? { series_id: title.series_id } : { movie_id: title.movie_id };
  const panel = h("section", { class: "collections-panel", "aria-labelledby": "collections-head" });
  const said = h("p", { class: "form-result", role: "status" });
  const failed = (err) => {
    if (err instanceof SignedOut) return ctx.signedOut();
    said.textContent = err.message;
  };
  const add = async (c) => {
    await api(`${pathOf(c)}/titles`, { method: "POST", body: which });
    announce(`Added ${title.title} to ${c.name}`);
  };

  const draw = async (focus = null) => {
    let credits, all;
    try {
      [credits, all] = await Promise.all([api(`/${series ? "series" : "movies"}/${series ? title.series_id : title.movie_id}/credits`), api("/collections")]);
    } catch (err) {
      return failed(err);
    }
    const inIt = credits.collections ?? [];
    const taken = new Set(inIt.map(keyOf));
    // A film is in TMDB's collection by TMDB's say; it joins only those made here.
    const own = (c) => series || c.made;
    const rows = inIt.map((c) => {
      const remove = own(c) ? h("button", { type: "button", class: "tertiary", "aria-label": `Remove ${title.title} from ${c.name}` }, "Remove") : null;
      remove?.addEventListener("click", async () => {
        remove.disabled = true;
        try {
          const key = series ? "series_id" : "movie_id";
          await api(`${pathOf(c)}/titles?${key}=${which[key]}`, { method: "DELETE" });
          announce(`Removed ${title.title} from ${c.name}`);
          draw("#collection-pick");
        } catch (err) {
          remove.disabled = false;
          failed(err);
        }
      });
      return h("li", {}, h("a", { href: hrefOf(c) }, c.name), own(c) ? null : h("span", { class: "note" }, " (TMDB's)"), remove ? [" ", remove] : null);
    });
    const choices = all.filter((c) => own(c) && !taken.has(keyOf(c)));
    const pick = h("select", { id: "collection-pick" }, choices.map((c) => h("option", { value: keyOf(c) }, c.name)));
    const addButton = h("button", { type: "submit" }, "Add");
    const addForm = h("form", { class: "search-row", novalidate: true }, h("label", { for: pick.id }, "Add to"), pick, addButton);
    addForm.addEventListener("submit", async (event) => {
      event.preventDefault();
      const c = choices.find((x) => keyOf(x) === pick.value);
      if (!c) return;
      addButton.disabled = true;
      try {
        await add(c);
        draw("#collection-pick");
      } catch (err) {
        addButton.disabled = false;
        failed(err);
      }
    });
    const name = h("input", { id: "collection-new", maxlength: "80", autocomplete: "off", placeholder: "Wizarding World" });
    const make = h("button", { type: "submit", class: "quiet" }, "Make and add");
    const makeForm = h("form", { class: "search-row", novalidate: true }, h("label", { for: name.id }, "Or a new collection named"), name, make);
    makeForm.addEventListener("submit", async (event) => {
      event.preventDefault();
      if (!name.value.trim()) {
        said.textContent = "Give it a name, like Wizarding World.";
        return name.focus();
      }
      make.disabled = true;
      let made = null;
      try {
        made = await api("/collections/made", { method: "POST", body: { name: name.value } });
        await add({ ...made, made: true });
        draw("#collection-new");
      } catch (err) {
        make.disabled = false;
        failed(err);
        // Made but not added: it's now among those to add to, rather than made again.
        if (made) draw("#collection-pick");
      }
    });
    panel.replaceChildren(
      h("h2", { class: "part", id: "collections-head", tabindex: "-1" }, "Collections"),
      inIt.length ? h("ul", { class: "plain" }, rows) : h("p", { class: "note" }, "It isn't in a collection yet."),
      ...(choices.length ? [addForm] : []),
      makeForm,
      h("p", { class: "note" }, series ? "A series can join TMDB's collection of its films, or one made here." : "TMDB says which of its collections a film is in; here a film joins collections made in Melete."),
      said,
    );
    if (focus) panel.querySelector(focus)?.focus();
  };
  draw("#collections-head");
  return panel;
}

export function madeActions(c, signedOut, reload) {
  const more = h("div");
  const rename = h("button", { type: "button", class: "quiet" }, "Rename");
  rename.addEventListener("click", () => {
    const input = h("input", { id: "collection-rename", maxlength: "80", value: c.name, autocomplete: "off" });
    const said = h("p", { class: "form-result", role: "status" });
    const keep = h("button", { type: "button", class: "quiet" }, "Keep the name");
    const form = h("form", { class: "search-row", novalidate: true }, h("label", { for: input.id }, "Collection name"), input, h("button", { type: "submit" }, "Save name"), keep, said);
    keep.addEventListener("click", () => {
      more.replaceChildren();
      rename.focus();
    });
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      try {
        const renamed = await api(pathOf(c), { method: "PATCH", body: { name: input.value } });
        announce(`Renamed to ${renamed.name}`);
        reload();
      } catch (err) {
        if (err instanceof SignedOut) return signedOut();
        said.textContent = err.message;
      }
    });
    more.replaceChildren(form);
    input.focus();
  });
  const remove = h("button", { type: "button", class: "quiet" }, "Delete…");
  remove.addEventListener("click", () =>
    askFirst(more, {
      question: `Delete ${c.name}? Its films and series stay in the library.`,
      confirm: `Delete ${c.name}`,
      keep: "Keep it",
      back: remove,
      signedOut,
      run: async () => {
        await api(pathOf(c), { method: "DELETE" });
        announce(`Deleted ${c.name}`);
        location.hash = "#/collections";
      },
    }),
  );
  return [h("div", { class: "form-actions" }, rename, remove), more];
}
