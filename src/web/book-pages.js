// A comic, manga or PDF a page at a time, from its Divina manifest: each page drawn by Melete at
// the size of the screen, the next one fetched ahead. A manga reads right to left when its
// manifest says so: the arrows and the buttons follow the page, so the left arrow goes on.
// Keys: the arrows, Page Up and Page Down, Space, Home and End (keys typed into a field, and
// Space on a button, are theirs); a click on a page's half turns to that side. Every turn says
// "Page 3 of 20" to screen readers.

import { h } from "/web/lib.js";
import { iconButton } from "/web/icons.js";
import { indexOf, pageKey, pagePlace } from "/web/book-places.js";

// A page drawn for a box this many device pixels tall, or for a strip (three times taller than
// wide or more) this wide; Melete rounds up to a step of 100.
function pageSource(id, page, box) {
  const ratio = devicePixelRatio || 1;
  const strip = page.height >= page.width * 3;
  const size = strip ? `width=${Math.ceil(box.width * ratio)}` : `height=${Math.ceil(box.height * ratio)}`;
  return `/api/v1/books/editions/${id}/${page.href}?${size}`;
}

export function pageReader(id, manifest, place, note) {
  const pages = manifest.readingOrder;
  const direction = manifest.metadata.readingProgression === "rtl" ? "rtl" : "ltr";
  let index = place ? indexOf(manifest, place.href) : 0;
  const image = h("img", { class: "reader-page", alt: "" });
  const count = h("p", { class: "reader-count", "aria-live": "polite" });
  const slider = h("input", { type: "range", min: "1", max: String(pages.length), step: "1", "aria-label": "Page" });
  const previous = iconButton(direction === "rtl" ? "right" : "left", "Previous page", () => go(index - 1), "filled");
  const next = iconButton(direction === "rtl" ? "left" : "right", "Next page", () => go(index + 1), "filled");
  const stage = h("div", { class: "reader-stage" }, image);
  // In a right-to-left comic, Next sits on the left, where the page turns to.
  const controls = h("div", { class: "reader-controls", dir: direction }, previous, slider, next);
  const ahead = new Image();

  function box() {
    return { width: stage.clientWidth || innerWidth, height: stage.clientHeight || innerHeight };
  }

  function go(to, { quiet = false } = {}) {
    if (to < 0 || to >= pages.length) return;
    index = to;
    const page = pages[index];
    image.width = page.width;
    image.height = page.height;
    image.src = pageSource(id, page, box());
    image.alt = `Page ${index + 1} of ${pages.length}`;
    count.textContent = `Page ${index + 1} of ${pages.length}`;
    slider.value = String(index + 1);
    slider.setAttribute("aria-valuetext", `Page ${index + 1} of ${pages.length}`);
    previous.disabled = index === 0;
    next.disabled = index === pages.length - 1;
    if (index + 1 < pages.length) ahead.src = pageSource(id, pages[index + 1], box());
    if (!quiet) note(pagePlace(manifest, index));
  }

  slider.addEventListener("change", () => go(Number(slider.value) - 1));
  stage.addEventListener("click", (event) => {
    const rect = stage.getBoundingClientRect();
    const left = event.clientX < rect.left + rect.width / 2;
    go(index + (left === (direction === "rtl") ? 1 : -1));
  });
  const keys = (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.target.closest?.("input, select, textarea")) return;
    // Space on a button or link is theirs.
    if (event.key === " " && event.target.closest?.("button, a")) return;
    const action = pageKey(event.key, direction);
    if (!action) return;
    event.preventDefault();
    go({ next: index + 1, previous: index - 1, first: 0, last: pages.length - 1 }[action]);
  };

  return {
    el: h("div", { class: "reader-body", dir: direction }, stage, h("div", { class: "reader-foot" }, count, controls)),
    start() {
      document.addEventListener("keydown", keys);
      go(index, { quiet: true });
    },
    stop() {
      document.removeEventListener("keydown", keys);
    },
    goTo(locator) {
      go(indexOf(manifest, locator.href), { quiet: true });
    },
  };
}
