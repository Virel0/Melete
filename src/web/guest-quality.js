// A watch party guest's own quality (guest-party.js): Auto, to fit their connection, or lower
// than the party allows by hand. Kept in this browser for next time.

import { h } from "/web/lib.js";
import { AUTO } from "/web/auto-quality.js";

export const QUALITIES = [
  [AUTO, "Auto"],
  [null, "As good as the party allows"],
  [8_000_000, "8 Mbps (1080p)"],
  [4_000_000, "4 Mbps (720p)"],
  [2_000_000, "2 Mbps (720p)"],
  [1_000_000, "1 Mbps (720p)"],
];
const QUALITY_KEY = "melete-guest-quality";

// Auto when none is kept or storage is off, null for as good as the party allows; a kept limit
// only when it's one of `rungs`.
export function keptQuality(rungs) {
  try {
    const kept = localStorage.getItem(QUALITY_KEY);
    if (kept === "best") return null;
    return rungs.find((bits) => bits === Number(kept)) ?? AUTO;
  } catch {
    return AUTO;
  }
}

// The picker, showing `chosen`; `choose(next)` hears each choice, once it's kept.
export function qualityPick(chosen, choose) {
  const pick = h("select", { id: "guest-quality" }, QUALITIES.map(([bits, label]) => h("option", { value: String(bits ?? ""), selected: bits === chosen }, label)));
  pick.addEventListener("change", () => {
    const next = pick.value === AUTO ? AUTO : pick.value ? Number(pick.value) : null;
    try {
      if (next === AUTO) localStorage.removeItem(QUALITY_KEY);
      else localStorage.setItem(QUALITY_KEY, next === null ? "best" : String(next));
    } catch {
      // Not kept: it still applies now.
    }
    choose(next);
  });
  return h("div", { class: "field" }, h("label", { for: pick.id }, "Your quality"), pick);
}
