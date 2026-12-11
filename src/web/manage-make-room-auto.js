// Make room's automatic mode, shown above the suggestions: whether it's on and its limits, and
// what it did in the last 30 days, each with an Undo. Undoing puts a title moved to the trash
// back, or calls off a swap or compression still waiting; the server says when it can't.

import { confirmInline } from "/web/forms.js";
import { api, h, plural, size } from "/web/lib.js";

const DONE = {
  delete: "moved to the trash",
  swap: "queued to swap for a smaller release",
  compress: "queued to compress",
};

const day = (seconds) => new Date(seconds * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short" });

// The section for `auto` (the server's answer), or nothing while it's off and did nothing.
// `after(words)` draws the page again, saying what undoing did.
export function automatic(auto, after) {
  if (!auto.on && !auto.actions.length) return "";
  const state = !auto.on
    ? "The automatic mode is off."
    : !auto.acting
      ? "The automatic mode is on but does nothing until a level to keep free is set in Settings → Make room."
      : `The automatic mode keeps ${size(auto.free)} free on each library's disk, acting on at most ${plural(auto.daily, "title", "titles")} a day. What it moves goes to the trash for 30 days.`;
  const items = auto.actions.map((a) => line(a, after));
  return h(
    "section",
    { class: "swaps", "aria-label": "Done by the automatic mode" },
    h("h2", {}, "Automatic mode"),
    h("p", { class: "note" }, state),
    items.length ? h("ul", {}, items) : "",
  );
}

function line(a, after) {
  const what = `${a.title}: ${DONE[a.action] ?? a.action}, about ${size(a.saves)}, ${day(a.acted_at)}`;
  if (a.undone_at) return h("li", {}, `${what}. Undone ${day(a.undone_at)}.`);
  if (a.moving) return h("li", {}, `${what}. Its files were still moving to the trash: put them back from Replaced files.`);
  const actions = h("span", { class: "row-actions" });
  const undo = h("button", { type: "button", class: "quiet", "aria-label": `Undo: ${a.title} ${DONE[a.action] ?? a.action}` }, "Undo");
  undo.addEventListener("click", () =>
    confirmInline(actions, {
      question: a.action === "delete" ? `Put ${a.title}'s files back from the trash?` : `Call off what's still waiting for ${a.title}?`,
      confirm: "Undo",
      keep: "Keep it",
      run: async () => {
        const done = await api("/admin/make-room/auto/undo", { method: "POST", body: { id: a.id } });
        const words = a.action === "delete" ? `${a.title}: ${plural(done.restored, "file", "files")} put back.` : `${a.title}: ${plural(done.called_off, "file", "files")} called off.`;
        await after(words);
      },
    }),
  );
  actions.append(undo);
  return h("li", {}, `${what}. `, actions);
}
