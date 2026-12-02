// Filler on a series' page, for a series its filler data has (its `filler_source`): the viewer's
// own "Skip filler" switch, off until they turn it on, and the credit the data asks for, linking
// its page and licence. With the switch on, Next Up, Play and the player's next episode pass
// over the episodes marked filler; the episodes stay listed and playable, tagged "Filler"
// either way (title-episodes.js).

import { SignedOut, announce, api, h } from "/web/lib.js";
import { signIn } from "/web/page-state.js";
import { creditParts } from "/web/filler-skip.js";

// Null for a series without filler data. `changed()` runs once the switch has been turned, so
// what Play starts can follow it.
export function fillerNote(s, changed) {
  const source = s.filler_source;
  if (!source) return null;
  const said = h("span", { class: "form-result", role: "status" });
  const button = h(
    "button",
    { type: "button", role: "switch", class: "switch", "aria-checked": "false", disabled: true },
    h("span", { class: "switch-track", "aria-hidden": "true" }),
    "Skip filler",
  );
  const uri = `/me/skip-filler/series/${s.id}`;
  api(uri)
    .then((state) => {
      button.setAttribute("aria-checked", String(state.skip_filler));
      button.disabled = false;
    })
    .catch((err) => {
      if (err instanceof SignedOut) return signIn("Your session ended. Sign in again.");
      said.textContent = `Couldn't read whether you skip filler. ${err.message}`;
    });
  button.addEventListener("click", async () => {
    const on = button.getAttribute("aria-checked") !== "true";
    button.disabled = true;
    said.textContent = "";
    try {
      await api(uri, { method: "PUT", body: { skip_filler: on } });
      button.setAttribute("aria-checked", String(on));
      announce(on ? "Filler is skipped: what plays next is the next episode that isn't filler." : "Filler isn't skipped now.");
      changed();
    } catch (err) {
      if (err instanceof SignedOut) return signIn("Your session ended. Sign in again.");
      said.textContent = err.message;
    } finally {
      button.disabled = false;
    }
  });
  const credit = creditParts(source).map((p) => (typeof p === "string" ? p : h("a", { href: p.href, target: "_blank", rel: "noopener noreferrer" }, p.text)));
  return h(
    "div",
    { class: "note filler-note" },
    h("p", {}, h("span", { class: "switch-box" }, button), " ", said),
    h("p", {}, "Only episodes marked filler are passed over; the rest, and any without a mark, play in order. ", ...credit),
  );
}
