// What becomes of a book, audiobook or comic just asked for, said under it while the page is
// open: that it's being searched for, then how the search went. Everything after that is under
// Your requests.

import { SignedOut, api, h } from "/web/lib.js";
import { stepBar } from "/web/progress.js";

const EVERY = 2500;
// About ten minutes: a search asks each indexer in turn, and some answer slowly.
const TRIES = 240;

const wait = (ms) => new Promise((done) => setTimeout(done, ms));

// Whether there's nothing new to say yet: approved, and its first search is still going.
export function stillSearching(request) {
  const p = request.progress;
  return request.state === "approved" && p?.step === "searching" && /^(searching for it now|waiting for its first search)/.test(p.message ?? "");
}

// A box that follows `asked` (a request as it was answered), or null when there's nothing to
// follow because it waits for an admin.
export function followAsked(ctx, asked) {
  if (asked.state !== "approved" || !asked.progress) return null;
  const box = h("div", { class: "asked-now", role: "status" }, stepBar(asked.progress));
  const go = async () => {
    let request = asked;
    for (let tries = 0; tries < TRIES && stillSearching(request); tries++) {
      await wait(EVERY);
      if (!ctx.current() || !box.isConnected) return;
      try {
        request = await api(`/requests/${asked.id}`);
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        continue;
      }
      if (!stillSearching(request) && request.progress) box.replaceChildren(stepBar(request.progress));
    }
  };
  // Once it's in the page.
  setTimeout(go, 0);
  return box;
}
