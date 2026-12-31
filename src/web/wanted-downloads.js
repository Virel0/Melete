// Downloads, for admins: what was grabbed and how far it has got, removing one (and maybe its
// torrent and files on the download server), searching again for a failed one or trying a failed torrent
// again, and testing the download server.

import { confirmInline, group, when } from "/web/forms.js";
import { SignedOut, announce, api, h, plural, seasonName, size } from "/web/lib.js";
import { searchResults } from "/web/wanted.js";
import { privateStreams, waitForVideos } from "/web/watch-only.js";
import { conversionQuality, playConverted, previewBuffer } from "/web/preview-buffer.js";
import { watchPieces } from "/web/preview-readiness.js";
import { checking, copyingBar } from "/web/progress.js";
import { bySong, standingOf, whereNote } from "/web/songs-here.js";

const STATES = {
  downloading: "Downloading",
  completed: "On the download server",
  transferring: "Copying",
  imported: "In the library",
  failed: "Failed",
};
// A Soulseek download waits in slskd's folder, not on the download server. A failed one
// another download made up for is no failure to act on.
const stateName = (d) => (d.superseded_by ? "Another try got it" : d.source === "soulseek" && d.state === "completed" ? "In slskd's folder" : STATES[d.state] ?? d.state);

// What a download was for, as the admin areas split them.
export const FOR_AREA = {
  movies: (d) => d.wanted_movie_id !== null,
  series: (d) => d.wanted_series_id !== null,
  music: (d) => d.wanted_album_id !== null || d.wanted_song_id !== null,
  books: (d) => d.wanted_book_id !== null || d.wanted_comic_id !== null,
};

// Which downloads can be removed: a torrent still downloading or waiting on the download server,
// or anything that failed. One being copied home or in the library can't be.
const removable = (d) => d.state === "failed" || (d.source !== "soulseek" && ["downloading", "completed"].includes(d.state));

export async function downloads(ctx) {
  // A Manage service may narrow it further (`ctx.downloadsOnly`): Series and Anime apart.
  const mine = (items) => items.filter(ctx.downloadsOnly ?? (ctx.kind ? FOR_AREA[ctx.kind] : () => true));
  const all = mine(await api("/downloads"));
  if (!ctx.current()) return [];
  // What the list's parts share. A row's question or search results outlast the list's
  // redraws every 10 seconds.
  const page = {
    ctx,
    mine,
    list: h("ul", { class: "rows" }),
    asking: new Map(),
    found: new Map(),
    current: all,
    preview: previewPanel(ctx),
    // Where the songs that came in are, by wanted song: read again as more come in.
    songs: new Map(),
    // Clearing every failed download at once, asked first.
    clearBox: h("div", { class: "form-actions" }),
  };
  page.streams = privateStreams(ctx, page.preview);
  clearFailed(page);
  await placeSongs(page, all);
  if (!ctx.current()) return [];
  draw(page, all);
  // While the page is open, the list follows Deluge's progress.
  const timer = setInterval(async () => {
    try {
      const items = mine(await api("/downloads"));
      await placeSongs(page, items);
      draw(page, items);
    } catch (err) {
      if (err instanceof SignedOut) {
        clearInterval(timer);
        ctx.signedOut();
      }
    }
  }, 10_000);
  ctx.onLeave(() => clearInterval(timer));

  return [
    page.streams?.panel,
    group("Downloads", h("p", { class: "note" }, "Newest first; updated every 10 seconds while this page is open. Torrents come through Deluge on the download server, Soulseek downloads through slskd."), all.length ? null : h("p", { class: "status" }, "Nothing grabbed yet."), page.clearBox, page.preview.closed, page.preview.panel, page.list),
    group("Download server", ...seedboxTest(ctx)),
  ];
}

// Asks for the downloads again and redraws the list.
async function refresh(page) {
  draw(page, page.mine(await api("/downloads")));
}

