// A comic, manga or PDF a page at a time, from its Divina manifest: each page drawn by Melete at
// the size of the screen, the next one fetched ahead. A manga reads right to left when its
// manifest says so: the arrows and the buttons follow the page, so the left arrow goes on.
// Keys: the arrows, Page Up and Page Down, Space, Home and End (keys typed into a field, and
// Space on a button, are theirs); a click on a page's half turns to that side. Every turn says
// "Page 3 of 20" to screen readers.
//
// "Panel by panel" shows a page's panels one after the other, each as large as the screen
// allows, in the order Melete found them (GET /books/editions/{id}/panels/p000.json); a page it
// found none on is shown whole. This browser remembers the choice.

import { api, h } from "/web/lib.js";
import { iconButton } from "/web/icons.js";
import { indexOf, pageKey, pagePlace, panelStep, panelView } from "/web/book-places.js";

// Where this browser keeps whether pages are read panel by panel.
const PANELS_KEY = "melete.reader.panels";

function keptPanels() {
  try {
    return localStorage.getItem(PANELS_KEY) === "on";
  } catch {
    return false;
  }
}

function keepPanels(on) {
  try {
    if (on) localStorage.setItem(PANELS_KEY, "on");
    else localStorage.removeItem(PANELS_KEY);
  } catch {
    // Storage is off: the choice lasts as long as the page.
  }
}

// A page drawn for a box this many device pixels tall, or for a strip (three times taller than
// wide or more) this wide; Melete rounds up to a step of 100. `closer` asks for twice that, for
// showing its panels.
function pageSource(id, page, box, closer) {
  const ratio = (devicePixelRatio || 1) * (closer ? 2 : 1);
  const strip = page.height >= page.width * 3;
  const size = strip ? `width=${Math.ceil(box.width * ratio)}` : `height=${Math.ceil(box.height * ratio)}`;
  return `/api/v1/books/editions/${id}/${page.href}?${size}`;
}

export function pageReader(id, manifest, place, note) {
  const pages = manifest.readingOrder;
  const direction = manifest.metadata.readingProgression === "rtl" ? "rtl" : "ltr";
  let index = place ? indexOf(manifest, place.href) : 0;
  // Reading panel by panel: whether it's on, the page's panels (none until they're here, or when
  // it's shown whole), and the one shown.
  let guided = keptPanels();
  let panels = [];
  let panel = 0;
  const found = new Map();
  const image = h("img", { class: "reader-page", alt: "" });
  const count = h("p", { class: "reader-count", "aria-live": "polite" });
  const slider = h("input", { type: "range", min: "1", max: String(pages.length), step: "1", "aria-label": "Page" });
  const previous = iconButton(direction === "rtl" ? "right" : "left", "Previous page", () => turn(-1), "filled");
  const next = iconButton(direction === "rtl" ? "left" : "right", "Next page", () => turn(1), "filled");
  const stage = h("div", { class: "reader-stage" }, image);
  // In a right-to-left comic, Next sits on the left, where the page turns to.
  const controls = h("div", { class: "reader-controls", dir: direction }, previous, slider, next);
  const ahead = new Image();
  const guide = h("button", { type: "button", class: "quiet", "aria-pressed": String(guided) }, "Panel by panel");

  function box() {
    return { width: stage.clientWidth || innerWidth, height: stage.clientHeight || innerHeight };
  }

  // The panels of page `at`, asked for once; a page whose panels can't be had is shown whole.
  function panelsOf(at) {
    if (!found.has(at)) {
      const file = pages[at].href.replace(/\.jpg$/, ".json");
      found.set(
        at,
        api(`/books/editions/${id}/panels/${file}`).then(
          (answer) => answer.panels,
          () => {
            found.delete(at);
            return [];
          },
        ),
      );
    }
    return found.get(at);
  }

  function say() {
    const page = `Page ${index + 1} of ${pages.length}`;
    count.textContent = panels.length ? `${page}, panel ${panel + 1} of ${panels.length}` : page;
    previous.disabled = index === 0 && panel === 0;
    next.disabled = index === pages.length - 1 && panel >= panels.length - 1;
  }

  // Shows the panel, or the whole page when there's none; `moving` glides there from the last.
  function place(moving = false) {
    image.classList.toggle("gliding", moving);
    if (!panels.length || !image.clientWidth) {
      image.style.transform = "";
      return;
    }
    const view = panelView(
      panels[panel],
      pages[index],
      { width: image.clientWidth, height: image.clientHeight },
      { width: stage.clientWidth, height: stage.clientHeight },
    );
    image.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.scale})`;
  }

  // Finds the page's panels and shows the first, or the last when coming back to the page.
  async function openPanels(last) {
    const at = index;
    const those = guided ? await panelsOf(at) : [];
    if (at !== index || !guided) return;
    panels = those;
    panel = last ? Math.max(0, panels.length - 1) : 0;
    say();
    if (image.complete) place();
    if (at + 1 < pages.length) panelsOf(at + 1);
  }

  // On by a panel, or by a page when its panels are done.
  function turn(by) {
    const to = panelStep(panel, panels.length, by);
    if (to === null) return go(index + by, { last: by < 0 });
    panel = to;
    say();
    place(true);
  }

  function go(to, { quiet = false, last = false } = {}) {
    if (to < 0 || to >= pages.length) return;
    index = to;
    panels = [];
    panel = 0;
    const page = pages[index];
    image.width = page.width;
    image.height = page.height;
    image.src = pageSource(id, page, box(), guided);
    image.alt = `Page ${index + 1} of ${pages.length}`;
    slider.value = String(index + 1);
    slider.setAttribute("aria-valuetext", `Page ${index + 1} of ${pages.length}`);
    say();
    if (index + 1 < pages.length) ahead.src = pageSource(id, pages[index + 1], box(), guided);
    openPanels(last);
    if (!quiet) note(pagePlace(manifest, index));
  }

  image.addEventListener("load", () => place());
  // The window or a line under the page changed the room there is.
  const resized = new ResizeObserver(() => place());
  guide.addEventListener("click", () => {
    guided = !guided;
    keepPanels(guided);
    guide.setAttribute("aria-pressed", String(guided));
    go(index, { quiet: true });
    if (!guided) place(true);
  });
  slider.addEventListener("change", () => go(Number(slider.value) - 1));
  stage.addEventListener("click", (event) => {
    const rect = stage.getBoundingClientRect();
    const left = event.clientX < rect.left + rect.width / 2;
    turn(left === (direction === "rtl") ? 1 : -1);
  });
  const keys = (event) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.target.closest?.("input, select, textarea")) return;
    // Space on a button or link is theirs.
    if (event.key === " " && event.target.closest?.("button, a")) return;
    const action = pageKey(event.key, direction);
    if (!action) return;
    event.preventDefault();
    if (action === "next" || action === "previous") turn(action === "next" ? 1 : -1);
    else go(action === "first" ? 0 : pages.length - 1);
  };

  return {
    el: h("div", { class: "reader-body", dir: direction }, stage, h("div", { class: "reader-foot" }, count, guide, controls)),
    start() {
      document.addEventListener("keydown", keys);
      resized.observe(stage);
      go(index, { quiet: true });
    },
    stop() {
      document.removeEventListener("keydown", keys);
      resized.disconnect();
    },
    goTo(locator) {
      go(indexOf(manifest, locator.href), { quiet: true });
    },
  };
}
