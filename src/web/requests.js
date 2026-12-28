// Requests: anyone signed in finds a movie, series, artist, album or song and asks for it, or
// asks for a book, audiobook or comic by its name, then follows their requests live; admins
// decide on everyone's, and set where approved ones go and whose requests go straight through.

import { field, form, group, sectioned } from "/web/forms.js";
import { SignedOut, announce, api, h, plural } from "/web/lib.js";
import { follow } from "/web/progress.js";
import { askedSaid } from "/web/approved-at-once.js";
import { decide, settings } from "/web/requests-admin.js";
import { imports } from "/web/requests-imports.js";
import { ALL_KINDS, BOOK_CHOICES, bookAsking } from "/web/book-asking.js";
import { KINDS, facts, picture, posterCredit, requestRow } from "/web/requests-row.js";
import { trendingSection } from "/web/trending.js";
import { askedBy, asking, elsewhere, isMusic, keptLooking, lookingUp, resultId, searchMusic } from "/web/music-search.js";

export { decide, settings } from "/web/requests-admin.js";
export { imports } from "/web/requests-imports.js";

const SECTIONS = [
  { key: "ask", name: "Ask for something", page: ask },
  { key: "mine", name: "Your requests", page: mine },
  { key: "imports", name: "Playlist imports", page: imports },
  { key: "decide", name: "To decide", admin: true, page: decide },
  { key: "settings", name: "Where they go", admin: true, page: settings },
];

export function requestsPage(section, ctx) {
  return sectioned({ title: "Requests", base: "#/requests", sections: SECTIONS }, section, ctx);
}

// What asking said, in words for the one who asked.
const outcome = (asked) => keptLooking(asked) ?? askedSaid(asked, "is on its way.");

// ---------- Ask for something ----------

async function ask(ctx) {
  const kind = field(
    "ask-kind",
    "What",
    h(
      "select",
      {},
      Object.entries(KINDS).map(([key, name]) => h("option", { value: key }, key === "artist" ? "Artist (everything they release)" : name)),
      BOOK_CHOICES.map(([key, name]) => h("option", { value: key }, name)),
    ),
  );
  // A link can say what's being looked for: `#/requests/ask?kind=book`.
  const wanted = new URLSearchParams(location.hash.split("?")[1]).get("kind");
  if ([...kind.input.options].some((o) => o.value === wanted)) kind.input.value = wanted;
  const q = field("ask-q", "Title", h("input", { type: "search", autocomplete: "off", maxlength: 200 }));
  const by = field("ask-by", "Artist (optional)", h("input", { autocomplete: "off", maxlength: 200 }), "Narrows the search to one artist.");
  const results = h("div", { class: "results", "aria-live": "polite" });
  const [byName, books] = [
    songByName(ctx),
    // Books, audiobooks, comics and manga have more to say than a title.
    bookAsking(ctx),
  ];

  const shape = () => {
    const k = kind.input.value;
    q.box.querySelector("label").textContent = k === "artist" ? "Name" : "Title";
    by.box.hidden = !(k === "album" || k === "song");
    byName.hidden = k !== "song";
    books.choose(k);
    search.hidden = !books.box.hidden;
  };
  // Counts searches: an answer to one that isn't the newest is dropped.
  let asks = 0;
  kind.input.addEventListener("change", () => {
    asks += 1;
    shape();
    results.replaceChildren();
  });

  const look = async () => {
    const words = q.input.value.trim();
    if (!words) {
      q.fail(kind.input.value === "artist" ? "Enter the artist's name." : "Enter a title to look for.");
      return null;
    }
    const params = new URLSearchParams({ kind: kind.input.value, q: words });
    if (!by.box.hidden && by.input.value.trim()) params.set("artist", by.input.value.trim());
    results.replaceChildren(h("p", { class: "status" }, "Looking…"));
    const mine = ++asks;
    try {
      const found = isMusic(kind.input.value) ? await searchMusic(params) : { results: await api(`/requests/search?${params}`) };
      return mine === asks && ctx.current() ? list(found, params) : null;
    } catch (err) {
      if (mine !== asks) return null;
      results.replaceChildren();
      throw err;
    }
  };
  // Lists what was found; what Deezer doesn't have can be looked for on MusicBrainz.
  const list = (found, params) => {
    const instead = elsewhere(found, async () => {
      const mine = ++asks;
      try {
        const theirs = await searchMusic(params, { musicbrainz: true });
        if (mine === asks && ctx.current()) announce(list(theirs, params) ?? "Nothing found on MusicBrainz.");
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        throw err;
      }
    });
    const rows = found.results;
    results.replaceChildren(
      rows.length
        ? h("ul", { class: "rows" }, rows.map((c) => candidateRow(ctx, c)))
        : h("p", { class: "status" }, "Nothing found. Try fewer words, or another spelling."),
      instead,
    );
    return rows.length ? `${plural(rows.length, "result", "results")}.` : null;
  };
  const search = form([q, by], "Search", look);
  shape();

  return [
    group(
      "Ask for something",
      h("p", { class: "note" }, "Find it, then ask for it. An admin decides, unless your requests go straight through; follow them under Your requests."),
      kind.box,
      search,
      results,
      books.box,
    ),
    // This week's trending titles, while discovery is on.
    trendingSection(ctx, { id: "ask-trending", className: "group trending" }),
    byName,
  ];
}