// Reads where the songs that came in are, while one of them isn't known to be in the library.
// The list still shows when that can't be read, only without where each is.
async function placeSongs(page, items) {
  const came = items.filter((d) => d.state === "imported" && d.wanted_song_id !== null);
  if (came.every((d) => page.songs.get(d.wanted_song_id)?.standing === "here")) return;
  try {
    page.songs = bySong(await api("/wanted/songs/arrived"));
  } catch (err) {
    if (err instanceof SignedOut) throw err;
  }
}

// Draws the list: each download, keeping a row's open question and search results.
function draw(page, items) {
  page.current = items;
  page.preview.refresh(items);
  page.list.replaceChildren(...items.map((d) => downloadRow(d, page.asking.get(d.id) ?? rowActions(page, d), page.found.get(d.id) ?? null, page.songs.get(d.wanted_song_id) ?? null)));
  page.clearBox.hidden = !items.some((d) => d.state === "failed");
}

// A row's buttons: Search again for a failed one, Try again for a failed torrent, and Remove
// for one that can be. A failure another download made up for has nothing left to fetch.
function rowActions(page, d) {
  const actions = h("div", { class: "row-actions" });
  if (d.preview) {
    actions.append(h("button", { type: "button", class: "quiet", onclick: () => page.preview.open(d),
      "aria-label": `Stream ${d.title} without importing` }, "Stream without importing"));
  }
  const needed = d.state === "failed" && !d.superseded_by;
  if (needed && (d.wanted_movie_id || (d.wanted_series_id && d.season !== null))) {
    const again = h("button", { type: "button", class: "quiet", "aria-label": `Search again for ${d.title}` }, "Search again");
    again.addEventListener("click", () => searchAgain(page, d, again));
    actions.append(again);
  }
  if (needed && d.source !== "soulseek") {
    const retry = h("button", { type: "button", class: "quiet", "aria-label": `Try ${d.title} again` }, "Try again");
    retry.addEventListener("click", () => tryAgain(page, d, retry));
    actions.append(retry);
  }
  // Held because of what's in it, or a book or comic whose files didn't fit: an admin brings it
  // home anyway, or refuses it (blocklisted, and searched for again). A comic's volumes already
  // placed go to the trash then, so that asks first.
  if (d.held) {
    const book = FOR_AREA.books(d);
    for (const [label, path, saying] of [
      ["Import anyway", "import-anyway", `Importing ${d.title} ${book ? "unchecked" : "whatever it holds"}`],
      book
        ? ["Wrong book", "wrong-book", `${d.title} blocklisted; searching for the book again`]
        : ["Block it", "wrong-book", `${d.title} blocklisted`],
    ]) {
      const button = h("button", { type: "button", class: "quiet", "aria-label": `${label}: ${d.title}` }, label);
      const trashes = book && path === "wrong-book" && d.placed > 0;
      button.addEventListener("click", () =>
        trashes
          ? confirmInline(actions, {
              question: `${d.placed === 1 ? "The volume it already placed goes" : `The ${d.placed} volumes it already placed go`} to the library's trash and ${d.placed === 1 ? "is" : "are"} deleted after 30 days; you can restore ${d.placed === 1 ? "it" : "them"} until then.`,
              confirm: d.placed === 1 ? "Trash it and search again" : "Trash them and search again",
              run: () => chooseHeld(page, d, button, path, saying),
            })
          : chooseHeld(page, d, button, path, saying),
      );
      actions.append(button);
    }
  }
  if (removable(d)) {
    const remove = h("button", { type: "button", class: "quiet", "aria-label": `Remove ${d.title}` }, "Remove");
    remove.addEventListener("click", () => askRemove(page, d, actions));
    actions.append(remove);
  }
  return actions;
}

