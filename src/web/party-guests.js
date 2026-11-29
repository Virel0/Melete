// A watch party's guests, in the player's Together panel (watch-together.js): who's in by link,
// Send away for each, and links that let one to five people in. A link stops working once used
// up, past its day, or when the party ends; the party lists each link and who came in by it.
//
// - guestsPart(ctx, party, person, refresh): the panel's part for `party`, each guest drawn by
//   `person(name, notes, ...rest)`; `refresh` gets the party again after sending one away.

import { SignedOut, announce, api, h, plural } from "/web/lib.js";
import { tunnelInvite } from "/web/party-tunnel.js";

// The invite link made last, kept while the panel is drawn again for the party's changes.
let invited = null;

const letsIn = (people) => (people === 1 ? "one person" : `${people} people`);

// The link maker: how many it lets in, Make a link, and the link made last with Copy.
function linkMaker(ctx, party, said) {
  const link = h("div", { class: "invite-link" });
  const showLink = () => {
    if (invited?.party !== party.id) return;
    const field = h("input", { id: "invite-url", readonly: true, value: invited.url, "aria-label": "Invite link" });
    const copy = h("button", { type: "button", class: "quiet" }, "Copy");
    const lets = `It lets ${letsIn(invited.people)} in, once each, within a day.`;
    copy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(invited.url);
        said.textContent = `Copied. ${lets}`;
      } catch {
        field.select();
        said.textContent = `Select the link and copy it. ${lets}`;
      }
    });
    link.replaceChildren(field, copy);
    said.textContent = invited.note;
  };
  const people = h("select", { id: "invite-people" }, [1, 2, 3, 4, 5].map((n) => h("option", { value: String(n) }, letsIn(n))));
  const invite = h("button", { type: "button", class: "quiet" }, invited?.party === party.id ? "Another link" : "Make a link");
  invite.addEventListener("click", async () => {
    invite.disabled = true;
    try {
      const made = await api(`/watch-parties/${party.id}/invites`, { method: "POST", body: { people: Number(people.value) } });
      const lets = `It lets ${letsIn(made.people)} in, once each, within a day, to this party alone, and stops when the party ends.`;
      invited = {
        party: party.id,
        people: made.people,
        url: made.link ?? `${location.origin}${made.path}`,
        note: made.link
          ? `Send this to those you're inviting. ${lets}`
          : `Send this to those you're inviting. ${lets} It begins with this page's address; set the address guests reach Melete at under Outside services, Watch party guests.`,
      };
      showLink();
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
    } finally {
      invite.disabled = false;
    }
  });
  showLink();
  return { field: h("div", { class: "field" }, h("label", { for: people.id }, "A new link lets in"), people), invite, link };
}

// What a guest sees: an invite of its own, opened in a new tab as a guest would (a guest's pass
// is apart from this sign-in, so it works in this browser).
function previewButton(ctx, party, said) {
  const preview = h("button", { type: "button", class: "quiet" }, "Open as a guest");
  preview.addEventListener("click", async () => {
    preview.disabled = true;
    try {
      const made = await api(`/watch-parties/${party.id}/invites`, { method: "POST" });
      window.open(`${location.origin}${made.path}`, "_blank", "noopener");
      said.textContent = "Opened as a guest in a new tab; it joins the party under the name you give. Send it away from here when you're done.";
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
    } finally {
      preview.disabled = false;
    }
  });
  return preview;
}

// Guests with no account, by the link each came in through, Send away for each, and a link to
// let more in.
export function guestsPart(ctx, party, person, refresh) {
  const said = h("p", { class: "note", role: "status" });
  const guestItem = (g) => {
    const away = h("button", { type: "button", class: "tertiary", "aria-label": `Send ${g.name} away` }, "Send away");
    away.addEventListener("click", async () => {
      away.disabled = true;
      try {
        await api(`/watch-parties/${party.id}/guests/${g.id}`, { method: "DELETE" });
        announce(`${g.name} was sent away.`);
        refresh();
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        said.textContent = err.message;
        away.disabled = false;
      }
    });
    return person(g.name, ["guest", (party.waiting ?? []).includes(g.name) ? "catching up" : null].filter(Boolean), away);
  };
  // Each link with who came in by it, and how many more it lets in.
  const guests = party.guests ?? [];
  const links = (party.links ?? []).map((l, i) => {
    const came = guests.filter((g) => g.link === l.id);
    const left = l.open ? `${l.admits - l.admitted} more can come in` : "used up or ended";
    const by = l.made_by ? `, made by ${l.made_by}` : "";
    return h("li", {}, h("p", {}, `Link ${i + 1}${by}: ${plural(l.admitted, "person", "people")} came in, ${left}`), came.length ? h("ul", { class: "party-people" }, came.map(guestItem)) : null);
  });
  // Guests whose link was taken back since.
  const unlinked = guests.filter((g) => !(party.links ?? []).some((l) => l.id === g.link));
  const maker = linkMaker(ctx, party, said);
  const tunnel = tunnelInvite(party, ctx, said);
  return h(
    "div",
    { class: "party-guests" },
    links.length ? [h("h3", {}, "Guests' links"), h("ul", { class: "party-links" }, links)] : null,
    unlinked.length ? h("ul", { class: "party-people" }, unlinked.map(guestItem)) : null,
    maker.field,
    h("div", { class: "form-actions" }, maker.invite, tunnel.button, previewButton(ctx, party, said)),
    maker.link,
    tunnel.box,
    said,
  );
}
