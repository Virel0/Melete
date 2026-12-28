// A webtoon as one long strip, from its Divina manifest: its pages one under the other with
// nothing between them, each fetched as it nears the screen, in the width there is. The place is
// where the middle of the screen is down the strip.

import { h } from "/web/lib.js";
import { indexOf, stripPlace } from "/web/book-places.js";

// The widest a strip is shown, in CSS pixels: it's drawn for a phone.
const WIDEST = 800;

export function stripReader(id, manifest, place, note) {
  const pages = manifest.readingOrder;
  // Scrolling done here (opening at a place) isn't reading: ignored until this time.
  let still = Infinity;
  let opening = 0;
  const count = h("p", { class: "reader-count", "aria-live": "polite" });
  // Every size is known, so nothing moves as the pages come in.
  const images = pages.map((page, i) =>
    h("img", { width: page.width, height: page.height, alt: `Page ${i + 1} of ${pages.length}`, loading: "lazy" }),
  );
  const strip = h("div", { class: "reader-strip" }, images);

  // The page the middle of the screen is on, and how far down it.
  function reached() {
    const middle = innerHeight / 2;
    const rects = images.map((image) => image.getBoundingClientRect());
    const found = rects.findIndex((rect) => rect.bottom > middle);
    const index = found < 0 ? pages.length - 1 : found;
    // At the end, the last page's foot is all there is left to see.
    if (rects[pages.length - 1].bottom <= innerHeight) return { index: pages.length - 1, through: 1 };
    return { index, through: (middle - rects[index].top) / rects[index].height };
  }

  function say(index) {
    const words = `Page ${index + 1} of ${pages.length}`;
    if (count.textContent !== words) count.textContent = words;
  }

  function goTo(locator) {
    const index = locator ? indexOf(manifest, locator.href) : 0;
    still = Infinity;
    if (locator) {
      const rect = images[index].getBoundingClientRect();
      window.scrollTo(0, scrollY + rect.top + rect.height * locator.progression - innerHeight / 2);
    }
    say(index);
    still = performance.now() + 500;
  }

  const scrolled = () => {
    if (performance.now() < still) return;
    const { index, through } = reached();
    say(index);
    note(stripPlace(manifest, index, through));
  };

  return {
    el: h("div", { class: "reader-body" }, strip, h("div", { class: "reader-foot" }, count)),
    start() {
      const width = Math.ceil(Math.min(strip.clientWidth || innerWidth, WIDEST) * (devicePixelRatio || 1));
      images.forEach((image, i) => {
        image.src = `/api/v1/books/editions/${id}/${pages[i].href}?width=${width}`;
      });
      addEventListener("scroll", scrolled, { passive: true });
      // The app takes a new page to its top once it's open; the place comes after that.
      opening = requestAnimationFrame(() => goTo(place));
    },
    stop() {
      cancelAnimationFrame(opening);
      removeEventListener("scroll", scrolled);
    },
    goTo,
  };
}