// One thing found, with a button to ask for it, or why there's no need. The search page uses it
// too, for titles not in the library.
export function candidateRow(ctx, c) {
  const result = h("span", { class: "note", role: "status" });
  const actions = h("div", { class: "row-actions" });
  const badges = [
    c.in_library ? h("span", { class: "badge" }, "In your library") : null,
    c.wanted && !c.in_library ? h("span", { class: "badge" }, "Wanted") : null,
  ];
  // Deezer's artists and albums are told by name alone, and another of the name can still be
  // asked for; the server says when it's the same one.
  const byName = c.deezer_id && c.kind !== "song";
  if (c.requested) actions.append(h("a", { class: "badge", href: "#/requests/mine" }, byName ? "You asked for one called this" : "You asked for this"));
  if (c.requested && !byName) {
    // Nothing more to ask for.
  } else if (c.in_library && (c.kind === "movie" || c.kind === "album" || c.kind === "song")) {
    // Nothing to ask for: it's here.
  } else {
    const id = `season-${c.kind}-${resultId(c)}`;
    const season =
      c.kind === "series"
        ? h("input", { id, inputmode: "numeric", autocomplete: "off", class: "year" })
        : null;
    const button = h("button", { type: "button" }, "Ask for it");
    button.addEventListener("click", async () => {
      const body = { kind: c.kind, ...askedBy(c) };
      const wanted = season?.value.trim();
      if (wanted) {
        if (!/^\d+$/.test(wanted)) {
          result.textContent = "Enter a season number, or leave it empty for the whole series.";
          season.setAttribute("aria-invalid", "true");
          season.focus();
          return;
        }
        body.season = Number(wanted);
      }
      season?.removeAttribute("aria-invalid");
      button.disabled = true;
      result.textContent = asking(c, "Asking…");
      try {
        const asked = await api("/requests", { method: "POST", body });
        result.textContent = outcome(asked);
        announce(outcome(asked));
        actions.replaceChildren(h("a", { class: "badge", href: "#/requests/mine" }, "See your requests"), result);
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        result.textContent = err.message;
        button.disabled = false;
      }
    });
    if (season) actions.append(h("label", { for: id }, "Season (empty for all)"), season);
    actions.append(button, result);
  }
  return h(
    "li",
    { class: "pictured" },
    picture(c),
    h(
      "div",
      {},
      h("strong", {}, c.title),
      " ",
      badges,
      facts(c),
      // "Album" again says nothing; "Live Album" does.
      c.detail && c.detail !== KINDS[c.kind] ? h("p", { class: "note" }, c.detail) : null,
      c.overview ? h("p", { class: "candidate-overview", title: c.overview }, c.overview) : null,
      posterCredit(c),
    ),
    actions,
  );
}