// One download: its title, state, progress and facts, Melete's word on it, and any results of
// searching again.
function downloadRow(d, actions, found, song) {
  // A song that came in is only said to be in the library once it is.
  const placed = d.state === "imported" ? song : null;
  return h(
    "li",
    {},
    h(
      "div",
      {},
      h("span", { class: "path" }, d.title),
      " ",
      h("span", { class: d.superseded_by ? "badge" : `badge state-${placed && placed.standing !== "here" ? "completed" : d.state}` }, placed ? standingOf(placed).words : stateName(d)),
      d.source === "soulseek" ? [" ", h("span", { class: "badge" }, "Soulseek")] : null,
      checking(d)
        ? h("p", { class: "note" }, "Checking it's the right title by its running time.")
        : d.state === "transferring" && d.copied
        ? copyingBar(d.title, d.copied)
        : d.state === "downloading" || d.state === "transferring"
          ? h("p", {}, h("progress", { max: 100, value: d.progress, "aria-label": `${d.title}: ${Math.round(d.progress)}%` }), ` ${Math.round(d.progress)}%`)
          : null,
      h(
        "p",
        { class: "note" },
        [
          d.season !== null ? (d.episode !== null ? `${seasonName(d.season)}, episode ${d.episode}` : seasonName(d.season)) : null,
          d.size ? size(d.size) : null,
          `added ${when(d.added_at)}`,
          d.completed_at ? `finished ${when(d.completed_at)}` : null,
          d.import_position ? (d.import_position === 1 ? "next to import" : `number ${d.import_position} in line to import`) : null,
        ]
          .filter(Boolean)
          .join(", ") + ".",
      ),
      d.superseded_by
        ? h("p", { class: "note" }, `Another download brought it into the library.${d.message ? ` This one failed: ${d.message}` : ""}`)
        : d.message && !(placed && d.message === "in the library")
          ? h("p", { class: d.state === "failed" ? "error" : "note" }, d.message)
          : null,
      placed ? whereNote(placed) : null,
      d.state === "imported" && d.audio_cue
        ? h("p", { class: "note" }, h("strong", {}, "Listen to check. "), d.audio_cue, ". Only short samples of the first audio track were checked.")
        : null,
      found,
    ),
    actions,
  );
}

