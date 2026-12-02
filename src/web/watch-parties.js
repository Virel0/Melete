// Watch parties that last (`/parties*`): `#/together` lists the parties you're in, makes one,
// and joins a watch party by its code; `#/together/{id}` is one party: where it picks up, its
// history, its Skip filler, and opening, joining, renaming and deleting it.
//
// A party has its own history, kept apart from each member's: what it watches while it's open
// moves it on, and watching alone never does. Only who made a party opens, renames or deletes
// it; the others join it while it's open. Opening or joining goes to the player, where the
// party plays in step (watch-together.js).

import { SignedOut, announce, api, episodeLabel, failure, h, loading, metaRow, plural } from "/web/lib.js";
import { askFirst } from "/web/manage-parts.js";
import { art } from "/web/cards.js";
import { wideTile } from "/web/watch-tiles.js";
import { titleHref } from "/web/watch-play.js";
import { followParty, joinForm, partyHref, pickUp, partyNow } from "/web/watch-together.js";

// What an entry of the party's history or "next up" is: the film, or the series and episode.
function what(entry) {
  if (!entry.series_id) return entry.title;
  return `${entry.title}, ${episodeLabel(entry.season, entry.episode, entry.episode_name)}`;
}

const minutes = (seconds) => plural(Math.max(1, Math.round(seconds / 60)), "minute", "minutes");

// Where the party picks up, in a line.
function placeLine(entry) {
  if (entry.kind === "next") return `Next: ${what(entry)}`;
  return `${what(entry)}, ${minutes(entry.position_seconds)} in`;
}

// Who else is in it, by username.
function others(party, me) {
  const names = party.people.map((p) => p.username).filter((name) => name !== me.username);
  return names.length ? `With ${names.join(", ")}` : "Just you so far";
}

// Opens or joins a party's session by `path` and plays it: the player opens on its file and
// follows it. A device follows one party at a time, so another it's in is left first.
async function goTo(party, path, body = {}) {
  await leaveOther(party);
  const answer = await followParty(path, body);
  location.hash = partyHref(answer.party);
}

// Leaves the watch party this device is in when it's another one.
async function leaveOther(party) {
  const now = partyNow();
  if (now && now.party?.id !== party.id) await api(`/watch-parties/${now.id}/leave`, { method: "POST" }).catch(() => {});
}

// The party's main action: open it (who made it), go back to its session, or join it.
function mainAction(party, ctx, said) {
  const inIt = partyNow()?.party?.id === party.id;
  if (party.session && inIt) return h("a", { class: "button", href: partyHref(partyNow()) }, "Go back to it");
  if (!party.you_made_it && !party.session) return h("p", { class: "note" }, `${party.owner} opens it when you watch together.`);
  const opening = party.you_made_it && !party.session;
  // Nothing to pick up from yet: it's opened from the player, on what plays there.
  if (opening && !party.place) return h("p", { class: "note" }, "Open it from the player, under Together.");
  const button = h("button", { type: "button" }, opening ? "Open" : "Join");
  button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      const path = opening ? `/parties/${party.id}/session` : `/parties/${party.id}/session/join`;
      await goTo(party, path);
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
      button.disabled = false;
    }
  });
  return button;
}

// A party in the list: the poster of where it picks up (art drawn from its name before it has
// watched anything), its name, who's in it, and its main action.
function partyRow(party, ctx) {
  const said = h("p", { class: "note", role: "status" });
  const place = party.place ? placeLine(party.place) : "Nothing watched together yet";
  const open = party.session ? `Open now, ${plural(party.session.devices, "device", "devices")} in it` : null;
  return h(
    "li",
    { class: "pictured" },
    art(party.place?.poster, party.place ? party.place.title : party.name),
    h("div", {}, h("h2", {}, h("a", { href: `#/together/${party.id}` }, party.name)), metaRow([others(party, ctx.me), open]), h("p", {}, place), said),
    h("div", { class: "row-actions" }, mainAction(party, ctx, said)),
  );
}

// Making a party: its name, then its page.
function makeForm(ctx) {
  const input = h("input", { id: "party-name", maxlength: "60", autocomplete: "off", required: true, placeholder: "Friday anime" });
  const said = h("p", { class: "note", role: "status" });
  const form = h("form", { class: "search-row", novalidate: true }, h("label", { for: input.id }, "Name a new party"), input, h("button", { type: "submit" }, "Make party"), said);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!input.value.trim()) {
      said.textContent = "Give it a name, like Friday anime.";
      input.focus();
      return;
    }
    try {
      const made = await api("/parties", { method: "POST", body: { name: input.value } });
      announce(`Made ${made.name}`);
      location.hash = `#/together/${made.id}`;
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
    }
  });
  return form;
}

