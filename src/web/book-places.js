// What the web reader works out from a book's or comic's manifest (GET
// /books/editions/{id}/manifest.json) and a place in it (the flat Locator the progress API
// keeps): which page or chapter a place names, the place a page or a scroll position makes, and
// which way a key turns the page. No imports, so Node's tests load it as it is.

// The manifest's kind: "pages" for a comic, manga or PDF (Divina), "text" for a book (EPUB),
// "audio" for an audiobook, which the web reader doesn't play.
export function readerKind(manifest) {
  const profile = manifest?.metadata?.conformsTo ?? "";
  if (profile.endsWith("/divina")) return "pages";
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
