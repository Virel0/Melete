// What a guest's page opens with for an invite link in its address (guest-party.js), once the
// server has said whether the invite can still let someone in (`POST /party/invite-check`,
// which never says why not).

// All a dead link shows: no form, no description, nothing about what it was for.
export const DEAD_LINK = "This link doesn't work. Ask for a new one.";

// "join" (the name form) for a usable invite; for one that isn't, "party" when this browser is
// in a party already (a guest coming back by the link they came in by), else "dead".
export function opening(usable, inParty) {
  if (usable) return "join";
  return inParty ? "party" : "dead";
}

// The invite in a page's address (`#/guest/mpi_…`), or null.
export function inviteIn(hash) {
  return hash.match(/^#\/guest\/(mpi_[0-9a-f]+)$/)?.[1] ?? null;
}

// What the guests' own address (guest.js) opens for an address with no invite in it: the
// party's page for someone in one, at its own address ("party" where it is, "move" to it),
// and for anyone else only what a dead link shows, "#/guest" or not.
export function withoutInvite(hash, inParty) {
  if (!inParty) return "dead";
  return hash === "#/guest" ? "party" : "move";
}