// `#/together`: the parties you're in, making one, and joining by code.
export async function partiesPage(ctx, show) {
  show("Watch parties", h("h1", {}, "Watch parties"), loading("your watch parties"));
  let parties;
  try {
    [parties] = await Promise.all([api("/parties"), pickUp()]);
  } catch (err) {
    if (err instanceof SignedOut) return ctx.signedOut();
    if (ctx.current()) show("Watch parties", h("h1", {}, "Watch parties"), failure(err, () => partiesPage(ctx, show)));
    return;
  }
  if (!ctx.current()) return;
  const list = parties.length
    ? h("ul", { class: "rows parties" }, parties.map((p) => partyRow(p, ctx)))
    : h("p", { class: "note" }, "No watch parties yet. Make one to keep your place when you watch a series with others: it remembers where you got to together, whoever watches ahead alone.");
  show(
    "Watch parties",
    h("h1", {}, "Watch parties"),
    list,
    makeForm(ctx),
    h("h2", {}, "Join with a code"),
    h("p", { class: "note" }, "Someone in a party you're not in yet can give you its code. Joining puts the party on this page for you."),
    joinForm(ctx),
  );
}

// An entry as Watch's landscape tile draws it: the episode's still (else the backdrop or
// poster) with its code, how far in the party got, and "Next" or "Watched" under it. It opens
// the title's page; playing is the party's to do, not a tile's.
function entryTile(entry) {
  const kind = entry.series_id ? "series" : "movie";
  const item = {
    kind,
    id: entry.series_id ?? entry.movie_id,
    title: entry.title,
    poster: entry.poster,
    backdrop: entry.backdrop,
    episode: entry.season !== null && entry.episode !== null ? { season: entry.season, episode: entry.episode, name: entry.episode_name, still: entry.still } : null,
    progress: entry.kind === "resume" || entry.kind === "started" ? { position_seconds: entry.position_seconds, duration_seconds: entry.duration_seconds, watched: false } : null,
  };
  const badge = { next: "Next", watched: "Watched" }[entry.kind] ?? null;
  return wideTile(item, item.id ? titleHref(item) : null, badge);
}

function entryShelf(entries, party, ctx, said) {
  return h(
    "ul",
    { class: "watch-shelf wide party-shelf" },
    entries.map((entry) => {
      // Who made it may open the party on any of these instead of where it picks up.
      const here = party.you_made_it && !party.session ? h("button", { type: "button", class: "quiet", "aria-label": `Watch ${what(entry)} together` }, "Watch this") : null;
      here?.addEventListener("click", async () => {
        here.disabled = true;
        try {
          const body = { file_id: entry.file_id, position_ms: Math.round(entry.position_seconds * 1000) };
          await goTo(party, `/parties/${party.id}/session`, body);
        } catch (err) {
          if (err instanceof SignedOut) return ctx.signedOut();
          said.textContent = err.message;
          here.disabled = false;
        }
      });
      return h("li", {}, entryTile(entry), here);
    }),
  );
}

// Renaming in place: the name as a field, saved or kept.
function renaming(party, ctx, where, back, reload) {
  const input = h("input", { id: "party-rename", maxlength: "60", value: party.name, autocomplete: "off" });
  const said = h("p", { class: "note", role: "status" });
  const save = h("button", { type: "submit" }, "Save name");
  const keep = h("button", { type: "button", class: "quiet" }, "Keep the name");
  const form = h("form", { class: "search-row", novalidate: true }, h("label", { for: input.id }, "Party name"), input, save, keep, said);
  keep.addEventListener("click", () => {
    where.replaceChildren();
    back.focus();
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      const renamed = await api(`/parties/${party.id}`, { method: "PATCH", body: { name: input.value } });
      announce(`Renamed to ${renamed.name}`);
      reload();
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
    }
  });
  where.replaceChildren(form);
  input.focus();
}

