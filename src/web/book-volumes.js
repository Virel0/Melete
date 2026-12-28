// A comic's volumes in words: what's typed when asking for some ("1-3, 5", "5+"), read into
// what the request sends, and what a request or a wanted series asks for, said back.

const NUMBER = /^\d{1,4}(\.\d{1,2})?$/;
const MOST = 500;

// "" → { } (all of it); "5+" → { from_volume: "5" }; "1-3, 5, 7.5" → { volumes: [...] }; or
// { error } in words for the one typing it. A range is of whole numbers, smaller one first.
export function volumesAsked(text) {
  const t = text.trim();
  if (!t) return {};
  const from = /^(\S+)\s*\+$/.exec(t);
  if (from) return NUMBER.test(from[1]) ? { from_volume: from[1] } : { error: `“${from[1]}” isn't a volume number.` };
  const volumes = [];
  for (const part of t.split(/[,\s]+/).filter(Boolean)) {
    const range = /^(\d{1,4})-(\d{1,4})$/.exec(part);
    if (range) {
      const [low, high] = [Number(range[1]), Number(range[2])];
      if (low >= high) return { error: `In “${part}”, put the smaller volume first.` };
      if (high - low >= MOST) return { error: `Ask for at most ${MOST} volumes at once.` };
      for (let n = low; n <= high; n += 1) volumes.push(String(n));
    } else if (NUMBER.test(part)) {
      volumes.push(part);
    } else {
      return { error: `“${part}” isn't a volume number or a range like 1-3.` };
    }
  }
  const once = [...new Set(volumes)];
  return once.length > MOST ? { error: `Ask for at most ${MOST} volumes at once.` } : { volumes: once };
}

// What a comic request asks for: "Volumes 1, 2 and 5", "From volume 5 on", "All volumes".
export function volumesSaid({ volumes, from_volume: from }) {
  if (volumes?.length) {
    if (volumes.length === 1) return `Volume ${volumes[0]}`;
    return `Volumes ${volumes.slice(0, -1).join(", ")} and ${volumes.at(-1)}`;
  }
  return from ? `From volume ${from} on` : "All volumes";
}

// A comic's place in its series: a hash and the number for a volume; a single chapter's starts with c.
export function comicNumber(number) {
  if (!number) return null;
  return number.startsWith("c") ? `Chapter ${number.slice(1)}` : `#${number}`;
}
