// A book a chapter at a time, from its WebPub manifest: each chapter as the blocks the API serves
// (headings, paragraphs with their italics, the book's own images and scene breaks), built from
// DOM nodes and text, never markup. The place is how far the chapter is scrolled, and its share
// of the whole book by words; reopening the chapter scrolls back there. Chapters are chosen from
// a list or with Previous and Next chapter.

import { api, h } from "/web/lib.js";
import { failed, placeholders } from "/web/page-parts.js";
import { indexOf, runs, textPlace } from "/web/book-places.js";

// A paragraph or heading's text, its italics as <em>.
function inline(text) {
  return runs(text).map((run) => (run.italic ? h("em", {}, run.text) : run.text));
}

function block(id, b) {
  if (b.t === "h") return h("h2", {}, inline(b.x));
  if (b.t === "p") return h("p", {}, inline(b.x));
  if (b.t === "img") {
    return h("img", { src: `/api/v1/books/editions/${id}/${b.src}`, alt: "", width: b.w, height: b.h, loading: "lazy" });
  }
  if (b.t === "break") return h("hr", {});
  return null;
}

export function textReader(id, manifest, place, note) {
  const chapters = manifest.readingOrder;
  let index = place ? indexOf(manifest, place.href) : 0;
  let opened = 0;
  // Scrolling done here (opening a chapter at a place) isn't reading: ignored until this time.
  let still = Infinity;
  // In the book's own language; the reader's buttons stay in the page's.
  const article = h("article", { class: "reader-text", tabindex: "-1", lang: manifest.metadata.language ?? null });
  const choose = h(
    "select",
    { id: "reader-chapter" },
    chapters.map((c, i) => h("option", { value: String(i) }, c.title)),
  );
  const previous = h("button", { type: "button", class: "quiet" }, "Previous chapter");
  const next = h("button", { type: "button", class: "quiet" }, "Next chapter");

  // How far the chapter is scrolled, 0 to 1, and the start of the paragraph at the top.
  function reached() {
    const rect = article.getBoundingClientRect();
    const span = rect.height - innerHeight;
    const through = span > 0 ? -rect.top / span : rect.top < innerHeight ? 1 : 0;
    const top = [...article.querySelectorAll("p")].find((p) => p.getBoundingClientRect().bottom > 0);
    return { through: Math.min(1, Math.max(0, through)), text: top?.textContent ?? null };
  }

  function scrollTo(progression) {
    const rect = article.getBoundingClientRect();
    const span = rect.height - innerHeight;
    if (span > 0) window.scrollTo(0, scrollY + rect.top + span * progression);
    else article.scrollIntoView();
  }

  async function open(to, progression = 0, { quiet = false } = {}) {
    if (to < 0 || to >= chapters.length) return;
    index = to;
    const mine = ++opened;
    choose.value = String(index);
    previous.disabled = index === 0;
    next.disabled = index === chapters.length - 1;
    still = Infinity;
    article.replaceChildren(placeholders("the chapter", { kind: "lines" }));
    let chapter;
    try {
      chapter = await api(`/books/editions/${id}/${chapters[index].href}`);
    } catch (err) {
      if (mine === opened) article.replaceChildren(failed("the chapter", err, () => open(to, progression)));
      return;
    }
    if (mine !== opened) return;
    article.replaceChildren(...chapter.blocks.map((b) => block(id, b)).filter(Boolean));
    scrollTo(progression);
    still = performance.now() + 500;
    if (!quiet) {
      article.focus({ preventScroll: true });
      note(textPlace(manifest, index, progression));
    }
  }

  choose.addEventListener("change", () => open(Number(choose.value)));
  previous.addEventListener("click", () => open(index - 1));
  next.addEventListener("click", () => open(index + 1));
  const scrolled = () => {
    if (performance.now() < still) return;
    const { through, text } = reached();
    note(textPlace(manifest, index, through, text));
  };

  return {
    el: h(
      "div",
      { class: "reader-body" },
      h("div", { class: "reader-chapters" }, h("label", { for: "reader-chapter", class: "visually-hidden" }, "Chapter"), choose),
      article,
      h("div", { class: "reader-foot" }, previous, next),
    ),
    start() {
      addEventListener("scroll", scrolled, { passive: true });
      open(index, place?.progression ?? 0, { quiet: true });
    },
    stop() {
      removeEventListener("scroll", scrolled);
    },
    goTo(locator) {
      open(indexOf(manifest, locator.href), locator.progression, { quiet: true });
    },
  };
}
