// Your viewings and sittings one by one, newest first, with a way to delete each. A part of
// your history in Your account (own-history.js); nothing is asked for until you want to see it.

import { confirmInline, when } from "/web/forms.js";
import { SignedOut, announce, api, h, plural } from "/web/lib.js";
import { onForgotten, refreshHistory } from "/web/own-history.js";

const percent = (part) => `${Math.round(part * 100)}%`;

// What an entry is of. One you may no longer open isn't named by the server.
export function entryName({ title, season, episode, episode_end }) {
  if (!title) return "A title you can no longer open";
  if (episode == null) return title.title;
  const last = episode_end == null ? "" : `-${episode_end}`;
  return `${title.title}, season ${season}, episode ${episode}${last}`;
}

// When it was, for how long and how it went.
export function entryFacts(entry) {
  if (entry.by_hand) return `${when(entry.started_at)}. Marked watched by hand.`;
  const time = entry.minutes ? plural(entry.minutes, "minute", "minutes") : "Under a minute";
  if ("finished" in entry) return `${when(entry.started_at)}. ${time}${entry.finished ? ", to the end" : ""}.`;
  const on = entry.device ? ` on ${entry.device}` : "";
  return `${when(entry.started_at)}. ${time}${on}, from ${percent(entry.from)} to ${percent(entry.to)}.`;
}

// Your history's section with the list at its end.
export function withHistoryList(section) {
  const { nodes, reload } = historyEntries();
  section.append(...nodes);
  onForgotten(reload);
  return section;
}

// The entries' nodes, and `reload` for when some were deleted by date.
export function historyEntries() {
  const list = h("ul", { class: "rows" });
  const status = h("p", { class: "note", role: "status" });
  const more = h("button", { type: "button", class: "quiet", hidden: true }, "Show more");
  let kind = null;
  let next = null;
  let asked = 0;

  const load = async (from) => {
    const mine = ++asked;
    if (!from) list.replaceChildren();
    status.textContent = "Loading…";
    more.disabled = true;
    try {
      const page = await api(`/me/history/${kind}?limit=20${from ? `&before=${from}` : ""}`);
      if (mine !== asked) return;
      const rows = page.items.map(row);
      list.append(...rows);
      next = page.next;
      more.hidden = !next;
      status.textContent = list.children.length ? "" : "Nothing here.";
      if (from) rows[0]?.querySelector("button").focus();
    } catch (err) {
      if (mine !== asked) return;
      status.textContent = err instanceof SignedOut ? "Sign in again to see these." : err.message;
      more.hidden = !from;
    } finally {
      if (mine === asked) more.disabled = false;
    }
  };

  const row = (entry) => {
    const name = entryName(entry);
    const remove = h("button", { type: "button", class: "quiet", "aria-label": `Delete ${name}, ${when(entry.started_at)}` }, "Delete");
    const actions = h("div", { class: "row-actions" }, remove);
    const item = h("li", {}, h("div", {}, h("strong", {}, name), h("p", { class: "note" }, entryFacts(entry))), actions);
    const of = kind;
    remove.addEventListener("click", () =>
      confirmInline(actions, {
        question: `Delete this from your history? This can't be undone. ${of === "viewings" ? "What's marked watched stays." : "Your place in the book stays."}`,
        confirm: "Delete it",
        run: async () => {
          try {
            await api(`/me/history/${of}/${entry.id}`, { method: "DELETE" });
          } catch (err) {
            // Already deleted, on another device or by date.
            if (err.status !== 404) throw err;
          }
          const beside = item.nextElementSibling ?? item.previousElementSibling;
          item.remove();
          (beside?.querySelector("button") ?? pressed()).focus();
          announce(`Deleted ${name}`);
          if (!list.children.length) await load(null);
          refreshHistory();
        },
      }),
    );
    return item;
  };

  const kinds = [["viewings", "Films and shows"], ["sittings", "Books and audiobooks"]].map(([value, label]) => {
    const button = h("button", { type: "button", class: "quiet", "aria-pressed": "false" }, label);
    button.addEventListener("click", () => {
      kind = value;
      for (const other of kinds) other.setAttribute("aria-pressed", String(other === button));
      return load(null);
    });
    return button;
  });
  const pressed = () => kinds.find((button) => button.getAttribute("aria-pressed") === "true");
  more.addEventListener("click", () => load(next));

  const nodes = [
    h("h3", { class: "part-sub" }, "One by one"),
    h("p", { class: "note" }, "See each time you watched or read something, and delete any you'd rather not keep."),
    h("div", { class: "row-actions history-kinds", role: "group", "aria-label": "Which history to show" }, kinds),
    list,
    status,
    more,
  ];
  return { nodes, reload: () => (kind ? load(null) : null) };
}