// Removing asks first, in the row: what happens, and whether Deluge drops the torrent too.
function askRemove(page, d, actions) {
  const { ctx, asking } = page;
  const id = `from-deluge-${d.id}`;
  const deluge = d.source !== "soulseek" && d.state !== "failed";
  const box = h("input", { type: "checkbox", id, checked: deluge });
  const blockId = `blocklist-${d.id}`;
  const blockBox = h("input", { type: "checkbox", id: blockId });
  // Deleting its files on the download server: Deluge's own remove-with-data, never the library.
  const dataId = `delete-data-${d.id}`;
  const dataBox = h("input", { type: "checkbox", id: dataId });
  const go = h("button", { type: "button", class: "danger" }, "Remove download");
  const keep = h("button", { type: "button", class: "quiet" }, "Keep it");
  const close = () => {
    asking.delete(d.id);
    draw(page, page.current);
  };
  keep.addEventListener("click", close);
  go.addEventListener("click", async () => {
    go.disabled = keep.disabled = true;
    try {
      if (blockBox.checked) await api("/blocklist", { method: "POST", body: { download_id: d.id } });
      const how = dataBox.checked ? "?delete_data=true" : box.checked ? "?from_deluge=true" : "";
      await api(`/downloads/${d.id}${how}`, { method: "DELETE" });
      asking.delete(d.id);
      announce(`Removed ${d.title}${dataBox.checked ? " and deleted its files on the download server" : ""}${blockBox.checked ? "; it's blocklisted" : ""}`);
      await refresh(page);
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
      said.classList.add("error");
      go.disabled = keep.disabled = false;
    }
  });
  const stays = `Nothing in a library changes but Melete's own unfinished copy, if one was started, and ${d.wanted_movie_id || d.wanted_series_id || d.wanted_album_id || d.wanted_song_id ? "what it was for stays wanted, so it's looked for again" : "nothing else is affected"}.`;
  // A torrent Melete added and left in Deluge goes, with its files, once it has seeded.
  const left = () => (d.source !== "soulseek" && !box.checked ? " Left in Deluge, a torrent Melete added goes, with its files, once it has seeded." : "");
  const said = h("span", { class: "question" }, `Remove it from this list? ${stays}${left()}`);
  const keepsData = "Also remove the torrent from Deluge (what it downloaded stays on the download server)";
  const delugeLabel = h("label", { for: id }, keepsData);
  dataBox.addEventListener("change", () => {
    // Deleting the files takes the torrent out of Deluge with them.
    if (dataBox.checked) box.checked = true;
    box.disabled = dataBox.checked;
    said.textContent = dataBox.checked
      ? `Remove ${d.title} and delete its files on the download server? They're deleted for good. ${stays}`
      : `Remove it from this list? ${stays}${left()}`;
    go.textContent = dataBox.checked ? "Remove and delete files" : "Remove download";
    delugeLabel.textContent = dataBox.checked ? "Also remove the torrent from Deluge" : keepsData;
  });
  box.addEventListener("change", () => {
    if (!dataBox.checked) said.textContent = `Remove it from this list? ${stays}${left()}`;
  });
  // A Soulseek download has no torrent nor files on the download server to remove.
  const seedbox =
    d.source === "soulseek"
      ? []
      : [
          h("div", { class: "check" }, box, delugeLabel),
          h("div", { class: "check" }, dataBox, h("label", { for: dataId }, "Also delete its files on the download server, for good")),
        ];
  actions.replaceChildren(
    said,
    ...seedbox,
    h("div", { class: "check" }, blockBox, h("label", { for: blockId }, "Blocklist this release, so it's never grabbed again")),
    go,
    keep,
  );
  asking.set(d.id, actions);
  keep.focus();
}

// Searching again for what a failed download was for, with the results in its row.
async function searchAgain(page, d, button) {
  const { ctx, found } = page;
  const kind = d.wanted_movie_id ? "movies" : "series";
  const wantedId = d.wanted_movie_id ?? d.wanted_series_id;
  const body = d.wanted_series_id ? { season: d.season, episode: d.episode } : undefined;
  button.disabled = true;
  found.set(d.id, h("p", { class: "status" }, "Asking the indexers…"));
  draw(page, page.current);
  try {
    const search = await api(`/wanted/${kind}/${wantedId}/search`, { method: "POST", body });
    found.set(d.id, searchResults(search, { ...ctx, refreshStreams: page.streams?.show }));
  } catch (err) {
    if (err instanceof SignedOut) return ctx.signedOut();
    found.set(d.id, h("p", { class: "error" }, err.message));
  }
  draw(page, page.current);
}

// Trying a failed torrent again: it's copied home from the download server once more, without
// downloading it again. Why not, when it can't be, goes in its row.
async function tryAgain(page, d, button) {
  const { ctx, found } = page;
  button.disabled = true;
  try {
    await api(`/downloads/${d.id}/retry`, { method: "POST" });
    found.delete(d.id);
    announce(`Trying ${d.title} again`);
    await refresh(page);
  } catch (err) {
    if (err instanceof SignedOut) return ctx.signedOut();
    found.set(d.id, h("p", { class: "error" }, err.message));
    draw(page, page.current);
  }
}

// An admin's choice for a held book download. Why not, when it can't be, goes in its row.
async function chooseHeld(page, d, button, path, saying) {
  const { ctx, found } = page;
  button.disabled = true;
  try {
    await api(`/downloads/${d.id}/${path}`, { method: "POST" });
    found.delete(d.id);
    announce(saying);
    await refresh(page);
  } catch (err) {
    if (err instanceof SignedOut) return ctx.signedOut();
    found.set(d.id, h("p", { class: "error" }, err.message));
    draw(page, page.current);
  }
}

