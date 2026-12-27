// Libraries: the files in them that nothing uses, or that don't look right, as the latest scans
// noted them. A list to look through, by kind: each says where it is and why it's there, and can
// be dismissed for good (or brought back). Nothing here changes a file.

import { SignedOut, announce, api, h, number, plural, size } from "/web/lib.js";
import { group } from "/web/forms.js";
import { failed } from "/web/page-parts.js";

// The kinds, the most telling first, each with what it means for the reader.
const KINDS = [
  { key: "not_what_it_says", name: "Not what the name says", note: "Media by its name, something else inside. Don't open these; delete them unless you know what they are." },
  { key: "runs", name: "Programs, shortcuts and scripts", note: "Media never needs one. Delete any you didn't put there yourself." },
  { key: "damaged", name: "Can't be opened", note: "Damaged or cut short. The title may need a new download." },
  { key: "leftover", name: "Leftovers", note: "Half files from downloads that didn't finish, and archives Melete doesn't open." },
  { key: "empty_folder", name: "Empty folders", note: "Nothing is in them." },
  { key: "unknown", name: "Not recognised", note: "Kinds of files Melete doesn't know. They may belong to another program." },
];
// Rows shown of a kind before Show more.
const PAGE = 50;

const words = (kind, n) => (kind === "empty_folder" ? plural(n, "folder", "folders") : plural(n, "file", "files"));

export async function libraryFindings(ctx) {
  const box = h("div", {});
  const page = { ctx, box, dismissed: false, open: new Set() };
  await load(page);
  return group("Files that don't look right", box);
}

async function load(page) {
  try {
    page.found = await api(`/admin/library-findings${page.dismissed ? "?dismissed=true" : ""}`);
    draw(page);
  } catch (err) {
    if (err instanceof SignedOut) return page.ctx.signedOut();
    page.box.replaceChildren(failed("the report", err, () => load(page)));
  }
}

function draw(page) {
  const { box, found, dismissed } = page;
  const swap = h("button", { type: "button", class: "quiet" }, dismissed ? "Back to the report" : "Show dismissed");
  swap.addEventListener("click", async () => {
    swap.disabled = true;
    page.dismissed = !dismissed;
    page.open.clear();
    await load(page);
    box.querySelector(":scope > .form-actions button")?.focus();
  });
  const kinds = KINDS.map((kind) => [kind, found.filter((f) => f.kind === kind.key)]).filter(([, list]) => list.length);
  box.replaceChildren(
    h("p", { class: "note" }, "What nothing in your libraries uses, noted each time they're scanned whole. Melete only lists these: it never changes or deletes them."),
    kinds.length
      ? h("ul", { class: "rows" }, kinds.map(([kind, list]) => section(page, kind, list)))
      : h("p", { class: "status" }, dismissed ? "Nothing is dismissed." : "Nothing to look at."),
    h("div", { class: "form-actions" }, swap),
  );
}

// One kind: how many, what it means, and its files behind a fold.
function section(page, kind, list) {
  const rows = h("ul", { class: "rows" });
  const more = h("div", { class: "more" });
  let shown = 0;
  const showMore = () => {
    const next = list.slice(shown, shown + PAGE).map((f) => row(page, kind, f));
    rows.append(...next);
    shown += next.length;
    const left = list.length - shown;
    more.hidden = left <= 0;
    more.replaceChildren(left > 0 ? h("button", { type: "button", class: "quiet", onclick: () => {
      showMore();
      next.at(-1)?.nextElementSibling?.querySelector("button")?.focus();
    } }, `Show more (${number.format(left)} left)`) : "");
  };
  const every = h("button", { type: "button", class: "quiet" }, page.dismissed ? `Bring back all ${number.format(list.length)}` : `Dismiss all ${number.format(list.length)}`);
  every.addEventListener("click", () => settle(page, every, kind, list));
  const fold = h("details", { open: page.open.has(kind.key) }, h("summary", {}, `Show ${words(kind.key, list.length)}`), rows, more, list.length > 1 ? h("div", { class: "form-actions" }, every) : null);
  if (fold.open) showMore();
  fold.addEventListener("toggle", () => {
    if (fold.open) page.open.add(kind.key);
    else page.open.delete(kind.key);
    if (fold.open && !shown) showMore();
  });
  return h("li", { "data-kind": kind.key }, h("div", {}, h("strong", {}, kind.name), " ", h("span", { class: "badge" }, number.format(list.length)), h("p", { class: "note" }, kind.note), fold));
}

function row(page, kind, f) {
  const label = page.dismissed ? "Bring back" : "Dismiss";
  const button = h("button", { type: "button", class: "quiet", "aria-label": `${label}: ${f.path}` }, label);
  button.addEventListener("click", () => settle(page, button, kind, [f]));
  const folder = kind.key === "empty_folder";
  // Its name is in the line above already.
  const name = `${f.path.split("/").pop()} `;
  const why = f.why.startsWith(name) ? `It ${f.why.slice(name.length)}` : f.why;
  return h("li", {}, h("div", {}, h("p", { class: "path" }, f.path), h("p", { class: "note path" }, folder ? `${f.library}.` : `${f.library}, ${size(f.size)}. ${why}.`)), h("div", { class: "row-actions" }, button));
}

// Dismisses these, or brings them back, and keeps the reader's place in the list.
async function settle(page, button, kind, these) {
  button.disabled = true;
  try {
    await api("/admin/library-findings/dismiss", { method: "POST", body: { ids: these.map((f) => f.id), dismissed: !page.dismissed } });
  } catch (err) {
    if (err instanceof SignedOut) return page.ctx.signedOut();
    button.disabled = false;
    announce(`Couldn't change that: ${err.message}`);
    button.after(h("p", { class: "error", role: "alert" }, err.message));
    return;
  }
  const gone = new Set(these.map((f) => f.id));
  const list = page.found.filter((f) => f.kind === kind.key);
  const at = list.findIndex((f) => gone.has(f.id));
  page.found = page.found.filter((f) => !gone.has(f.id));
  draw(page);
  announce(`${words(kind.key, these.length)} ${page.dismissed ? "back in the report" : "dismissed"}.`);
  const left = page.box.querySelectorAll(`[data-kind="${kind.key}"] .row-actions button`);
  (left[Math.min(at, left.length - 1)] ?? page.box.querySelector("summary, .form-actions button"))?.focus();
}
