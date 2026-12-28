// A request as it's listed: its poster or cover, what it is, who decided and when, where it's got
// to season by season and where it's coming from, taking it back, changing the season a waiting
// one asks for, and putting a song asked for in a playlist, where it waits until it arrives.

import { confirmInline, when } from "/web/forms.js";
import { SignedOut, api, h, metaRow, plural, seasonName } from "/web/lib.js";
import { stepBar } from "/web/progress.js";
import { art } from "/web/cards.js";
import { ago } from "/web/manage-parts.js";
import { seesAllMusic } from "/web/music-access.js";
import { playlistPicker } from "/web/music-playlist-pick.js";
import { volumesSaid } from "/web/book-volumes.js";
import { waitsNote } from "/web/approved-at-once.js";

export const KINDS = { movie: "Movie", series: "Series", artist: "Artist", album: "Album", song: "Song" };
const STATES = { requested: "Waiting for an admin", approved: "Approved", declined: "Declined" };
// Books, audiobooks and comics are asked for on their own form, not searched for.
const BOOK_KINDS = { book: "Book", audiobook: "Audiobook", comic: "Comic" };
const COLOURS = { colour: "In colour", black_and_white: "Black and white" };

// What it is, in a few words: its year, who it's by, which season; a comic's volumes, and a
// manga's colour.
export function facts(r) {
  return metaRow([
    r.manga ? "Manga" : (KINDS[r.kind] ?? BOOK_KINDS[r.kind]),
    r.year ? String(r.year) : null,
    r.artist ? `by ${r.artist}` : null,
    r.author ? `by ${r.author}` : null,
    r.kind === "series" ? (r.season === null || r.season === undefined ? "Whole series" : seasonName(r.season)) : null,
    r.kind === "comic" ? volumesSaid(r) : null,
    r.kind === "comic" && r.follow ? "New volumes too" : null,
    COLOURS[r.colour] ?? null,
  ]);
}

// A request's or a result's poster, or an album's or song's cover, beside its words (a row of
// class `pictured`); an empty frame when there's none, so the words line up.
export function picture(r) {
  const frame = art(r.poster);
  if (r.kind !== "movie" && r.kind !== "series" && !BOOK_KINDS[r.kind]) frame.classList.add("square");
  return frame;
}

// An artist's portrait's credit, from Wikimedia Commons, whose licences ask for it to be shown
// with the picture: "Portrait: Some One, CC BY-SA 4.0, Wikimedia Commons", the licence and
// Commons linked when their pages are given. Nothing when there's no portrait.
export function posterCredit(r) {
  const credit = r.poster_credit;
  if (!credit) return null;
  const link = (href, text) =>
    href && /^https?:\/\//.test(href) ? h("a", { href, target: "_blank", rel: "noopener noreferrer" }, text) : text;
  return h(
    "p",
    { class: "note" },
    "Portrait: ",
    credit.author ?? "author not given",
    credit.licence ? [", ", link(credit.licence_url, credit.licence)] : null,
    ", ",
    link(credit.source_url, "Wikimedia Commons"),
  );
}

// A moment as "2 days ago", the date and time in full on hover.
function lately(unix) {
  return h("span", { title: when(unix) }, ago(unix));
}

// Who decided and when: "Approved by alice 2 days ago." An approval nobody had to make (the
// requester's go straight through) is said so.
function decision(r) {
  if (r.state !== "approved" && r.state !== "declined") return null;
  const at = r.decided_at ? lately(r.decided_at) : null;
  if (r.state === "approved" && !r.decided_by) return ["Approved at once", at ? [", ", at] : null, "."];
  const verb = r.state === "approved" ? "Approved" : "Declined";
  return [verb, r.decided_by ? ` by ${r.decided_by}` : null, at ? [" ", at] : null, "."];
}

// Where it's coming from and when that last changed: "From a torrent, updated 5 minutes ago."
const SOURCES = { torrent: "From a torrent", soulseek: "From Soulseek" };
function whence(p) {
  const from = SOURCES[p?.source];
  const updated = p?.updated_at ? lately(p.updated_at) : null;
  if (!from && !updated) return null;
  return h("p", { class: "note" }, from ? [from, updated ? [", updated ", updated] : null] : ["Updated ", updated], ".");
}

// What a request's row says when the download found for it died: no one was sharing it.
function deadNote() {
  return h("p", { class: "note state-failed" }, "No one is sharing what was found, so nothing will come of it. It's still looked out for, in case another release appears.");
}

