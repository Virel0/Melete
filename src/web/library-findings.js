// Libraries: the files in them that nothing uses, or that don't look right, as the latest scans
// noted them. A list to look through, by kind: each says where it is and why it's there, and can
// be dismissed for good (or brought back). Files picked with their boxes can be moved to their
// library's trash, from a bar that stays at the foot of the screen; nothing else changes a file.

import { SignedOut, announce, api, h, number, plural, size } from "/web/lib.js";
import { confirmInline, group } from "/web/forms.js";
import { fullCheck } from "/web/library-full-check.js";
import { failed } from "/web/page-parts.js";

// The kinds, the most telling first, each with what it means for the reader.
const KINDS = [
  { key: "not_what_it_says", name: "Not what the name says", note: "Media by its name, something else inside. Don't open these; move them to the trash unless you know what they are." },
  { key: "runs", name: "Programs, shortcuts and scripts", note: "Media never needs one. Move any you didn't put there yourself to the trash." },
  { key: "damaged", name: "Damaged", note: "Cut short, broken partway, or can't be opened at all. The title may need a new download." },
  { key: "same_twice", name: "Kept twice", note: "The same as another file, which isn't listed: each says where that one is. When they're for two different episodes or films, one has the wrong video, so check which before you move it." },
  { key: "leftover", name: "Leftovers", note: "Half files from downloads that didn't finish, and archives Melete doesn't open." },
  { key: "empty_folder", name: "Empty folders", note: "Nothing is in them." },
  { key: "unknown", name: "Not recognised", note: "Kinds of files Melete doesn't know. They may belong to another program." },
];
// Rows shown of a kind before Show more.
const PAGE = 50;
// Files moved in one request, so a slow share doesn't hold one up for long.
const AT_ONCE = 100;

const words = (kind, n) => (kind === "empty_folder" ? plural(n, "folder", "folders") : plural(n, "file", "files"));

