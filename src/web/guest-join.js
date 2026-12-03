// A guest's way into a watch party from an invite link (guest-party.js): the link checked before
// anything is drawn, then the name form for one that can still let them in, the party for a
// guest already in it, or one line for a dead link (guest-invite.js). The party's own page is
// guest-party.js's: `joinForm` draws the form and `enter` the party, with the server's clock as
// this browser sees it.

import { api, h, show } from "/web/lib.js";
import { timed } from "/web/party-clock.js";
import { DEAD_LINK, opening } from "/web/guest-invite.js";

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
    history.replaceState(null, "", "#/guest");
    return enter(party);
  }
  sayDead();
}

// All a link that can't let anyone in shows (guest-invite.js), and all the guests' own address
// shows anyone who isn't in a party (guest.js).
export function sayDead() {
  show("", h("p", { class: "status", role: "status" }, DEAD_LINK));
  document.title = DEAD_LINK;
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
