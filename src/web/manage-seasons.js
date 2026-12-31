// A series' seasons on its Manage page, each with its own monitoring, how much of it is here,
// Search and Search and choose; opened, its episodes, each with its monitoring, air date,
// state, size, and its own Search and Search and choose. Episodes are TMDB's list joined with
// the files on disk, so they're listed once something of the series is in the library. An anime
// episode without styled subtitles says so, with a search that turns down its copy's group, and
// with Find styled subtitles, which fetches only the subtitles from the feed an admin set (per
// episode, or for the whole series), kept beside the video in Melete and removable.

import { confirmInline, field, form } from "/web/forms.js";
import { SignedOut, airDate, announce, api, append, h, seasonNamer, size } from "/web/lib.js";
import { emptyState, failed, placeholders, stateLabel } from "/web/page-parts.js";
import { fileRows, monitorSwitch } from "/web/manage-parts.js";
import { searchAndChoose, searchAndGrab } from "/web/manage-search.js";
import { hasOrder, seasonCount } from "/web/season-count.js";
import { searchMissing } from "/web/wanted-missing.js";

export function seasonsPart(v) {
  const wanted = new Map((v.wanted?.seasons ?? []).map((s) => [s.season, s.monitored]));
  const here = new Map((v.folder?.seasons ?? []).map((s) => [s.season, s]));
  const numbers = [...new Set([...wanted.keys(), ...here.keys()])].sort((a, b) => (a === 0) - (b === 0) || a - b);
  const sections = numbers.map((n) => season(v, n, wanted.get(n) ?? false, here.get(n)));
  return [
    h("h2", { class: "part" }, "Seasons"),
    showMissing(v),
    showUpgrades(v),
    styledPart(v),
    sections.length
      ? sections
      : emptyState(v.t.wanted ? "No seasons are known for it yet. They're listed once TMDB's list or a file of it is here." : "No seasons on disk.", null),
    v.folder ? null : h("p", { class: "note" }, "Episodes are listed once something of it is in the library."),
  ];
}

const now = () => new Date().toISOString().slice(0, 10);

// "Search all missing" for this series alone, once the series area's latest run is known: it
// follows that run when it's this series'.
function showMissing(v) {
  if (!v.t.wanted) return null;
  const spot = h("div", {});
  api("/missing-searches")
    .then((runs) => {
      const latest = runs.find((r) => r.area === "series" && r.wanted_series_id === v.t.wanted_id) ?? null;
      spot.replaceChildren(searchMissing(v.ctx, "series", latest, { id: v.t.wanted_id, title: v.t.title }));
    })
    .catch((err) => {
      if (err instanceof SignedOut) return v.ctx.signedOut();
      spot.replaceChildren(h("p", { class: "error" }, `Couldn't load Search all missing: ${err.message}`));
    });
  return spot;
}

// "Search for upgrades": the show's own audio choice (a language used over its profile's, and
// the lowest resolution a release in it may replace a file without it at), saved, then a run
// for what of it is below its cutoff. Opened under its button; Cancel puts focus back on it.
const LOWEST = [2160, 1080, 720, 576, 480];
function showUpgrades(v) {
  if (!v.t.wanted) return null;
  const spot = h("div", {});
  const open = h("button", { type: "button", class: "quiet", "aria-expanded": "false" }, "Search for upgrades…");
  const room = h("div", {});
  const close = () => {
    room.replaceChildren();
    open.setAttribute("aria-expanded", "false");
    open.focus();
  };
  open.addEventListener("click", () => {
    if (room.firstChild) return close();
    open.setAttribute("aria-expanded", "true");
    const now = v.t.audio_language ?? null;
    const name = `audio-${v.t.wanted_id}`;
    const option = (value, label, hint) => {
      const id = `${name}-${value ?? "profile"}`;
      const input = h("input", { type: "radio", name, id, value: value ?? "", checked: (now !== null) === (value !== null), "aria-describedby": `${id}-hint` });
      return h("div", { class: "check" }, input, h("label", { for: id }, label, h("span", { class: "hint", id: `${id}-hint` }, ` · ${hint}`)));
    };
    const keep = option(null, "Keep the profile's choice", "its profile's audio language, as before");
    const kinds = {
      box: h("fieldset", { class: "choices" }, h("legend", {}, `Audio for ${v.t.title}`), keep, option("own", "This language", "used over the profile's: a file without it is replaced, within the limit below")),
      clear() {},
    };
    const language = field(`${name}-code`, "Language code", h("input", { type: "text", value: now ?? "", autocomplete: "off", spellcheck: "false", size: "6" }), "Such as en or ja. A file is replaced for it only when every one of its audio tracks names its language.");
    const lowest = field(
      `${name}-lowest`,
      "Lowest quality to accept for the dub",
      h("select", {}, h("option", { value: "" }, "One step below what's on disk"), LOWEST.map((r) => h("option", { value: String(r), selected: v.t.lowest_resolution === r }, `${r}p`))),
      "One step below means a 2160p file may be replaced by a 1080p release in the language, not a 720p one.",
    );
    const save = form([kinds, language, lowest], "Save and search", async () => {
      const own = kinds.box.querySelector("input:checked")?.value === "own";
      const code = language.input.value.trim();
      if (own && !code) return language.fail("Give a language code, such as en.");
      const body = { audio: own ? code : null, lowest: own && lowest.input.value ? Number(lowest.input.value) : null };
      const run = await api(`/wanted/series/${v.t.wanted_id}/upgrade-search`, { method: "POST", body });
      v.t.audio_language = body.audio;
      v.t.lowest_resolution = body.lowest;
      announce(`Searching for upgrades of ${v.t.title}`);
      spot.replaceChildren(searchMissing(v.ctx, "series", run, { id: v.t.wanted_id, title: v.t.title }));
      close();
      return "Saved.";
    });
    const cancel = h("button", { type: "button", class: "quiet", onclick: close }, "Cancel");
    room.replaceChildren(save, cancel);
    room.addEventListener("keydown", (e) => e.key === "Escape" && close());
    keep.querySelector("input").focus();
  });
  return h("div", { class: "row-actions" }, spot, open, room);
}

