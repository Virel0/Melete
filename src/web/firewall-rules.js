// Firewall → What's allowed: the switch, and every address Melete can want, to tick. Ticks are
// only saved together, with the admin's password. Before it's ever been on, what's set up now is
// ticked to begin with, so turning it on breaks as little as it can.

import { field, form, group } from "/web/forms.js";
import { announce, api, h, number, plural } from "/web/lib.js";
import { addresses, changed, wouldStop } from "/web/firewall-figures.js";
import { ago } from "/web/manage-parts.js";
import { stateLabel } from "/web/page-parts.js";

const key = (a) => `${a.purpose} ${a.host}`;

// An address in words.
function named(a) {
  if (a.purpose === "webhook") return "The webhook set in Outside services";
  return a.host.startsWith("*.") ? [a.host, h("div", { class: "note" }, `Any name under ${a.host.slice(2)}`)] : a.host;
}

function standing(a, on) {
  if (a.added) return stateLabel("coming", "Added, not saved yet");
  const refused = a.refused && !a.allowed ? stateLabel("missing", `Refused ${plural(a.refused, "time", "times")}, last ${ago(a.refused_at)}`) : null;
  // Whoever can change the settings can change where the webhook leads, so its tick is only good
  // for the address it was given for.
  const another = on && a.purpose === "webhook" && !a.allowed ? h("div", { class: "note" }, "Its address isn’t the one you allowed. Tick it only if you set it yourself.") : null;
  if (a.in_use) return [refused ?? stateLabel("have", "Used by what’s set up"), another];
  return refused ?? stateLabel("off", "Not used now");
}

export async function rules(ctx) {
  const { on, purposes } = await api("/admin/firewall");
  const list = addresses(purposes);
  const fresh = !on && !list.some((a) => a.allowed);
  const ticks = new Set(list.filter((a) => a.allowed || (fresh && a.in_use)).map(key));
  const ticked = (a) => ticks.has(key(a));
  const boxes = new Map();
  const warning = h("p", { class: "firewall-warning", role: "status" });

  const rowOf = (a) => {
    const id = `firewall-address-${boxes.size}`;
    const box = h("input", { type: "checkbox", id });
    box.checked = ticked(a);
    boxes.set(key(a), box);
    box.addEventListener("change", () => {
      if (box.checked) ticks.add(key(a));
      else ticks.delete(key(a));
      warn();
    });
    return h("tr", {}, h("td", { class: "tick" }, box), h("th", { scope: "row" }, h("label", { for: id, class: "firewall-to" }, named(a))), h("td", { "data-label": "For" }, a.name), h("td", { "data-label": "Now" }, h("div", {}, standing(a, on))));
  };
  const table = (caption, rows) => {
    const heads = [h("span", { class: "visually-hidden" }, "Allowed"), "Address", "For", "Now"];
    const body = h("tbody", {}, rows);
    return { body, el: h("div", { class: "table-wrap stacks" }, h("table", { class: "data" }, h("caption", { class: "visually-hidden" }, caption), h("thead", {}, h("tr", {}, heads.map((c) => h("th", { scope: "col" }, c)))), body)) };
  };
  const shown = table("Addresses", list.filter((a) => !a.idle).map(rowOf));
  const idle = list.filter((a) => a.idle);
  const rest = idle.length
    ? h("details", { class: "firewall-rest" }, h("summary", {}, `${number.format(idle.length)} more that nothing uses now`), table("Addresses nothing uses now", idle.map(rowOf)).el)
    : null;

  const turned = h("input", { type: "checkbox", id: "firewall-on" });
  turned.checked = on;
  turned.addEventListener("change", () => warn());
  function warn() {
    const stops = turned.checked ? wouldStop(list, ticked) : [];
    const names = new Intl.ListFormat(undefined).format(stops.map((a) => (a.purpose === "webhook" ? a.name : `${a.name} (${a.host})`)));
    const words = stops.length ? `Not ticked, though something set up uses it: ${names}. That will stop working.` : "";
    if (warning.textContent !== words) warning.textContent = words;
  }

  // An address nothing has asked for yet: a tracker's download host, say.
  const what = field("firewall-add-purpose", "What for", h("select", {}, purposes.filter((p) => p.key !== "webhook").map((p) => h("option", { value: p.key }, p.name))));
  const where = field("firewall-add-host", "Address", h("input", { type: "text", autocomplete: "off", spellcheck: "false", autocapitalize: "none" }), "A name or an IP address alone, without http:// or a port. *.example.org allows every name under example.org.");
  const add = form([what, where], "Add to the list", async () => {
    const host = where.input.value.trim().toLowerCase();
    if (!/^(\*\.)?[^\s/:@?#*]+$/.test(host) && !/^[0-9a-f:]+$/.test(host)) {
      where.fail("Give a name or an IP address alone.");
      return null;
    }
    const purpose = purposes.find((p) => p.key === what.input.value);
    const had = list.find((a) => a.purpose === purpose.key && a.host === host);
    const one = had ?? { host, purpose: purpose.key, name: purpose.name, allowed: false, in_use: false, refused: 0, added: true };
    ticks.add(key(one));
    if (had) {
      boxes.get(key(one)).checked = true;
    } else {
      list.push(one);
      shown.body.prepend(rowOf(one));
    }
    where.input.value = "";
    warn();
    return `${host} is ticked. Save to allow it.`;
  });
  add.querySelector("button").classList.add("quiet");

  const password = field("firewall-password", "Your password", h("input", { type: "password", autocomplete: "current-password" }), "Asked for with every change, so someone at an open session of yours can’t open a way out.");
  const save = form([password], "Save the firewall", async () => {
    if (!password.input.value) {
      password.fail("Enter your password.");
      return null;
    }
    const body = { password: password.input.value, ...changed(list, ticked) };
    if (turned.checked !== on) body.on = turned.checked;
    try {
      await api("/admin/firewall", { method: "PUT", body });
    } catch (err) {
      if (err.status !== 403) throw err;
      password.fail(err.message);
      return null;
    }
    const words = turned.checked ? "Saved. The firewall is on." : "Saved. The firewall is off.";
    announce(words);
    ctx.reload(words);
    return null;
  });
  warn();

  return [
    group(
      "Firewall",
      h("p", {}, on ? stateLabel("have", "On") : stateLabel("off", "Off")),
      h("div", { class: "check" }, turned, h("label", { for: "firewall-on" }, "Contact only the addresses ticked below")),
      h("p", { class: "note check-hint" }, "Anything else Melete would contact is refused and listed here. It holds for Melete itself, not for other programs such as Deluge or slskd, and not against someone who has taken over the container."),
    ),
    group(
      "Addresses",
      h("p", { class: "note" }, fresh ? "Ticked are the ones that what’s set up now uses. Some lead to others, such as a sign-in provider or a tracker’s download links: try them once it’s on, and what was refused shows up here." : "Each is allowed for one thing alone. Refused ones come first."),
      shown.el,
      rest,
    ),
    group("Allow another address", add),
    group(
      "Save",
      warning,
      save,
      h("p", { class: "note" }, "If it ever shuts you out, run ", h("code", {}, "docker exec melete melete firewall off"), " on the server and restart Melete."),
    ),
  ];
}