// Where a season stands, in the words the step bar uses.
const SEASON_STEPS = {
  searching: "Looking for a download",
  downloading: "Downloading",
  transferring: "Transferring",
  importing: "Importing",
  in_library: "In your library",
  failed: "Failed",
  wanted: "Not asked for",
};

// "3 of 10 episodes", or as much as is known.
function episodeCount(s) {
  if (s.episodes === null) return s.in_library ? `${plural(s.in_library, "episode", "episodes")} here` : null;
  if (s.episodes === 0) return s.in_library ? `${plural(s.in_library, "episode", "episodes")} here` : "Not aired yet";
  return `${s.in_library} of ${plural(s.episodes, "episode", "episodes")}`;
}

function seasonComplete(s) {
  return s.episodes !== null && s.episodes > 0 && s.in_library >= s.episodes;
}

// One season: its name, where it stands, how much is here, and asking for it when nobody has.
function seasonItem(ctx, r, s, waiting) {
  const label =
    s.step === "downloading" && s.percent !== null
      ? `Downloading, ${Math.round(s.percent)}%`
      : s.step === "searching" && s.episodes === 0
        ? "Waiting for it to air"
        : s.dead
          ? "No one is sharing it"
          : (SEASON_STEPS[s.step] ?? s.step);
  const actions = h("span", { class: "season-actions" });
  if (waiting) {
    actions.append(h("span", { class: "note" }, "You asked; waiting for an admin."));
  } else if (!s.monitored && !seasonComplete(s)) {
    const said = h("span", { class: "note", role: "status" });
    const button = h("button", { type: "button", class: "quiet" }, `Ask for ${seasonName(s.season).toLowerCase()}`);
    button.addEventListener("click", async () => {
      button.disabled = true;
      said.textContent = "Asking…";
      try {
        const asked = await api("/requests", { method: "POST", body: { kind: "series", tmdb_id: r.tmdb_id, season: s.season } });
        const message =
          asked.state === "approved"
            ? `Asked for ${seasonName(s.season).toLowerCase()} of ${r.title}; it's being looked for.`
            : `Asked for ${seasonName(s.season).toLowerCase()} of ${r.title}. An admin will decide.`;
        ctx.reload(message);
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        said.textContent = err.message;
        button.disabled = false;
      }
    });
    actions.append(button, said);
  }
  return h(
    "li",
    {},
    h("span", { class: "season-name" }, seasonName(s.season)),
    h("span", { class: `badge${s.step === "failed" || s.dead ? " state-failed" : ""}`, title: s.dead ? "What was found has no seeders, so nothing will come of it; it's still looked out for." : null }, label),
    s.step === "downloading" && s.percent !== null
      ? h("progress", { max: 100, value: s.percent, "aria-label": `${seasonName(s.season)}: ${Math.round(s.percent)}% downloaded` })
      : null,
    episodeCount(s) ? h("span", { class: "note" }, episodeCount(s)) : null,
    actions,
  );
}

// A series request's seasons: the ones it asked for, then (on the newest request for the
// series) the others, which can be asked for from here.
function seasonList(ctx, r, { items = [], others = false, open } = {}) {
  const waiting = (season) =>
    items.some((o) => o.kind === "series" && o.tmdb_id === r.tmdb_id && o.season === season && o.state === "requested");
  const own = r.season === null ? r.seasons : r.seasons.filter((s) => s.season === r.season);
  const list = h("ul", { class: "request-seasons", "aria-label": `Seasons of ${r.title}` }, own.map((s) => seasonItem(ctx, r, s, false)));
  if (r.season === null || !others) return list;
  // Seasons asked for in another of your requests have their own row.
  const mine = new Set(items.filter((o) => o.kind === "series" && o.tmdb_id === r.tmdb_id && o.state === "approved").map((o) => o.season));
  const rest = mine.has(null) ? [] : r.seasons.filter((s) => s.season !== r.season && !mine.has(s.season));
  if (!rest.length) return list;
  const askable = rest.filter((s) => !s.monitored && !seasonComplete(s) && !waiting(s.season)).length;
  const more = h(
    "details",
    { open: open?.has(r.id) },
    h("summary", {}, askable ? `Other seasons (${askable} you can ask for)` : "Other seasons"),
    h("ul", { class: "request-seasons" }, rest.map((s) => seasonItem(ctx, r, s, waiting(s.season)))),
  );
  more.addEventListener("toggle", () => (more.open ? open?.add(r.id) : open?.delete(r.id)));
  return [list, more];
}