// ---------- Styled subtitles fetched for anime episodes without them ----------

const STYLED_SETTING = "Enter a styled subtitles feed address under Settings → Outside services to look for them.";

// A line for the whole series: how many episodes have no styled subtitles, and Find for all.
function styledPart(v) {
  if (!v.styled || !v.folder) return null;
  const missing = (v.unstyled ?? []).length;
  if (!missing && !v.styled.fetched.length) return null;
  const said = h("p", { class: "form-result", role: "status" });
  const words = missing
    ? `${missing === 1 ? "1 episode has" : `${missing} episodes have`} no styled subtitles.`
    : "Every episode has styled subtitles.";
  const fetched = v.styled.fetched.length ? ` ${v.styled.fetched.length} fetched.` : "";
  let find = null;
  if (missing && v.styled.feed) {
    find = h("button", { type: "button", class: "quiet" }, missing === 1 ? "Find styled subtitles" : `Find styled subtitles for ${missing} episodes`);
    find.addEventListener("click", async () => {
      find.disabled = true;
      try {
        await api(`/series/${v.folder.id}/styled-subtitles`, { method: "POST" });
        said.textContent = "Looking, one episode at a time. Each episode says what was found.";
        watchStyled(v, (v.unstyled ?? []).map((u) => u.file_id));
      } catch (err) {
        if (err instanceof SignedOut) return v.ctx.signedOut();
        said.textContent = err.message;
        find.disabled = false;
      }
    });
  }
  return h(
    "div",
    { class: "styled-subtitles" },
    h("p", { class: "note" }, words + fetched, " Only the subtitles are fetched; the video isn't touched.", v.styled.feed || !missing ? "" : ` ${STYLED_SETTING}`),
    find ? h("div", { class: "row-actions" }, find) : null,
    said,
  );
}

// What an episode's row says about its styled subtitles, kept up to date in `box`.
function styledNote(v, fileId, unstyled, episode) {
  const row = { fileId, unstyled, episode, box: h("div", { class: "styled-note" }) };
  (v.styledBoxes ??= new Map()).set(fileId, row);
  renderStyled(v, row);
  return row.box;
}

function renderStyled(v, row) {
  const { fileId, unstyled, episode, box } = row;
  const fetched = v.styled?.fetched.find((f) => f.file_id === fileId);
  const asked = v.styled?.asks.find((a) => a.file_id === fileId);
  if (fetched) {
    const actions = h("span", { class: "row-actions" });
    const remove = h("button", { type: "button", class: "quiet", "aria-label": `Remove the styled subtitles fetched for episode ${episode}` }, "Remove");
    remove.addEventListener("click", () =>
      confirmInline(actions, {
        question: "Remove the fetched styled subtitles?",
        confirm: "Remove",
        run: async () => {
          await api(`/files/${fileId}/styled-subtitles`, { method: "DELETE" });
          v.styled.fetched = v.styled.fetched.filter((f) => f.file_id !== fileId);
          announce("Removed. The episode has no styled subtitles again.");
          row.unstyled = true;
          renderStyled(v, row);
        },
      }),
    );
    actions.append(remove);
    box.replaceChildren(h("span", { class: "note episode-note", title: fetched.release }, `Styled subtitles fetched from ${fetched.from}`), actions);
    return;
  }
  if (!unstyled) return box.replaceChildren();
  const parts = [h("span", { class: "note episode-note" }, "No styled subtitles")];
  if (asked?.state === "waiting") parts.push(h("span", { class: "note episode-note", role: "status" }, "Looking for them…"));
  else if (asked && asked.state !== "kept") parts.push(h("span", { class: "note episode-note", role: "status" }, `Not fetched: ${asked.reason}`));
  if (v.styled?.feed && asked?.state !== "waiting") {
    const find = h("button", { type: "button", class: "quiet", "aria-label": `Find styled subtitles for episode ${episode}` }, "Find styled subtitles");
    find.addEventListener("click", async () => {
      find.disabled = true;
      try {
        await api(`/files/${fileId}/styled-subtitles`, { method: "POST" });
        watchStyled(v, [fileId]);
      } catch (err) {
        if (err instanceof SignedOut) return v.ctx.signedOut();
        find.disabled = false;
        box.append(h("span", { class: "error" }, err.message));
      }
    });
    parts.push(find);
  }
  box.replaceChildren(...parts);
}

