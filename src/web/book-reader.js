// The web reader (#/books/{id}): opens a book or comic at your place and keeps it. Comics, manga
// and PDFs are read a page at a time (book-pages.js), webtoons scrolled (book-strip.js), books a chapter at a time as the blocks
// the API serves (book-text.js), so what shows here is what the reader apps get. Your place is
// written through the progress API a moment after it changes and as you leave; the newest place
// wins, and when another device has kept a newer one, the reader says so and offers to go there.

import { SignedOut, api, h, show } from "/web/lib.js";
import { emptyState, failed, placeholders } from "/web/page-parts.js";
import { shortTime } from "/web/stats-figures.js";
import { minutesLeft, readerKind } from "/web/book-places.js";
import { pageReader } from "/web/book-pages.js";
import { stripReader } from "/web/book-strip.js";
import { textReader } from "/web/book-text.js";

// How this browser names itself in your places.
const DEVICE = "Web reader";
// How long a place waits before it's written: turning pages quickly writes once.
const QUIET_MS = 2000;

// Writes places for edition `id`: `note` keeps the latest and writes it once things are quiet,
// `flush` writes it now (`leaving` lets the write finish after the page is gone). `newer` is
// called with the place kept when another device's is newer.
function keeper(id, newer) {
  let pending = null;
  let timer = null;
  const write = async (place, leaving) => {
    try {
      const answer = await api(`/books/editions/${id}/progress`, {
        method: "PUT",
        body: { ...place, updated: Date.now(), device: DEVICE },
        keepalive: leaving,
      });
      if (answer && !answer.saved) newer(answer.locator);
    } catch (err) {
      // A place that couldn't be written is written with the next one; a session that ended
      // is the page's to notice on its next request.
      if (!(err instanceof SignedOut)) console.warn("couldn't keep the place", err);
    }
  };
  const flush = (leaving = false) => {
    clearTimeout(timer);
    if (pending) write(pending, leaving);
    pending = null;
  };
  return {
    note(place) {
      pending = place;
      clearTimeout(timer);
      timer = setTimeout(flush, QUIET_MS);
    },
    flush,
  };
}

// The line that says another device has a newer place, with a way there.
function newerNotice(goTo) {
  const notice = h("div", { class: "reader-notice", role: "status", hidden: true });
  return {
    el: notice,
    show(locator) {
      const where = locator.title ? ` (${locator.title})` : "";
      const button = h("button", { type: "button", class: "quiet" }, "Go there");
      button.addEventListener("click", () => {
        notice.hidden = true;
        goTo(locator);
      });
      notice.replaceChildren(h("p", {}, `${locator.device ?? "Another device"} has a newer place${where}.`), button);
      notice.hidden = false;
    },
  };
}

// The line that says how long is left at your own reading speed: empty until it's known.
function leftLine(id, manifest) {
  const el = h("p", { class: "reader-left hint" });
  let pace = null;
  let at = null;
  const say = () => {
    const left = at && minutesLeft(pace, manifest, manifest.readingOrder.findIndex((r) => r.href === at.href), at);
    if (!left) return;
    const parts = [
      left.chapter ? `${shortTime(left.chapter)} left in this chapter` : null,
      left.all ? `${shortTime(left.all)} ${left.chapter ? "in the book" : "left"}` : null,
    ].filter(Boolean);
    el.textContent = parts.length ? `About ${parts.join(", ")}` : "";
  };
  return {
    el,
    at(place) {
      at = place;
      say();
    },
    // A book read before its words were counted has none: the line stays empty.
    load: () => api(`/books/editions/${id}/pace`).then((answer) => {
      pace = answer;
      say();
    }, () => {}),
  };
}

export async function bookReader(id, ctx) {
  show("Reading", placeholders("the book", { kind: "lines" }));
  let manifest, place;
  try {
    [manifest, place] = await Promise.all([
      api(`/books/editions/${id}/manifest.json`),
      api(`/books/editions/${id}/progress`).catch((err) => (err.status === 404 ? null : Promise.reject(err))),
    ]);
  } catch (err) {
    if (!ctx.current()) return;
    if (err.status && err.status !== 404) {
      return show("Reading", failed("the book", err, () => bookReader(id, ctx)));
    }
    throw err;
  }
  if (!ctx.current()) return;
  const kind = readerKind(manifest);
  const back = h("a", { class: "button tertiary", href: "#/books" }, "Books");
  const open = { pages: pageReader, strip: stripReader, text: textReader }[kind];
  if (!open) {
    return show(manifest.metadata.title, back, h("h1", {}, manifest.metadata.title), emptyState("This plays in the reader app; the web reader shows books and comics."));
  }
  const notice = newerNotice((locator) => reader.goTo(locator));
  const left = leftLine(id, manifest);
  const places = keeper(id, (locator) => notice.show(locator));
  const reader = open(id, manifest, place, (at) => {
    places.note(at);
    left.at(at);
  });
  ctx.onLeave(() => {
    reader.stop();
    places.flush(true);
  });
  const leave = () => places.flush(true);
  addEventListener("pagehide", leave);
  ctx.onLeave(() => removeEventListener("pagehide", leave));
  show(
    manifest.metadata.title,
    h(
      "div",
      { class: `reader ${kind}` },
      h("div", { class: "reader-head" }, back, h("h1", { class: "clip" }, manifest.metadata.title), ctx.admin ? h("a", { class: "button tertiary", href: `#/books/${id}/moods` }, "Moods") : null),
      notice.el,
      reader.el,
      left.el,
    ),
  );
  reader.start();
  left.at(place ?? { href: manifest.readingOrder[0].href, progression: 0, totalProgression: 0 });
  left.load();
}