// A request as its requester sees it: where it's got to, and taking it back while it waits.
export function requestRow(ctx, r, { decide: deciding, ...mineOpts } = {}) {
  const actions = h("div", { class: "row-actions" });
  if (r.state === "requested" && r.kind === "series") {
    actions.append(h("button", { type: "button", class: "quiet", onclick: () => changingSeason(ctx, r, actions) }, "Change season"));
  }
  if (r.state === "requested" && !deciding) {
    const back = h("button", { type: "button", class: "quiet" }, "Take back");
    back.addEventListener("click", () =>
      confirmInline(actions, {
        question: `Take back your request for ${r.title}?`,
        confirm: "Take back request",
        keep: "Keep it",
        run: async () => {
          await api(`/requests/${r.id}`, { method: "DELETE" });
          ctx.reload(`Took back your request for ${r.title}.`);
        },
      }),
    );
    actions.append(back);
  }
  const pick = h("div", { class: "request-pick" });
  // A song asked for can wait in a playlist of the asker's until it's in the library.
  if (r.kind === "song" && r.state !== "declined" && !deciding && seesAllMusic()) {
    const toggle = h("button", { type: "button", class: "quiet", "aria-expanded": "false" }, "Add to playlist");
    toggle.addEventListener("click", () => {
      const opening = toggle.getAttribute("aria-expanded") !== "true";
      toggle.setAttribute("aria-expanded", String(opening));
      pick.replaceChildren(opening ? playlistPicker([], r.title, { waiting: r.id }) : "");
    });
    actions.prepend(toggle);
  }
  const state = h("span", { class: `badge${r.state === "declined" ? " state-failed" : ""}` }, STATES[r.state] ?? r.state);
  // A series goes season by season; one step for all of it would say "in your library" once
  // any episode is.
  const progress =
    r.seasons?.length && !deciding
      ? seasonList(ctx, r, mineOpts)
      : r.state === "approved" && r.progress
        ? [stepBar(r.progress), whence(r.progress)].concat(r.progress.dead ? [deadNote()] : [])
        : r.state === "approved" && r.kind === "artist"
          ? h("p", { class: "note" }, "Their albums are looked for one by one.")
          : null;
  return h(
    "li",
    { class: "pictured" },
    picture(r),
    h(
      "div",
      {},
      h("strong", {}, r.title),
      " ",
      state,
      facts(r),
      h(
        "p",
        { class: "note" },
        deciding ? `Asked for by ${r.username}, ${when(r.created_at)}.` : `Asked for ${when(r.created_at)}.`,
        decision(r) ? [" ", decision(r)] : null,
      ),
      r.state === "declined" && r.reason ? h("p", { class: "note" }, `Why: ${r.reason}`) : null,
      waitsNote(r, ctx.me.is_admin),
      progress,
      pick,
    ),
    actions,
  );
}

// Swaps a waiting series request's actions for the season it asks for, to change it.
function changingSeason(ctx, r, actions) {
  const before = [...actions.childNodes];
  const id = `season-change-${r.id}`;
  const season = h("input", { id, inputmode: "numeric", autocomplete: "off", class: "year", value: r.season ?? "" });
  const said = h("span", { class: "note", role: "status", id: `${id}-said` });
  const save = h("button", { type: "button" }, "Save season");
  const cancel = h("button", { type: "button", class: "quiet" }, "Cancel");
  const back = () => {
    actions.replaceChildren(...before);
    before.find((n) => n.tagName === "BUTTON")?.focus();
  };
  cancel.addEventListener("click", back);
  const go = async () => {
    const wanted = season.value.trim();
    if (wanted && !/^\d+$/.test(wanted)) {
      said.textContent = "Enter a season number, or leave it empty for the whole series.";
      season.setAttribute("aria-invalid", "true");
      season.setAttribute("aria-describedby", said.id);
      season.focus();
      return;
    }
    const chosen = wanted ? Number(wanted) : null;
    if (chosen === r.season) return back();
    save.disabled = cancel.disabled = true;
    try {
      await api(`/requests/${r.id}`, { method: "PUT", body: { season: chosen } });
      ctx.reload(`${r.title} now asks for ${chosen === null ? "the whole series" : seasonName(chosen).toLowerCase()}.`);
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
      save.disabled = cancel.disabled = false;
    }
  };
  save.addEventListener("click", go);
  season.addEventListener("keydown", (event) => {
    if (event.key === "Enter") go();
    if (event.key === "Escape") back();
  });
  actions.replaceChildren(h("label", { for: id, class: "question" }, "Season (empty for the whole series)"), season, save, cancel, said);
  season.focus();
  season.select();
}
