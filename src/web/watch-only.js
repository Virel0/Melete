// Watch-only starts never use Grab. A session belongs to the current login,
// so keep its id in memory and link only to the Queue, never to a ticket.
import { confirmInline, group } from "/web/forms.js";
import { SignedOut, api, h } from "/web/lib.js";

const ticket = (id) => typeof id === "string" && /^[0-9a-f]{32}$/.test(id);

const cleanupTerms = "After you end access or 30 minutes without video requests, Melete can delete the entire torrent and its files from Deluge. This requires a complete download and satisfied seeding rules within six hours of starting. Check Deluge for anything left behind.";

// Both result views share one capability check per displayed search.
export function streamActions(ctx, search) {
  const area = search.wanted_movie_id ? "movies" : search.wanted_series_id ? (ctx.service?.key === "anime" ? "anime" : "series") : null;
  const hints = Number.isSafeInteger(search.id) && search.id > 0;
  const endpoint = hints ? `/streams?candidates=${search.id}` : "/streams";
  let capability, generation = 0;
  const labels = [];
  function refresh() {
    const run = ++generation;
    return api(endpoint).then(data => {
      if (!ctx.current() || run !== generation || data.enabled !== true) return null;
      const ids = new Set(hints && Array.isArray(data.candidates) ? data.candidates : []);
      for (const update of labels) update(ids);
      return { cleanup: data.cleanup === true };
    }).catch(err => {
      if (ctx.current() && err instanceof SignedOut) ctx.signedOut();
      return null;
    });
  }
  return (release) => {
    if (!area || release.source !== "torrent" || !release.accepted || release.blocklisted || !Number.isSafeInteger(release.id)) return null;
    const button = h("button", {
      type: "button", class: "quiet", hidden: true,
      "aria-label": `Stream ${release.title} without importing`,
    }, "Stream without importing");
    let canClean = false;
    let candidate = false;
    labels.push(ids => {
      const match = ids.has(release.id);
      if (match === candidate) return;
      candidate = match;
      button.textContent = match ? "Stream as possible backup" : "Stream without importing";
      button.setAttribute("aria-label", match
        ? `Stream ${release.title} as a possible backup without importing`
        : `Stream ${release.title} without importing`);
    });
    capability ??= refresh();
    capability.then(options => {
      if (!options || !ctx.current()) return;
      canClean = options.cleanup;
      button.hidden = false;
    });
    button.addEventListener("click", () => {
      const actions = button.parentNode;
      if (button.hidden || !ctx.current() || actions.querySelector("button:disabled")) return;
      const question = (candidate
        ? "This release may fill gaps in an open stream. Melete verifies each replacement piece before use. Compatibility is not guaranteed. "
        : "") + "Start this torrent in Deluge without importing it into the library? Deluge can download the whole torrent and keep seeding after you close the stream. Manage its files in Deluge.";
      const cleanup = canClean ? h("input", { type: "checkbox" }) : null;
      if (cleanup) cleanup.checked = false;
      confirmInline(actions, {
        question: cleanup ? h("span", {}, question,
          h("label", { class: "check" }, cleanup, "Allow remote deletion"),
          h("span", { class: "note" }, cleanupTerms, " Melete may decline this request.")) : question,
        confirm: "Start stream",
        run: async () => {
          if (!ctx.current()) return;
          const requested = cleanup?.checked === true;
          actions.replaceChildren(h("span", { role: "status" }, "Starting stream in Deluge…"));
          let message;
          try {
            const path = `/releases/${release.id}/stream`;
            const result = await api(requested ? path + "?cleanup=true" : path, { method: "POST" });
            if (!ticket(result.id)) throw new Error();
            if (hints && ctx.current()) void refresh();
            message = "Stream started. Choose a video in the Queue.";
            if (requested) message += result.cleanup === true
              ? " Remote deletion authorized under the seeding rules."
              : " Remote deletion was declined. Manage the torrent and files in Deluge.";
          } catch (err) {
            if (!ctx.current()) return;
            if (err instanceof SignedOut) return ctx.signedOut();
            // These are only answered before anything reaches Deluge: say why, and allow another try.
            if ([403, 409, 503].includes(err.status)) throw new Error(`The stream wasn't started: ${err.message}.`);
            // A lost reply can still mean Deluge accepted it. Never submit again here.
            message = "Couldn't confirm the stream. Check the Queue and Deluge before trying again.";
          }
          if (!ctx.current()) return;
          const link = ctx.refreshStreams
            ? h("button", { type: "button", onclick: ctx.refreshStreams }, "Show streams")
            : h("a", { href: `#/admin/${area}/activity` }, "Open Queue");
          actions.replaceChildren(h("span", { role: "status" }, message), link);
          link.focus();
        },
      });
    });
    return button;
  };
}