export async function libraryFindings(ctx) {
  const box = h("div", {});
  const page = { ctx, box, dismissed: false, open: new Set(), picked: new Set() };
  page.bar = h("div", { class: "select-bar", role: "region", "aria-label": "Picked files", hidden: true });
  page.said = h("p", { class: "note path", role: "status", tabindex: "-1" });
  await load(page);
  return group("Files that don't look right", box, fullCheck(ctx, () => load(page)), page.bar);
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

// Only a file goes to the trash, and only from the report itself.
const canMove = (page, f) => !page.dismissed && f.kind !== "empty_folder";

function draw(page) {
  const { box, found, dismissed } = page;
  const here = new Set(found.filter((f) => canMove(page, f)).map((f) => f.id));
  for (const id of [...page.picked]) if (!here.has(id)) page.picked.delete(id);
  const swap = h("button", { type: "button", class: "quiet" }, dismissed ? "Back to the report" : "Show dismissed");
  swap.addEventListener("click", async () => {
    swap.disabled = true;
    page.dismissed = !dismissed;
    page.open.clear();
    page.picked.clear();
    page.said.replaceChildren();
    await load(page);
    box.querySelector(":scope > .form-actions button")?.focus();
  });
  const kinds = KINDS.map((kind) => [kind, found.filter((f) => f.kind === kind.key)]).filter(([, list]) => list.length);
  box.replaceChildren(
    h("p", { class: "note" }, "What nothing in your libraries uses, noted each time they're scanned whole. Melete leaves them where they are. Files you pick can go to their library's trash, which keeps them for 30 days."),
    kinds.length
      ? h("ul", { class: "rows" }, kinds.map(([kind, list]) => section(page, kind, list)))
      : h("p", { class: "status" }, dismissed ? "Nothing is dismissed." : "Nothing to look at."),
    h("div", { class: "form-actions" }, swap),
  );
  drawBar(page);
}

// The bar for what's picked, with what moving it says and does.
function drawBar(page) {
  const { bar, said } = page;
  const files = page.found.filter((f) => page.picked.has(f.id));
  bar.hidden = !files.length && !said.childNodes.length;
  if (bar.hidden) return;
  if (!files.length) return bar.replaceChildren(said);
  const count = plural(files.length, "file", "files");
  const bytes = size(files.reduce((sum, f) => sum + f.size, 0));
  const actions = h("div", { class: "row-actions" });
  const move = h("button", { type: "button", class: "quiet" }, "Move to trash");
  move.addEventListener("click", () =>
    confirmInline(actions, {
      question: `Move ${files.length === 1 ? files[0].path : count} (${bytes}) to the trash? ${files.length === 1 ? "It's" : "They're"} deleted in 30 days unless put back.`,
      confirm: "Move to trash",
      run: () => moveAll(page, files),
    }),
  );
  const clear = h("button", { type: "button", class: "quiet" }, "Clear selection");
  clear.addEventListener("click", () => {
    page.picked.clear();
    said.replaceChildren();
    draw(page);
    page.box.querySelector("details[open] .pick input, summary")?.focus();
  });
  actions.append(move, clear);
  bar.replaceChildren(h("strong", {}, `${count} picked (${bytes})`), actions, said);
}

// Moves the files, a hundred at a time, then draws what's left and says what happened: how many
// went, where to put them back, and each that stayed with the reason.
async function moveAll(page, files) {
  const left = [];
  let moved = 0;
  try {
    for (let at = 0; at < files.length; at += AT_ONCE) {
      const ids = files.slice(at, at + AT_ONCE).map((f) => f.id);
      const done = await api("/admin/library-findings/trash", { method: "POST", body: { ids } });
      moved += done.moved;
      left.push(...done.left);
      const stayed = new Set(done.left.map((f) => f.id));
      const gone = new Set(ids.filter((id) => !stayed.has(id)));
      page.found = page.found.filter((f) => !gone.has(f.id));
    }
  } catch (err) {
    if (err instanceof SignedOut) return page.ctx.signedOut();
    if (!moved && !left.length) throw err;
    left.push({ path: "The rest", why: err.message });
  }
  page.said.replaceChildren(
    ...(moved ? [`Moved ${plural(moved, "file", "files")} to the trash. `, h("a", { href: "#/admin/system/trash" }, "Open the trash"), left.length ? ". " : ""] : []),
    ...(left.length ? [`Left where ${left.length === 1 ? "it is" : "they are"}: ${left.slice(0, 5).map((f) => `${f.path} (${f.why})`).join("; ")}${left.length > 5 ? `; and ${number.format(left.length - 5)} more` : ""}.`] : []),
  );
  draw(page);
  page.said.focus();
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
  const files = list.filter((f) => canMove(page, f));
  const all = h("button", { type: "button", class: "quiet" }, `Pick all ${number.format(files.length)}`);
  all.addEventListener("click", () => {
    for (const f of files) page.picked.add(f.id);
    for (const box of rows.querySelectorAll(".pick input")) box.checked = true;
    page.said.replaceChildren();
    drawBar(page);
    announce(`${plural(page.picked.size, "file", "files")} picked.`);
  });
  const fold = h("details", { open: page.open.has(kind.key) }, h("summary", {}, `Show ${words(kind.key, list.length)}`), rows, more, list.length > 1 ? h("div", { class: "form-actions" }, files.length > 1 ? all : null, every) : null);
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
  let pick = null;
  if (canMove(page, f)) {
    const box = h("input", { type: "checkbox", "aria-label": `Pick ${f.path}`, checked: page.picked.has(f.id) });
    box.addEventListener("change", () => {
      if (box.checked) page.picked.add(f.id);
      else page.picked.delete(f.id);
      page.said.replaceChildren();
      drawBar(page);
    });
    pick = h("div", { class: "pick" }, box);
  }
  return h("li", {}, pick, h("div", {}, h("p", { class: "path" }, f.path), h("p", { class: "note path" }, folder ? `${f.library}.` : `${f.library}, ${size(f.size)}. ${why}.`)), h("div", { class: "row-actions" }, button));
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
