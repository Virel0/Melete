// What the web reader works out from a book's or comic's manifest (GET
// /books/editions/{id}/manifest.json) and a place in it (the flat Locator the progress API
// keeps): which page or chapter a place names, the place a page or a scroll position makes, and
// which way a key turns the page. No imports, so Node's tests load it as it is.

// The manifest's kind: "pages" for a comic, manga or PDF (Divina), "strip" for a webtoon, "text" for a book (EPUB),
// "audio" for an audiobook, which the web reader doesn't play.
export function readerKind(manifest) {
  const profile = manifest?.metadata?.conformsTo ?? "";
  if (profile.endsWith("/divina")) return manifest.metadata.layout === "scrolled" ? "strip" : "pages";
  if (profile.endsWith("/epub")) return "text";
  if (profile.endsWith("/audiobook")) return "audio";
  return null;
}

// The index of the resource `href` names in the reading order, or 0 when it names none.
export function indexOf(manifest, href) {
  const found = (manifest?.readingOrder ?? []).findIndex((r) => r.href === href);
  return found < 0 ? 0 : found;
}

// A comic's place on page `index` of `count`: through the comic, the last page counts as the end.
export function pagePlace(manifest, index) {
  const count = manifest.readingOrder.length;
  const chapter = [...(manifest.toc ?? [])].reverse().find((c) => c.start <= index);
  return {
    href: manifest.readingOrder[index].href,
    progression: 0,
    totalProgression: count ? (index + 1) / count : 0,
    title: chapter?.title ?? null,
    text: null,
  };
}

// A webtoon's place `progression` (0 to 1) down page `index`: through the whole by height, as the
// pages are all as wide.
export function stripPlace(manifest, index, progression) {
  const tall = manifest.readingOrder.map((page) => page.height / page.width);
  const all = tall.reduce((sum, t) => sum + t, 0);
  const before = tall.slice(0, index).reduce((sum, t) => sum + t, 0);
  const through = clamp(progression);
  return {
    ...pagePlace(manifest, index),
    progression: through,
    totalProgression: all ? clamp((before + through * tall[index]) / all) : 0,
  };
}

// A book's place `progression` (0 to 1) through chapter `index`, its share of the whole by words.
export function textPlace(manifest, index, progression, text = null) {
  const toc = manifest.toc ?? [];
  const words = toc.reduce((sum, c) => sum + c.words, 0);
  const before = toc.slice(0, index).reduce((sum, c) => sum + c.words, 0);
  const through = clamp(progression);
  const total = words ? (before + through * (toc[index]?.words ?? 0)) / words : (index + through) / Math.max(1, toc.length);
  return {
    href: manifest.readingOrder[index].href,
    progression: through,
    totalProgression: clamp(total),
    title: toc[index]?.title ?? null,
    // By characters, not UTF-16 units: half an emoji is a lone surrogate the API refuses.
    text: text ? Array.from(text).slice(0, 200).join("") : null,
  };
}

function clamp(n) {
  return Number.isFinite(n) ? Math.min(1, Math.max(0, n)) : 0;
}

// What a key does in a page reader: "next", "previous", "first", "last" or null. The arrows
// follow the page: in a right-to-left comic the left arrow goes on.
export function pageKey(key, direction) {
  const rtl = direction === "rtl";
  switch (key) {
    case "ArrowRight":
      return rtl ? "previous" : "next";
    case "ArrowLeft":
      return rtl ? "next" : "previous";
    case "PageDown":
    case " ":
      return "next";
    case "PageUp":
      return "previous";
    case "Home":
      return "first";
    case "End":
      return "last";
    default:
      return null;
  }
}

// A paragraph's text as runs, italic or not: the API marks italics with U+0001 before and U+0002
// after.
export function runs(text) {
  const out = [];
  let italic = false;
  let current = "";
  for (const c of text ?? "") {
    if (c === "\u0001" || c === "\u0002") {
      if (current) out.push({ text: current, italic });
      current = "";
      italic = c === "\u0001";
    } else {
      current += c;
    }
  }
  if (current) out.push({ text: current, italic });
  return out;
}

// Where a page's image goes to show one of its panels as large as the reader leaves room for,
// with a little of what's around it: scaled from its top left corner, then moved. `page` is the
// size its panels are placed on, `shown` the image's size when whole (in the middle of the
// stage), `stage` the room there is. At most four times as large: a small panel stays sharp.
export function panelView(panel, page, shown, stage) {
  const k = shown.width / page.width;
  const room = 0.96;
  const scale = Math.min(4, (stage.width * room) / (panel.width * k), (stage.height * room) / (panel.height * k));
  return {
    scale,
    x: shown.width / 2 - scale * k * (panel.x + panel.width / 2),
    y: shown.height / 2 - scale * k * (panel.y + panel.height / 2),
  };
}

// The panel `by` steps from `panel` on a page with `count` of them, or null when the page turns.
export function panelStep(panel, count, by) {
  const to = panel + by;
  return to >= 0 && to < count ? to : null;
}

// The minutes left at the reader's own speed (`pace`, from GET /books/editions/{id}/pace) from a
// `place` in resource `index`: in the chapter (null when it has no words of its own) and in all
// of it. Null until Melete knows how fast they read.
export function minutesLeft(pace, manifest, index, place) {
  if (!pace?.perMinute) return null;
  const at = (units, through) => Math.ceil((units * (1 - clamp(through))) / pace.perMinute);
  const words = pace.unit === "words" ? manifest.toc?.[index]?.words : null;
  return { chapter: words == null ? null : at(words, place.progression), all: at(pace.total, place.totalProgression) };
}

// The chapters moods are set for, as rows: each chapter with the mood that starts with it, if any,
// and how many more start inside it. A comic without chapters is one row.
export function moodRows(manifest, moods) {
  const toc = (manifest.toc ?? []).length ? manifest.toc : [{ href: manifest.readingOrder[0].href, title: "All of it" }];
  const starts = toc.map((c) => indexOf(manifest, c.href));
  const rows = toc.map((c) => {
    const own = moods.find((m) => m.href === c.href && m.block === 0);
    return { href: c.href, title: c.title, mood: own?.mood ?? null, intensity: own?.intensity ?? 2, scenes: 0 };
  });
  for (const m of scenes(rows, moods)) {
    const at = indexOf(manifest, m.href);
    const row = rows[starts.findLastIndex((start) => start <= at)];
    if (row) row.scenes += 1;
  }
  return rows;
}

// The moods that start somewhere inside a chapter.
const scenes = (rows, moods) => moods.filter((m) => m.block > 0 || !rows.some((r) => r.href === m.href));

// Every mood as the API keeps them: those chosen in `rows`, and the scenes in `moods` as they were.
export function moodsOf(rows, moods) {
  const chosen = rows.filter((r) => r.mood).map((r) => ({ href: r.href, block: 0, mood: r.mood, intensity: r.intensity }));
  return [...chosen, ...scenes(rows, moods)];
}
