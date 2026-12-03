// The page a way in for watch party guests alone serves (guest.html), in place of the
// household's: a guest's page (guest-party.js) and nothing else, whatever the address says.
// An invite link (`#/guest/mpi_…`) opens as it does anywhere; any other address takes a guest
// still in a party back to it, and shows anyone else only what a dead link shows, `#/guest`
// included (guest-invite.js).

import { api, h, show } from "/web/lib.js";
import { inviteIn, withoutInvite } from "/web/guest-invite.js";
import { sayDead } from "/web/guest-join.js";
import { guestPage } from "/web/guest-party.js";

async function open() {
  if (inviteIn(location.hash)) return guestPage();
  let inParty = false;
  try {
    await api("/party");
    inParty = true;
  } catch (err) {
    // No answer at all: said as it is, rather than calling a link dead that may not be.
    if (err.unanswered) return show("", h("p", { class: "status", role: "alert" }, err.message));
  }
  const next = withoutInvite(location.hash, inParty);
  if (next === "dead") return sayDead();
  if (next === "party") return guestPage();
  // Back to the party, by the address its page goes by (hashchange, below).
  location.replace("#/guest");
}

addEventListener("hashchange", open);
document.querySelector(".skip").addEventListener("click", (event) => {
  // A plain #main link would change the address.
  event.preventDefault();
  document.getElementById("main").focus();
});
open();
