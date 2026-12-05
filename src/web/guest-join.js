// A guest's way into a watch party from an invite link (guest-party.js): the link checked before
// anything is drawn, then the name form for one that can still let them in, the party for a
// guest already in it, or nothing for a dead link. The party's own page is
// guest-party.js's: `joinForm` draws the form and `enter` the party, with the server's clock as
// this browser sees it.

import { api, h, show } from "/web/lib.js";
import { timed } from "/web/party-clock.js";
import { opening } from "/web/guest-invite.js";

// Asks about the invite before drawing anything: the form only for one that can let them in.
export async function openInvite(invite, clock, enter, joinForm) {
  let usable;
  try {
    ({ usable } = await api("/party/invite-check", { method: "POST", body: { invite } }));
  } catch (err) {
    show("", h("p", { class: "status", role: "alert" }, `Couldn't check the link: ${err.message}`));
    return;
  }
  let party = null;
  if (!usable) {
    try {
      party = await timed(clock, () => api("/party"));
    } catch {
      party = null;
    }
  }
  const next = opening(usable === true, party !== null);
  if (next === "join") return joinForm(invite);
  if (next === "party") {
    // The spent link leaves the address bar, as it does on joining.
    history.replaceState(null, "", "/#/guest");
    return enter(party);
  }
  sayDead();
}

// What a link that can't let anyone in shows, and the guests' own address anyone who isn't in a
// party (guest.js): nothing at all, no words, no title, nothing of what it was for. A link of
// today's form isn't even served once it can't (`/g/…`, party_guests.rs); this is for older ones.
export function sayDead() {
  show("");
  document.title = "";
}

// The name this browser gave last time, offered again: only the name, never any access, which
// ends with each party.
const NAME_KEY = "melete-guest-name";

export function keptName() {
  try {
    return localStorage.getItem(NAME_KEY) ?? "";
  } catch {
    return "";
  }
}

// Kept for next time; blocked storage only means the name isn't offered again.
export function keepName(name) {
  try {
    localStorage.setItem(NAME_KEY, name);
  } catch {
    // Nothing to do: the name is only a convenience.
  }
}