// A song MusicBrainz doesn't know, asked for by its title and artist.
function songByName(ctx) {
  const title = field("ask-song-title", "Song title", h("input", { autocomplete: "off", maxlength: 300 }));
  const artist = field("ask-song-artist", "Artist", h("input", { autocomplete: "off", maxlength: 300 }));
  const asking = form([title, artist], "Ask for the song", async () => {
    const body = { kind: "song", title: title.input.value.trim(), artist: artist.input.value.trim() };
    if (!body.title) title.fail("Enter the song's title.");
    if (!body.artist) artist.fail("Enter who it's by.");
    if (!body.title || !body.artist) return null;
    const asked = await api("/requests", { method: "POST", body });
    if (!ctx.current()) return null;
    announce(outcome(asked));
    return outcome(asked);
  });
  return group("Can't find the song?", h("p", { class: "note" }, "Ask for it by its title and who it's by."), asking);
}

// ---------- Your requests ----------

// Your requests by where they stand, in this order.
const STAGES = [
  ["coming", "On the way"],
  ["waiting", "Waiting for approval"],
  ["here", "In the library"],
  ["declined", "Declined"],
];

// Where a request stands: declined, waiting, or approved and either here or on its way. A series
// is here once every season it asks for is (specials aside, for the whole series).
function stage(r) {
  if (r.state === "declined") return "declined";
  if (r.state === "requested") return "waiting";
  if (r.seasons?.length) {
    const own = r.season === null ? r.seasons.filter((s) => s.season > 0) : r.seasons.filter((s) => s.season === r.season);
    return own.length && own.every((s) => s.step === "in_library") ? "here" : "coming";
  }
  return r.progress?.step === "in_library" ? "here" : "coming";
}

async function mine(ctx) {
  const first = await api(`/requests?limit=50&kinds=${ALL_KINDS}`);
  if (!ctx.current()) return [];
  // A heading and list for each stage, left out while it has nothing in it.
  const stages = new Map(
    STAGES.map(([key, name]) => {
      const list = h("ul", { class: "rows" });
      const box = h("section", { class: "request-stage", "aria-labelledby": `stage-${key}`, hidden: true }, h("h3", { id: `stage-${key}` }, name), list);
      return [key, { box, list }];
    }),
  );
  const empty = h(
    "p",
    { class: "status" },
    "You haven't asked for anything yet. ",
    h("a", { href: "#/requests/ask" }, "Ask for something"),
    ".",
  );
  const live = h("p", { class: "note", role: "status" }, "Updates live while this page is open.");
  let [asked, looked] = [first.items.length > 0, false];
  const looking = lookingUp(ctx, (any) => {
    looked = any;
    empty.hidden = asked || looked;
  });
  let previous = new Map();
  // Which "Other seasons" are open, kept across live redraws.
  const open = new Set();
  const draw = (items) => {
    const now = new Map(items.map((r) => [r.id, `${r.state}:${r.progress?.step ?? ""}`]));
    // Said aloud: a decision, and something arriving or failing.
    for (const r of items) {
      const before = previous.get(r.id);
      if (!before || before === now.get(r.id)) continue;
      const step = r.progress?.step;
      if (r.state === "declined") announce(`Your request for ${r.title} was declined`);
      else if (step === "in_library") announce(`${r.title} is in your library`);
      else if (step === "failed") announce(`${r.title} failed`);
      else if (before.startsWith("requested") && r.state === "approved") announce(`Your request for ${r.title} was approved`);
    }
    previous = now;
    // Other seasons are offered once per series, on its newest request (the list is newest
    // first).
    const offered = new Set();
    const rows = new Map(STAGES.map(([key]) => [key, []]));
    for (const r of items) {
      const others = r.kind === "series" && !offered.has(r.tmdb_id);
      if (others) offered.add(r.tmdb_id);
      rows.get(stage(r)).push(requestRow(ctx, r, { items, others, open }));
    }
    for (const [key, { box, list }] of stages) {
      list.replaceChildren(...rows.get(key));
      box.hidden = rows.get(key).length === 0;
    }
    asked = items.length > 0;
    empty.hidden = asked || looked;
  };
  draw(first.items);
  await looking.draw();
  if (!ctx.current()) return [];
  // One that's found becomes a request, which the stream tells of.
  const redraw = (items) => {
    draw(items);
    looking.draw().catch(() => {});
  };
  follow(ctx, `/api/v1/requests/events?kinds=${ALL_KINDS}`, "requests", redraw, live);
  return [group("Your requests", live, empty, looking.box, [...stages.values()].map((s) => s.box))];
}