// These tickets have no managed download or library category. Show the same
// list across video queues, separately from the regularly refreshed downloads.
export function privateStreams(ctx, preview) {
  if (ctx.kind && !["movies", "series"].includes(ctx.kind)) return null;
  const list = h("ul", { class: "rows" });
  const status = h("p", { role: "status" });
  const refresh = h("button", { type: "button", class: "quiet", onclick: load }, "Refresh streams");
  const panel = group("Your streams", h("p", { class: "note" },
    "All video streams started with this login, for up to six hours. Closing the preview leaves the stream open. Ending a stream closes access in Melete. Deluge can keep the files and continue seeding."), refresh, status, list);
  panel.hidden = true;
  const request = new AbortController();
  ctx.onLeave(() => request.abort());
  let generation = 0;
  async function load() {
    if (!ctx.current()) return;
    const current = ++generation;
    refresh.disabled = true;
    status.textContent = "Checking streams…";
    list.replaceChildren();
    try {
      const data = await api("/streams", { signal: request.signal });
      if (!ctx.current() || current !== generation) return;
      panel.hidden = data.enabled !== true;
      const items = panel.hidden ? [] : data.items.filter(item => ticket(item.id));
      preview.refreshStreams(items);
      list.replaceChildren(...items.map(row));
      status.textContent = items.length ? "" : "No streams open.";
    } catch (err) {
      if (!ctx.current() || current !== generation) return;
      if (err instanceof SignedOut) return ctx.signedOut();
      panel.hidden = err.status === 403 || err.status === 404;
      status.textContent = "Couldn't refresh streams.";
    } finally {
      if (current === generation) refresh.disabled = false;
    }
  }
  function row(item) {
    const cleanup = item.cleanup === true;
    const open = h("button", { type: "button", "aria-label": `Choose video for ${item.title}`, onclick: () => preview.openStream(item) }, "Choose video");
    const end = h("button", { type: "button", class: "quiet", "aria-label": `End stream for ${item.title}` }, "End stream");
    const actions = h("div", { class: "row-actions" }, open, end);
    end.addEventListener("click", () => confirmInline(actions, {
      question: cleanup
        ? "End access for this login, including other tabs? This may delete the entire torrent and its files in Deluge once seeding rules allow."
        : "End access for this login, including other tabs? The torrent may still be seeding in Deluge.",
      confirm: "End access",
      run: async () => {
        if (!ctx.current()) return;
        preview.endStream(item.id);
        try {
          await api(`/streams/${item.id}`, { method: "DELETE" });
        } catch (err) {
          if (!ctx.current()) return;
          if (err instanceof SignedOut) return ctx.signedOut();
          throw new Error("Couldn't confirm closure. Refresh streams to check.");
        }
        await show();
      },
    }));
    const note = cleanup ? "Remote deletion authorized. " + cleanupTerms : "Manage the torrent and files in Deluge.";
    return h("li", {}, h("div", {}, h("span", { class: "path" }, item.title), h("p", { class: "note" }, note)), actions);
  }
  async function show() {
    await load();
    if (ctx.current()) refresh.focus();
  }
  load();
  return { panel, show };
}

// Deluge can accept a torrent before its file list is ready. Only an
// authorized, empty listing earns another lookup. Never repeat the start.
export async function waitForVideos(id, signal, current, status) {
  if (!ticket(id)) return null;
  for (const delay of [2000, 4000, 8000]) {
    if (!current()) return null;
    status.textContent = "Waiting for Deluge to list a video…";
    await new Promise(resolve => {
      const done = () => {
        clearTimeout(timer);
        signal.removeEventListener("abort", done);
        resolve();
      };
      const timer = setTimeout(done, delay);
      signal.addEventListener("abort", done, { once: true });
    });
    if (!current()) return null;
    const data = await api(`/streams/${id}`, { signal });
    if (!Array.isArray(data.items) || data.items.length) return data;
  }
  return null;
}
