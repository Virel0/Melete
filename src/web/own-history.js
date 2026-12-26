// Your viewing and reading history: whether it's kept, how much there is, and deleting it by
// period or whole. A part of Your account; history-list.js adds the entries one by one.

import { confirmInline, field, form, group } from "/web/forms.js";
import { announce, api, h } from "/web/lib.js";
import { checkField } from "/web/playback-prefs.js";

const DAY = 86400;
// What can be deleted: its name, how the question says it, and how far back it reaches.
const PERIODS = [
  ["hour", "The last hour", "from the last hour", DAY / 24],
  ["day", "The last day", "from the last day", DAY],
  ["month", "The last 30 days", "from the last 30 days", 30 * DAY],
  ["all", "Everything", "since the beginning", null],
];

const counted = (n, one, many) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

export function historySummary({ keeping, viewings, sittings, since }) {
  if (!viewings && !sittings) return keeping ? "Nothing kept yet." : "Nothing is kept.";
  const from = new Intl.DateTimeFormat(undefined, { dateStyle: "medium" }).format(new Date(since * 1000));
  const parts = [viewings && counted(viewings, "viewing", "viewings"), sittings && `${counted(sittings, "sitting", "sittings")} with a book`];
  return `${parts.filter(Boolean).join(" and ")}, since ${from}.`;
}

// Says again how much is kept, for when an entry was deleted from the list; and what the list
// does when some were deleted here.
let summarise = () => {};
export const refreshHistory = () => summarise();
let forgotten = () => {};
export const onForgotten = (fn) => (forgotten = fn);

export async function ownHistoryGroup() {
  const summary = h("p", { role: "status" });
  const draw = (kept) => (summary.textContent = historySummary(kept));
  const saved = await api("/me/history");
  draw(saved);
  summarise = () => api("/me/history").then(draw, () => {});

  const keeping = checkField(
    "keep-history",
    "Keep my history",
    saved.keeping,
    "Turning it off keeps what's already there, and nothing you watch or read meanwhile is added later. Where you are in each title is kept either way.",
  );
  const saving = form([keeping], "Save history", async () => {
    draw(await api("/me/history", { method: "PUT", body: { keeping: keeping.input.checked } }));
    return "Saved.";
  });

  const period = field("forget-history", "How far back", h("select", {}, PERIODS.map(([value, name]) => h("option", { value }, name))),
    "The server's own backups hold what you delete for about five weeks more, until newer ones replace them.");
  const remove = h("button", { type: "button", class: "quiet" }, "Delete history");
  const actions = h("div", { class: "row-actions" }, remove);
  remove.addEventListener("click", () => {
    const [, , words, back] = PERIODS.find(([value]) => value === period.input.value);
    confirmInline(actions, {
      question: `Delete your viewing and reading history ${words}? This can't be undone. What's marked watched stays.`,
      confirm: "Delete it",
      run: async () => {
        const which = back === null ? "all=true" : `from=${Math.floor(Date.now() / 1000) - back}`;
        const { deleted } = await api(`/me/history?${which}`, { method: "DELETE" });
        actions.replaceChildren(remove);
        remove.focus();
        announce(`Deleted ${counted(deleted, "entry", "entries")}`);
        draw(await api("/me/history"));
        forgotten();
      },
    });
  });

  return group(
    "Viewing and reading history",
    h("p", { class: "note" }, "When and how long you watch, read and listen to audiobooks, for your own stats. Melete shows it to nobody else, admins included, and it stays on this server. Music keeps its own."),
    summary,
    saving,
    h("h3", { class: "part-sub" }, "Delete history"),
    period.box,
    actions,
  );
}
