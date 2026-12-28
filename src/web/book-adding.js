// Adding book and comic files of your own (#/books/add): each file chosen is sent to the server,
// which opens it and says what it is; you put that right and say which library it goes in, and
// only then is it put there. For admins, also who else may add files.

import { field, fileButton, form, group } from "/web/forms.js";
import { SignedOut, announce, api, h, show, size } from "/web/lib.js";
import { failed, placeholders } from "/web/page-parts.js";

// Files sent and not yet added at once; the server keeps no more than this for one person.
const AT_ONCE = 5;

// Whether a sent file is described as a comic: by its kind, or for a PDF by its library's.
export const asComic = (kind, library) => (kind === "either" ? library?.kind === "comics" : kind === "comic");

// The libraries that take a sent file of this kind.
export const taking = (kind, libraries) => libraries.filter((l) => kind === "either" || l.kind === (kind === "comic" ? "comics" : "books"));

// What's wrong with a chosen file before it's sent, or null.
export function unfit(file, { formats, max_bytes }) {
  if (!formats.some((f) => file.name.toLowerCase().endsWith(`.${f}`))) return `Only ${kinds(formats)} files can be added.`;
  if (file.size > max_bytes) return `It's ${size(file.size)}; a file is at most ${size(max_bytes)}.`;
  return null;
}

const kinds = (formats) => {
  const names = formats.map((f) => f.toUpperCase());
  return `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
};

export async function bookAddPage(ctx) {
  const heading = () => h("h1", {}, "Add a book file");
  show("Add a book file", heading(), placeholders("what you may add", { kind: "lines" }));
  let options, people;
  try {
    options = await api("/books/uploads");
    people = ctx.me.is_admin ? await api("/books/uploads/people") : [];
  } catch (err) {
    if (err instanceof SignedOut) return ctx.signedOut();
    if (ctx.current()) show("Add a book file", heading(), failed("what you may add", err, () => bookAddPage(ctx)));
    return;
  }
  if (!ctx.current()) return;
  let body;
  if (!options.allowed) body = h("p", { class: "status" }, "Adding files hasn't been turned on for you. An admin can turn it on from this page.");
  else if (!options.libraries.length) body = h("p", { class: "status" }, "There's no books or comics library to add files to. An admin can add one under Manage, System, Libraries.");
  else body = adding(ctx, options);
  show("Add a book file", heading(), h("div", { class: "book-adding" }, body, ctx.me.is_admin && options.libraries.length ? mayAdd(ctx, people) : null));
}

function adding(ctx, options) {
  const sent = h("div", { class: "book-files" });
  const file = field(
    "book-file",
    "Files",
    h("input", { type: "file", multiple: true, accept: options.formats.map((f) => `.${f}`).join(",") }),
    `${kinds(options.formats)}, up to ${size(options.max_bytes)} each. Copy-protected files can't be added.`,
  );
  file.input.after(fileButton(file.input, "Choose files")[1]);
  const queue = [];
  let busy = 0;
  const next = () => {
    while (busy < AT_ONCE && queue.length) {
      busy += 1;
      queue.shift()();
    }
  };
  const done = () => {
    busy -= 1;
    next();
  };
  file.input.addEventListener("change", () => {
    for (const chosen of file.input.files) {
      const card = fileCard(ctx, options, chosen);
      sent.append(card.box);
      if (card.start) queue.push(() => card.start(done));
    }
    // So the same file can be chosen again.
    file.input.value = "";
    file.box.querySelector(".file-chosen").textContent = "";
    next();
  });
  return [group("Choose files", h("p", { class: "note" }, "You'll be shown what each one says it is, to put right before it goes into a library."), file.box), sent];
}

let made = 0;