// Follows the asks for `files` until none is waiting, redrawing their rows as they're answered.
async function watchStyled(v, files) {
  for (let tries = 0; tries < 400 && v.ctx.current(); tries++) {
    try {
      v.styled = await api(`/series/${v.folder.id}/styled-subtitles`);
    } catch (err) {
      if (err instanceof SignedOut) return v.ctx.signedOut();
      return;
    }
    for (const id of files) {
      const row = v.styledBoxes?.get(id);
      if (row) renderStyled(v, row);
    }
    if (!v.styled.asks.some((a) => files.includes(a.file_id) && a.state === "waiting")) return;
    await new Promise((done) => setTimeout(done, 3000));
  }
}

function season(v, n, monitored, here) {
  const { t, ctx } = v;
  const name = seasonNamer(v.folder)(n);
  const said = h("p", { class: "form-result", role: "status" });
  const results = h("div", {});
  const episodes = h("div", { class: "episodes-box", hidden: true });
  const switchOn = t.wanted
    ? monitorSwitch({
        ctx,
        label: `Monitor ${name}`,
        on: monitored,
        said,
        change: (on) => api(`/wanted/series/${t.wanted_id}/seasons/${n}`, { method: "PUT", body: { monitored: on } }),
      })
    : null;
  const { words: count, state } = seasonCount(here, hasOrder(v.folder));
  const mark = !monitored && t.wanted ? "off" : state;
  const ask = { path: `/wanted/series/${t.wanted_id}/search`, body: { season: n }, label: `${t.title}, ${name}` };
  const buttons = [];
  if (t.wanted) {
    const search = h("button", { type: "button", class: "quiet" }, "Search");
    search.addEventListener("click", async () => {
      search.disabled = true;
      await searchAndGrab(ctx, ask, said);
      search.disabled = false;
    });
    buttons.push(search, h("button", { type: "button", class: "quiet", onclick: () => searchAndChoose(ctx, ask, results) }, "Search and choose"));
  }
  if (v.folder && here) {
    const open = h("button", { type: "button", class: "quiet", "aria-expanded": "false" }, "Episodes");
    open.addEventListener("click", () => {
      const opening = episodes.hidden;
      episodes.hidden = !opening;
      open.setAttribute("aria-expanded", String(opening));
      if (opening && !episodes.dataset.loaded) loadEpisodes(v, n, episodes);
    });
    buttons.push(open);
  }
  return h(
    "section",
    { class: "season", "aria-label": name },
    h(
      "header",
      {},
      switchOn,
      h("h3", {}, name),
      stateLabel(mark, !monitored && t.wanted ? `Not monitored · ${count}` : count),
      h("div", { class: "row-actions" }, buttons),
    ),
    said,
    results,
    episodes,
  );
}

async function loadEpisodes(v, n, box) {
  box.dataset.loaded = "1";
  box.replaceChildren(placeholders("episodes", { kind: "rows", count: 4 }));
  try {
    const detail = await api(`/series/${v.folder.id}/seasons/${n}`);
    if (!v.ctx.current()) return;
    box.replaceChildren();
    append(box, episodeTable(v, n, detail.episodes));
  } catch (err) {
    if (err instanceof SignedOut) return v.ctx.signedOut();
    delete box.dataset.loaded;
    box.replaceChildren(failed("the episodes", err, () => loadEpisodes(v, n, box)));
  }
}

// An episode's state: on disk, on its way, not out yet, not monitored, or missing.
function episodeState(v, n, e, monitored) {
  const size_ = e.files.reduce((sum, f) => sum + f.size, 0);
  if (e.files.length) return ["have", "In the library", size_];
  const coming = v.downloads.some((d) => d.state !== "failed" && (d.season === null || (d.season === n && (d.episode === null || d.episode === e.episode))));
  if (coming) return ["coming", "On its way", 0];
  if (!e.air_date || e.air_date > now()) return ["notyet", e.air_date ? `Airs ${airDate(e.air_date)}` : "Not aired", 0];
  if (!monitored) return ["off", "Not monitored", 0];
  return ["missing", "Missing", 0];
}

