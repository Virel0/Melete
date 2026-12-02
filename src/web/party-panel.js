// The Together panel beside the player (watch-together.js): opening one of your watch parties
// on what plays here; or the party's code, who's in it, its guests and links, Leave and End; and
// joining with a code, for the Watch parties page. `t` is watch-together.js's party: what it
// reads (`party()`, `me()`, `onParty()`, `hostHere()`, `here()`) and does (`took`, `ended`,
// `refresh`, `timed`).

import { SignedOut, announce, api, h } from "/web/lib.js";
import { guestsPart } from "/web/party-guests.js";
import { partyHref } from "/web/watch-together.js";

// The caps a host may hold guests' streams to, in bits a second; none is the first.
const CAPS = [
  [null, "As everyone's"],
  [4_000_000, "4 Mbps (720p)"],
  [8_000_000, "8 Mbps (1080p)"],
  [20_000_000, "20 Mbps (4K)"],
];

function failed(err, said, ctx) {
  if (err instanceof SignedOut) return ctx.signedOut();
  said.textContent = err.message;
}

// Not in a watch party: open one of yours on what plays here. Making one, and joining someone
// else's, are on the Watch parties page.
function openPart(ctx, t) {
  const box = h("div", { class: "together" }, h("p", { class: "status" }, "Loading your watch parties…"));
  const page = () => h("a", { href: "#/together" }, "Watch parties");
  api("/parties")
    .then((parties) => {
      const mine = parties.filter((p) => p.you_made_it && !p.session);
      if (!mine.length) {
        box.replaceChildren(h("p", { class: "note" }, "Watch this with others in step, keeping your place together for next time: make a party under ", page(), ", then open it here. To join someone else's, see ", page(), "."));
        return;
      }
      const pick = h("select", { id: "party-pick" }, mine.map((p) => h("option", { value: String(p.id) }, p.name)));
      const cap = h("select", { id: "party-guest-cap" }, CAPS.map(([, label], i) => h("option", { value: String(i) }, label)));
      const said = h("p", { class: "note", role: "status" });
      const open = h("button", { type: "button" }, "Open the party here");
      open.addEventListener("click", async () => {
        open.disabled = true;
        const { file_id, position_ms } = t.here();
        try {
          const body = { file_id, position_ms, guest_max_bitrate: CAPS[Number(cap.value)][0] };
          t.took(await t.timed(() => api(`/parties/${pick.value}/session`, { method: "POST", body })));
          const party = t.party();
          announce(`${party.party?.name ?? "The party"} is open. Its code is ${party.code.split("").join(" ")}. Press play when everyone's in.`);
        } catch (err) {
          failed(err, said, ctx);
          open.disabled = false;
        }
      });
      box.replaceChildren(
        h("p", { class: "note" }, "Watch this with others in step: anyone in it can play, pause and seek, each with their own audio and subtitles, and the party keeps where you got to."),
        h("div", { class: "field" }, h("label", { for: pick.id }, "Party"), pick),
        h("div", { class: "field" }, h("label", { for: cap.id }, "Guests' quality"), cap),
        open,
        said,
        h("p", { class: "note" }, "To join someone else's, see ", page(), "."),
      );
    })
    .catch((err) => (err instanceof SignedOut ? ctx.signedOut() : box.replaceChildren(h("p", { class: "error" }, err.message))));
  return [box];
}

// The Together panel: opening one of your parties here; or the party's code, who's in it, its
// guests and links, leave and end.
export function panelBody(ctx, t) {
  const party = t.party();
  if (!party) return openPart(ctx, t);
  // Each person with what they are and how they are: host, you, catching up.
  const waits = party.waiting ?? [];
  const person = (name, notes, ...rest) =>
    h("li", {}, h("span", { class: "party-initial", "aria-hidden": "true" }, name.slice(0, 1).toUpperCase()), h("span", { class: "who" }, name, notes.length ? h("small", {}, notes.join(", ")) : null), ...rest);
  const members = party.members.map((m) => person(m.username, [m.username === party.host ? "host" : null, m.you ? "you" : null, waits.includes(m.username) ? "catching up" : null].filter(Boolean)));
  const leave = h("button", { type: "button", class: "quiet" }, "Leave");
  leave.addEventListener("click", async () => {
    await api(`/watch-parties/${party.id}/leave`, { method: "POST" }).catch(() => {});
    t.ended("You left the watch party. The video goes on here.");
  });
  const end = t.hostHere() || t.me()?.is_admin ? h("button", { type: "button", class: "quiet" }, "End for everyone") : null;
  end?.addEventListener("click", async () => {
    await api(`/watch-parties/${party.id}`, { method: "DELETE" }).catch(() => {});
    t.ended("You ended the watch party for everyone.");
  });
  return [
    party.party ? h("p", {}, h("a", { href: `#/together/${party.party.id}` }, party.party.name)) : null,
    h("p", { class: "party-code-line" }, "Code ", h("strong", { class: "party-code" }, party.code)),
    h("p", { class: "note" }, t.onParty() ? "Others join with this code under Watch parties." : h("a", { href: partyHref(party) }, "Back to what the party is watching")),
    h("h3", {}, "In the party"),
    h("ul", { class: "party-people" }, members),
    guestsPart(ctx, party, person, t.refresh),
    h("div", { class: "form-actions" }, leave, end),
  ];
}

// Joining with a code: the party's file opens and plays where the party is.
export function joinFormWith(ctx, t) {
  const input = h("input", { id: "party-code", autocomplete: "off", spellcheck: "false", maxlength: "9", placeholder: "ABC123" });
  const said = h("p", { class: "note", role: "status" });
  const form = h("form", { class: "search-row", novalidate: true }, h("label", { for: input.id }, "Join with a code"), input, h("button", { type: "submit", class: "quiet" }, "Join"));
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      t.took(await t.timed(() => api("/watch-parties/join", { method: "POST", body: { code: input.value } })));
      announce(`Joined ${t.party().host}'s watch party`);
      location.hash = partyHref(t.party());
    } catch (err) {
      failed(err, said, ctx);
    }
  });
  return h("div", {}, form, said);
}
