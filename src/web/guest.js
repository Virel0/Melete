// The page a way in for watch party guests alone serves (guest.html), in place of the
// household's: a guest's page (guest-party.js) and nothing else, whatever the address says.
// An invite link (`#/guest/mpi_…`) opens as it does anywhere; any other address takes a guest
// still in a party back to it, and shows anyone else only what a dead link shows.

import { api } from "/web/lib.js";
import { sayDead } from "/web/guest-join.js";
import { guestPage } from "/web/guest-party.js";

async function open() {
  if (location.hash.startsWith("#/guest")) return guestPage();
  try {
    await api("/party");
  } catch {
    return sayDead();
  }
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