// The file of an episode without styled subtitles, or with some fetched; none otherwise.
function unstyledOrFetched(v, e, unstyled) {
  if (unstyled) return unstyled.file_id;
  const ids = new Set(e.files.map((f) => f.id));
  return v.styled?.fetched.find((f) => ids.has(f.file_id))?.file_id ?? null;
}

function episodeTable(v, n, list) {
  const { t, ctx } = v;
  if (!list.length) return h("p", { class: "status" }, "TMDB lists no episodes for it, and none are on disk.");
  const seasonOn = (v.wanted?.seasons ?? []).find((s) => s.season === n)?.monitored ?? false;
  const left = new Set((v.wanted?.unmonitored_episodes ?? []).filter((x) => x.season === n).map((x) => x.episode));
  const plain = new Map((v.unstyled ?? []).filter((u) => u.season === n).map((u) => [u.episode, u]));
  const results = h("div", {});
  const cell = (label, content, cls) => h("td", { "data-label": label, class: cls }, content);
  const rows = list.map((e) => {
    const monitored = seasonOn && !left.has(e.episode);
    const [mark, words, bytes] = episodeState(v, n, e, monitored);
    const label = `Episode ${e.episode}${e.name ? `: ${e.name}` : ""}`;
    const ask = { path: `/wanted/series/${t.wanted_id}/search`, body: { season: n, episode: e.episode }, label: `${t.title}, ${seasonNamer(v.folder)(n)}, episode ${e.episode}` };
    const said = h("span", { class: "note", role: "status" });
    const unstyled = plain.get(e.episode);
    // Another release than the copy's group's, chosen by hand: a name can't tell whether it has them.
    const withSubtitles = t.wanted && unstyled?.group
      ? h("button", { type: "button", class: "quiet", "aria-label": `Find a release with subtitles for episode ${e.episode}, not by ${unstyled.group}`, onclick: () => searchAndChoose(ctx, { ...ask, body: { ...ask.body, avoid_group: unstyled.group }, label: `${ask.label}, not by ${unstyled.group}` }, results) }, "Find a release with subtitles")
      : null;
    const actions = t.wanted
      ? [
          h("button", { type: "button", class: "quiet", "aria-label": `Search for episode ${e.episode}`, onclick: () => searchAndGrab(ctx, ask, said) }, "Search"),
          h("button", { type: "button", class: "quiet", "aria-label": `Search and choose for episode ${e.episode}`, onclick: () => searchAndChoose(ctx, ask, results) }, "Choose"),
          withSubtitles,
          said,
        ]
      : null;
    return h(
      "tr",
      {},
      t.wanted
        ? h("td", { class: "tick" }, monitorSwitch({ ctx, label: `Monitor ${label}`, on: monitored, said, change: (on) => api(`/wanted/series/${t.wanted_id}/seasons/${n}/episodes/${e.episode}`, { method: "PUT", body: { monitored: on } }) }))
        : null,
      h("th", { scope: "row" }, `${e.episode}. ${e.name ?? "Untitled"}`),
      cell("Aired", e.air_date ? airDate(e.air_date) : "—"),
      // One element per cell: on a phone each cell's content takes a place in the row's grid.
      cell("State", unstyledOrFetched(v, e, unstyled) ? h("div", {}, stateLabel(mark, words), styledNote(v, unstyledOrFetched(v, e, unstyled), Boolean(unstyled), e.episode)) : stateLabel(mark, words)),
      cell("Size", bytes ? size(bytes) : "—", "r"),
      cell("Search", actions ? h("div", { class: "row-actions" }, actions) : "—"),
    );
  });
  const files = list.flatMap((e) => e.files);
  const filesBox = h("div", {});
  const showFiles = files.length ? h("button", { type: "button", class: "quiet" }, `Files (${files.length})`) : null;
  showFiles?.addEventListener("click", async () => {
    showFiles.disabled = true;
    filesBox.replaceChildren(await fileRows(files));
    showFiles.hidden = true;
  });
  return [
    h(
      "div",
      { class: "table-wrap stacks" },
      h(
        "table",
        { class: "data episodes-table" },
        h("caption", { class: "visually-hidden" }, `${seasonNamer(v.folder)(n)}'s episodes`),
        h("thead", {}, h("tr", {}, [t.wanted ? "Monitored" : null, "Episode", "Aired", "State", "Size", "Search"].filter(Boolean).map((c) => h("th", { scope: "col", class: c === "Size" ? "r" : null }, c)))),
        h("tbody", {}, rows),
      ),
    ),
    results,
    showFiles,
    filesBox,
  ];
}