// One chosen file: being sent, then what it is to put right, then where it went. `start(done)`
// sends it, and calls `done` once nothing of it waits on the server.
function fileCard(ctx, options, file) {
  const inside = h("div", {}, h("p", { class: "status", role: "status" }, "Waiting for the others…"));
  const box = h("section", { class: "group", "aria-label": file.name }, h("h2", { class: "book-file" }, file.name), inside);
  const say = (text) => inside.replaceChildren(h("p", { class: "status", role: "status" }, text));
  const wrong = unfit(file, options);
  if (wrong) {
    say(wrong);
    return { box };
  }
  const start = async (done) => {
    const stop = new AbortController();
    ctx.onLeave(() => stop.abort());
    say(`Sending it (${size(file.size)})…`);
    let seen;
    try {
      const body = file.slice(0, file.size, "application/octet-stream");
      seen = await api(`/books/uploads?${new URLSearchParams({ name: file.name })}`, { method: "POST", body, signal: stop.signal });
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      if (err.name !== "AbortError") say(`It wasn't added: ${err.message}`);
      return done();
    }
    const drop = () => api(`/books/uploads/${seen.id}`, { method: "DELETE", keepalive: true }).catch(() => {});
    if (!ctx.current()) return drop();
    let waits = true;
    // What nobody finished adding needn't wait out its hour.
    ctx.onLeave(() => waits && drop());
    const over = (...said) => {
      waits = false;
      inside.replaceChildren(...said);
      done();
    };
    inside.replaceChildren(
      details(ctx, options, seen, {
        added: (title) => {
          announce(`${title} was added.`);
          over(h("p", { role: "status" }, "Added. It's under ", h("a", { href: "#/books" }, "Books"), " once its library has been looked through, usually within a minute."));
        },
        dropped: () => {
          drop();
          over(h("p", { class: "status", role: "status" }, "Not added."));
        },
      }),
    );
  };
  return { box, start };
}

// What a sent file is and which library it goes in, to put right and add.
function details(ctx, options, seen, { added, dropped }) {
  const id = `book-file-${(made += 1)}`;
  const libraries = taking(seen.kind, options.libraries);
  if (!libraries.length) {
    dropped();
    return h("p", { class: "status" }, `There's no ${seen.kind === "comic" ? "comics" : "books"} library to put it in.`);
  }
  const text = (key, label, value, hint, max = 200) => field(`${id}-${key}`, label, h("input", { autocomplete: "off", maxlength: max, value: value ?? "" }), hint);
  const library = field(`${id}-library`, "Library", h("select", {}, libraries.map((l) => h("option", { value: l.id }, l.name))));
  library.box.hidden = libraries.length === 1;
  const series = text("series", "Series", seen.series ?? seen.title);
  const volume = text("volume", "Volume or chapter", seen.volume, "Such as 3, or c12 for chapter 12. Empty for a comic that isn't numbered.", 10);
  const title = text("title", "Title", seen.title);
  const author = text("author", "Author", seen.author);
  const chosen = () => libraries.find((l) => l.id === Number(library.input.value));
  const shape = () => {
    const comic = asComic(seen.kind, chosen());
    series.box.hidden = volume.box.hidden = !comic;
    author.box.hidden = title.box.hidden = comic;
  };
  library.input.addEventListener("change", shape);
  shape();
  const adding = form([library, series, volume, title, author], "Add to the library", async () => {
    const comic = asComic(seen.kind, chosen());
    const said = (f) => f.input.value.trim() || null;
    const body = {
      library_id: chosen().id,
      title: said(title),
      author: comic ? null : said(author),
      series: comic ? said(series) : null,
      volume: comic ? said(volume) : null,
    };
    if (comic && !body.series) series.fail("Enter the series' name.");
    if (comic && body.volume && !/^c?\d+(\.\d+)?$/i.test(body.volume)) volume.fail("Enter a number, such as 3 or 10.5, or c12 for a chapter.");
    if (!comic && !body.title) title.fail("Enter the title.");
    if (!comic && !body.author) author.fail("Enter who it's by.");
    if (adding.querySelector("[aria-invalid=true]")) return null;
    await api(`/books/uploads/${seen.id}`, { method: "POST", body });
    if (ctx.current()) added(comic ? body.series : body.title);
    return null;
  });
  const leave = h("button", { type: "button", class: "quiet" }, "Don't add it");
  leave.addEventListener("click", dropped);
  adding.querySelector("button[type=submit]").after(leave);
  return adding;
}

// Who besides admins may add files, each a box saved as it's ticked.
function mayAdd(ctx, people) {
  const said = h("p", { class: "form-result", role: "status" });
  const row = (person) => {
    const box = h("input", { type: "checkbox", id: `may-add-${person.id}`, checked: person.allowed });
    box.addEventListener("change", async () => {
      const allowed = box.checked;
      box.disabled = true;
      try {
        await api(`/books/uploads/people/${person.id}`, { method: "PUT", body: { allowed } });
        said.textContent = allowed ? `${person.username} may add files now.` : `${person.username} may no longer add files.`;
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        box.checked = !allowed;
        said.textContent = err.message;
      }
      box.disabled = false;
      box.focus();
    });
    return h("div", { class: "check" }, box, h("label", { for: box.id }, person.username));
  };
  return group(
    "Who else may add files",
    h("p", { class: "note" }, people.length ? "Admins always may. A file added goes straight into a library, without anyone approving it." : "Only admins use this server so far, and they always may."),
    people.map(row),
    said,
  );
}