// What who made the party can do besides opening it: close its session, rename it, delete it.
function ownerActions(party, ctx, reload) {
  if (!party.you_made_it) return [];
  const more = h("div");
  const close = party.session ? h("button", { type: "button", class: "quiet" }, "Close for everyone") : null;
  close?.addEventListener("click", () =>
    askFirst(more, {
      question: `Close ${party.name} for everyone in it? Guests' links stop working. The party and where it got to stay for next time.`,
      confirm: "Close it",
      keep: "Keep it open",
      back: close,
      signedOut: ctx.signedOut,
      run: async () => {
        await api(`/parties/${party.id}/session`, { method: "DELETE" });
        announce(`Closed ${party.name}`);
        reload();
      },
    }),
  );
  const rename = h("button", { type: "button", class: "quiet" }, "Rename");
  rename.addEventListener("click", () => renaming(party, ctx, more, rename, reload));
  const remove = h("button", { type: "button", class: "quiet" }, "Delete…");
  remove.addEventListener("click", () =>
    askFirst(more, {
      question: `Delete ${party.name}? Its history goes, and can't be brought back${party.session ? ", and it ends now for everyone in it, guests too" : ""}. Everyone's own history stays as it is.`,
      confirm: `Delete ${party.name}`,
      keep: "Keep it",
      back: remove,
      signedOut: ctx.signedOut,
      run: async () => {
        await api(`/parties/${party.id}`, { method: "DELETE" });
        announce(`Deleted ${party.name}`);
        location.hash = "#/together";
      },
    }),
  );
  return [close, rename, remove, more];
}

// The party's own Skip filler: a switch for who made it, and a line saying how it's set for
// everyone else. While it's on, the party's "next up" and the next episode its player offers
// pass over episodes marked filler; members' own switches play no part in it.
function fillerSwitch(party, ctx, reload) {
  const how = "Up next passes over episodes marked filler (mixed ones and any without a mark still play).";
  if (!party.you_made_it) return h("p", { class: "note" }, party.skip_filler ? `Skips filler, as ${party.owner} set it. ${how}` : `Doesn't skip filler. ${party.owner} can turn it on.`);
  const said = h("span", { class: "form-result", role: "status" });
  const button = h("button", { type: "button", role: "switch", class: "switch", "aria-checked": String(party.skip_filler) }, h("span", { class: "switch-track", "aria-hidden": "true" }), "Skip filler");
  button.addEventListener("click", async () => {
    const on = !party.skip_filler;
    button.disabled = true;
    try {
      await api(`/parties/${party.id}/skip-filler`, { method: "PUT", body: { skip_filler: on } });
      announce(on ? `${party.name} skips filler now.` : `${party.name} doesn't skip filler now.`);
      reload();
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
      button.disabled = false;
    }
  });
  return h("div", { class: "note" }, h("p", {}, h("span", { class: "switch-box" }, button), " ", said), h("p", {}, `For everyone in the party. ${how}`));
}

// `#/together/{id}`: one party, where it picks up, and its history.
export async function partyPage(id, ctx, show) {
  const reload = () => partyPage(id, ctx, show);
  show("Watch party", loading("the watch party"));
  let party;
  try {
    [party] = await Promise.all([api(`/parties/${id}`), pickUp()]);
  } catch (err) {
    if (err instanceof SignedOut) return ctx.signedOut();
    if (ctx.current()) show("Watch party", h("p", {}, h("a", { href: "#/together" }, "Watch parties")), failure(err, reload));
    return;
  }
  if (!ctx.current()) return;
  const said = h("p", { class: "note", role: "status" });
  const picksUp = party.place
    ? `Picks up at ${party.place.kind === "next" ? what(party.place) : placeLine(party.place)}.`
    : party.you_made_it
      ? "It hasn't watched anything together yet. To open it, play what you'll watch and choose this party under Together in the player."
      : `It hasn't watched anything together yet. ${party.owner} opens it from the player.`;
  const open = party.session ? `Open now, ${plural(party.session.devices, "device", "devices")} in it. Others join with the code ${party.session.code}.` : null;
  show(
    party.name,
    h("p", {}, h("a", { href: "#/together" }, "Watch parties")),
    h("h1", {}, party.name),
    metaRow([party.you_made_it ? "You made it" : `Made by ${party.owner}`, others(party, ctx.me)]),
    h("p", {}, picksUp),
    open ? h("p", { class: "note" }, open) : null,
    fillerSwitch(party, ctx, reload),
    h("div", { class: "form-actions" }, party.place || party.session ? mainAction(party, ctx, said) : null, ...ownerActions(party, ctx, reload)),
    said,
    party.up_next.length ? [h("h2", {}, "Up next"), entryShelf(party.up_next, party, ctx, said)] : null,
    h("h2", {}, "Watched together"),
    party.history.length ? entryShelf(party.history, party, ctx, said) : h("p", { class: "note" }, "Nothing yet. What you watch while the party is open shows here; what anyone watches alone doesn't."),
  );
}