// Clear failed (N), which asks first; hidden while nothing has failed.
function clearFailed(page) {
  const { ctx, clearBox } = page;
  const failed = page.current.filter((d) => d.state === "failed").length;
  const clear = h("button", { type: "button", class: "quiet" }, `Clear failed (${failed})`);
  clear.addEventListener("click", () =>
    confirmInline(clearBox, {
      question: `Remove ${plural(failed, "failed download", "failed downloads")} from the list? What they were for stays wanted; any unfinished copies Melete started are deleted.`,
      confirm: "Clear failed",
      keep: "Keep them",
      run: async () => {
        const r = await api(`/downloads/clear-failed${ctx.kind ? `?for=${ctx.kind}` : ""}`, { method: "POST" });
        announce(`Removed ${plural(r.removed, "failed download", "failed downloads")}`);
        clearBox.replaceChildren(h("p", { class: "form-result", role: "status" }, `Removed ${plural(r.removed, "failed download", "failed downloads")}.`));
        await refresh(page);
      },
    }),
  );
  clearBox.replaceChildren(clear);
}

// Testing the download server connection: the button, and where the answer goes.
function seedboxTest(ctx) {
  const testResult = h("div", { role: "status" });
  const test = h("button", { type: "button", class: "quiet" }, "Test the download server connection");
  test.addEventListener("click", async () => {
    test.disabled = true;
    testResult.replaceChildren(h("p", { class: "status" }, "Connecting…"));
    try {
      const t = await api("/seedbox/test", { method: "POST" });
      testResult.replaceChildren(
        h("p", {}, `Connected; the host key matched (${t.host_key}). ${t.folder} has ${plural(t.entries, "entry", "entries")}.`),
        h(
          "ul",
          { class: "rows" },
          t.completed.map((c) =>
            h("li", {}, h("div", {}, h("span", { class: "path" }, c.deluge_path), h("p", { class: c.found ? "note" : "error" }, c.sftp_path ? `${c.sftp_path}: ${c.found ? "found" : "not found"}` : "Outside the folder for finished torrents."))),
          ),
        ),
      );
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      testResult.replaceChildren(h("p", { class: "error" }, err.message));
    } finally {
      test.disabled = false;
    }
  });
  return [h("p", { class: "note" }, "Connects over SFTP only if the download server shows the pinned host key, then checks the folders downloads are copied from."), h("div", { class: "form-actions" }, test), testResult];
}

