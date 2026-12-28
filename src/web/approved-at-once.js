// Manage → System → Approved at once: whose requests go straight through, and for which kinds,
// everyone in one table; and why a request that should have gone through still waits, shown on
// its row wherever it's listed.

import { group } from "/web/forms.js";
import { SignedOut, api, h } from "/web/lib.js";

// The kinds, in the order the API lists them.
export const AT_ONCE = [
  ["movies", "Movies"],
  ["series", "Series"],
  ["anime", "Anime"],
  ["music", "Music"],
  ["books", "Books"],
  ["audiobooks", "Audiobooks"],
  ["comics", "Comics"],
  ["manga", "Manga"],
];
const BOOKS = ["books", "audiobooks", "comics", "manga"];

// The Manage service whose "Where they go" page places a request.
const placedBy = (service) => (BOOKS.includes(service) ? "books" : service);

// What to send for `user` once `service` ("all" for every kind) is ticked or not.
export function changed(user, service, on) {
  if (service === "all") return { requests_approved: on };
  return { approved_services: AT_ONCE.map(([key]) => key).filter((key) => (key === service ? on : user.approved_services.includes(key))) };
}

export async function approvedAtOnce(ctx) {
  const { users } = await api("/requests/settings");
  if (!ctx.current()) return [];
  const said = h("p", { class: "flash", role: "status", hidden: true });
  const tell = (message) => {
    said.textContent = message;
    said.hidden = false;
  };
  const rows = [...users].sort((a, b) => Number(a.is_admin) - Number(b.is_admin)).map((user) => personRow(ctx, user, tell));
  const others = users.some((u) => !u.is_admin);
  return [
    group(
      "Whose requests skip the wait",
      h(
        "p",
        { class: "note" },
        "A ticked kind is approved as soon as it's asked for, and looked for at once; the rest wait for an admin. “Everything” also covers kinds added later.",
      ),
      others ? null : h("p", { class: "note" }, "Everyone here is an admin so far, so every request goes straight through."),
      said,
      h(
        "div",
        { class: "stacks" },
        h(
          "table",
          { class: "data at-once" },
          h("thead", {}, h("tr", {}, h("th", { scope: "col" }, "Person"), h("th", { scope: "col" }, "Everything"), AT_ONCE.map(([, name]) => h("th", { scope: "col" }, name)))),
          h("tbody", {}, rows),
        ),
      ),
    ),
  ];
}

// One person: a box for everything and one for each kind, saved as they're ticked. An admin's are
// words, as theirs always go through.
function personRow(ctx, user, tell) {
  if (user.is_admin) {
    return h("tr", {}, h("th", { scope: "row" }, user.username), h("td", { colspan: AT_ONCE.length + 1 }, "Always, as an admin"));
  }
  const boxes = new Map();
  const draw = () => {
    for (const [key, box] of boxes) box.checked = key === "all" ? user.requests_approved : user.approved_services.includes(key);
  };
  const cell = (key, name) => {
    const box = h("input", { type: "checkbox", "aria-label": `${name}, for ${user.username}` });
    boxes.set(key, box);
    box.addEventListener("change", async () => {
      const on = box.checked;
      const body = changed(user, key, on);
      for (const each of boxes.values()) each.disabled = true;
      try {
        await api(`/requests/settings/users/${user.id}`, { method: "PUT", body });
        user.approved_services = body.approved_services ?? (on ? AT_ONCE.map(([each]) => each) : []);
        user.requests_approved = user.approved_services.length === AT_ONCE.length;
        const what = key === "all" ? "Everything" : name;
        tell(on ? `${what} ${user.username} asks for is approved at once now.` : `${what} ${user.username} asks for waits for an admin now.`);
      } catch (err) {
        if (err instanceof SignedOut) return ctx.signedOut();
        tell(err.message);
      } finally {
        for (const each of boxes.values()) each.disabled = false;
        draw();
        box.focus();
      }
    });
    return h("td", { "data-label": name }, h("span", {}, box));
  };
  const row = h("tr", {}, h("th", { scope: "row" }, user.username), cell("all", "Everything"), AT_ONCE.map(([key, name]) => cell(key, name)));
  draw();
  return row;
}

// On "Where they go": who goes straight through for `service` (movies, series, anime, music or
// books; none for every kind), and where that's changed.
export function throughFor(users, service) {
  const kinds = service === "books" ? BOOKS : service ? [service] : AT_ONCE.map(([key]) => key);
  const names = users.filter((u) => !u.is_admin && kinds.some((k) => u.approved_services.includes(k))).map((u) => u.username);
  const list = names.length > 1 ? `${names.slice(0, -1).join(", ")} and ${names.at(-1)}` : names[0];
  return group(
    "Approved at once",
    h("p", {}, names.length ? `Admins' requests go straight through, and so do some or all of ${list}'s.` : "Only admins' requests go straight through."),
    h("p", {}, h("a", { href: "#/admin/system/at-once" }, "Choose who, and for what")),
  );
}

// Why a request still waits although its asker's go straight through, for an admin with a link
// to what settles it when that's where it goes.
export function waitsNote(r, admin) {
  if (r.state !== "requested" || !r.waits_because) return null;
  const where = admin && /\blibrary\b/.test(r.waits_because);
  return h(
    "p",
    { class: "note" },
    `Not approved at once: ${r.waits_because}.`,
    where ? [" ", h("a", { href: `#/admin/${placedBy(r.service)}/defaults` }, "Set where they go")] : null,
  );
}

// What asking for something came to, in a sentence; `found` is what's said once it's approved.
export function askedSaid(asked, found) {
  if (asked.state === "approved") return `Approved: ${asked.title} ${found}`;
  if (asked.waits_because) return `Asked for ${asked.title}, but it waits for an admin: ${asked.waits_because}.`;
  return `Asked for ${asked.title}. An admin will decide.`;
}
