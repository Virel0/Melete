// Watch-only starts never use Grab. A session belongs to the current login,
// so keep its id in memory and link only to the Queue, never to a ticket.
import { confirmInline, group } from "/web/forms.js";
import { SignedOut, api, h } from "/web/lib.js";

const ticket = (id) => typeof id === "string" && /^[0-9a-f]{32}$/.test(id);

// Both result views share one capability check per displayed search.
export function streamActions(ctx, search) {
  const area = search.wanted_movie_id ? "movies" : search.wanted_series_id ? (ctx.service?.key === "anime" ? "anime" : "series") : null;
  let enabled;
  return (release) => {
    if (!area || release.source !== "torrent" || !release.accepted || release.blocklisted || !Number.isSafeInteger(release.id)) return null;
    const button = h("button", {
      type: "button", class: "quiet", hidden: true,
      "aria-label": `Stream ${release.title} without importing`,
    }, "Stream without importing");
    enabled ??= api("/streams").then(data => data.enabled === true).catch(err => {
      if (ctx.current() && err instanceof SignedOut) ctx.signedOut();
      return false;
    });
    enabled.then(ok => { if (ok && ctx.current()) button.hidden = false; });
    button.addEventListener("click", () => {
      const actions = button.parentNode;
      if (button.hidden || !ctx.current() || actions.querySelector("button:disabled")) return;
      confirmInline(actions, {
        question: "Start this torrent in Deluge without importing it into the library? Deluge can download the whole torrent and keep seeding after you close the stream. Manage its files in Deluge.",
        confirm: "Start stream",
        run: async () => {
          if (!ctx.current()) return;
          actions.replaceChildren(h("span", { role: "status" }, "Starting stream in Deluge…"));
          let message;
          try {
            const result = await api(`/releases/${release.id}/stream`, { method: "POST" });
            if (!ticket(result.id)) throw new Error();
            message = "Stream started. Choose a video in the Queue.";
          } catch (err) {
            if (!ctx.current()) return;
            if (err instanceof SignedOut) return ctx.signedOut();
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
    const open = h("button", { type: "button", "aria-label": `Choose video for ${item.title}`, onclick: () => preview.openStream(item) }, "Choose video");
    const end = h("button", { type: "button", class: "quiet", "aria-label": `End stream for ${item.title}` }, "End stream");
    const actions = h("div", { class: "row-actions" }, open, end);
    end.addEventListener("click", () => confirmInline(actions, {
      question: "End access for this login, including other tabs? The torrent may still be seeding in Deluge.",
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
    return h("li", {}, h("span", { class: "path" }, item.title), actions);
  }
  async function show() {
    await load();
    if (ctx.current()) refresh.focus();
  }
  load();
  return { panel, show };
}