// Keep the player outside the rows which refresh every ten seconds. The server
// decides which rows are eligible, then resolves the files only on request.
export function previewPanel(ctx) {
  const panel = h("div", { class: "download-preview", hidden: true, tabindex: "-1" });
  // Says why a preview closed on its own. Outside the panel, which closes with it.
  const closed = h("p", { class: "note", role: "status" });
  let active;
  function releasePlayer() {
    const video = active.video;
    active.video = null;
    if (video) {
      video.pause();
      video.removeAttribute("src");
      video.load();
    }
    panel.replaceChildren();
    panel.hidden = true;
  }
  function stop() {
    if (!active) return;
    active.request.abort();
    releasePlayer();
    closed.replaceChildren();
    active = null;
  }
  async function open(row, stream = false) {
    stop();
    closed.textContent = "";
    const request = new AbortController();
    const current = () => !request.signal.aborted && ctx.current();
    active = { id: row.id, request, latest: row };
    const status = h("p", { role: "status" }, "Looking for videos…");
    const choices = h("div", { class: "form-actions" });
    const close = h("button", { type: "button", class: "quiet", onclick: stop }, "Close preview");
    active.stream = stream;
    panel.replaceChildren(close, status, choices);
    panel.hidden = false;
    panel.focus();
    try {
      let result = stream
        ? await api(`/streams/${row.id}`, { signal: request.signal })
        : await api(`/downloads/${row.id}/preview`, { method: "POST", signal: request.signal });
      if (!current()) return;
      if (stream && Array.isArray(result.items) && !result.items.length) {
        result = await waitForVideos(row.id, request.signal, current, status);
        if (!current()) return;
        if (!result) { status.textContent = "No video listed yet. Try Choose video again later."; return; }
      }
      const files = result.items.filter((file) => /^grab\.[0-9a-f]{32}$/.test(file.id));
      if (!files.length) throw new Error();
      const downloading = stream || row.state === "downloading";
      status.textContent = stream
        ? "Choose a video. Missing pieces can interrupt playback. Closing this preview leaves the stream open."
        : downloading
          ? "Still downloading. Melete verifies each piece before playback. Missing pieces can interrupt the stream. Scheduled imports still run."
          : "Choose a video to play directly in this browser. Scheduled imports still run.";
      const paused = h("input", { type: "checkbox" });
      paused.checked = downloading;
      const option = h("label", { class: "check" }, paused, "Open paused to check buffering before playing");
      panel.replaceChildren(close, status, option, choices);
      const quality = conversionQuality(result, files);
      if (quality.control) panel.replaceChildren(close, status, option, quality.control, choices);
      for (const file of files) {
        const play = async (convert = false) => {
          if (!current() || active.video) return;
          panel.hidden = false;
          panel.replaceChildren(close, status, choices);
          choices.replaceChildren();
          status.textContent = file.title;
          const video = h("video", { controls: true, playsinline: true, preload: "none", "aria-label": file.title });
          active.video = video;
          const path = `/watch/${file.id}`;
          const revoke = code => {
            if (!current()) return;
            stop();
            if (code === 401) return ctx.signedOut();
            closed.textContent = "The preview closed because this download is no longer available to stream.";
            announce("This preview is no longer available.");
          };
          if (convert) {
            panel.append(video);
            video.focus();
            return playConverted({
              video, source: `/api/v1${path}?convert=main${quality.suffix()}`,
              autoHeight: quality.autoHeight?.(), revoke, paused: paused.checked, signal: request.signal, current,
              releasePlayer, stop, closed, original: () => play(),
            });
          }
          const buffer = previewBuffer(ctx, video, path, request.signal, revoke, downloading, file.mime, stream);
          active.observe = buffer.observeDownload;
          active.observe(active.latest);
          if (stream) panel.append(watchPieces(video, path, request.signal, current, buffer.observePiece));
          video.src = `/api/v1${path}`;
          panel.append(buffer.readiness, buffer.panel, video);
          video.focus();
          // Some browsers still require a press on the player's own controls.
          if (!paused.checked) video.play().catch(() => {});
        };
        choices.append(h("button", { type: "button", class: "quiet", onclick: () => play() }, file.title));
        if (result.hls === true && file.mime === "video/mp4") {
          choices.append(h("button", { type: "button", class: "quiet", onclick: () => play(true),
            "aria-label": `Try H.264 conversion for ${file.title}` }, "Try H.264 conversion"));
        }
      }
    } catch (err) {
      if (!current()) return;
      if (err instanceof SignedOut) {
        stop();
        return ctx.signedOut();
      }
      status.textContent = "No video is available to stream right now.";
    }
  }
  const refresh = (items) => {
    if (!active) return;
    const row = items.find((row) => row.id === active.id);
    if (row?.preview) {
      active.latest = row;
      active.observe?.(row);
      return;
    }
    stop();
    closed.textContent = row?.state === "imported"
      ? "The preview closed because this download is now in your library. Play it from there."
      : "The preview closed because this download is no longer available to stream.";
  };
  ctx.onLeave(stop);
  return {
    panel, closed, open,
    refresh(items) { if (!active?.stream) refresh(items); },
    openStream: (item) => open(item, true),
    endStream(id) { if (active?.stream && active.id === id) stop(); },
    refreshStreams(items) {
      if (active?.stream && !items.some(item => item.id === active.id)) stop();
    },
  };
}
