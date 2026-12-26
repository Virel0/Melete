// One setting of an outside service or a feature, as its page draws it: a checkbox, a list, a
// secret (only ever said to be set, with Remove it) or a box to type in, and what of it is to
// be saved. A setting given in .env is shown, not changed, naming its variable and the way to
// unlock it.

import { field } from "/web/forms.js";
import { h } from "/web/lib.js";

// "Model", "Host, User and Folders": labels joined as a sentence lists them.
const listed = new Intl.ListFormat("en", { type: "conjunction" });

// What removing a secret takes with it, in words, when anything: the settings of its service
// that can't be kept without it (`clears`), by their labels.
export function clearedWith(service, f) {
  const labels = (f.clears ?? []).map((name) => service.fields.find((o) => o.name === name)?.label ?? name);
  return labels.length ? `Removing it clears ${listed.format(labels)} too, which can't be kept without it.` : null;
}

// Why a setting given in .env can't be changed here: its variable, and the way back.
const locked = (f) => ["Locked by ", h("code", {}, f.name), " in .env. Remove that line and restart Melete to change it here."];

// Keep provider sign-in links out of the visible connection fields. This also
// runs before Test and discovery, which do not submit the settings form.
const hostName = (s) => s.length <= 254 && s.replace(/\.$/, "").split(".").every(
  (part) => /^[\p{L}\p{N}_-]{1,63}$/u.test(part) && !part.startsWith("-") && !part.endsWith("-"),
);
const portNumber = (s) => /^\d{1,5}$/.test(s) && Number(s) >= 1 && Number(s) <= 65535;

function ipv6(s) {
  if (!/^[\da-f:.]+$/i.test(s) || !s.includes(":")) return false;
  try {
    return Boolean(new URL("http://[" + s + "]/").hostname);
  } catch {
    return false;
  }
}

// Only split an unambiguous provider address. An unbracketed IPv6
// address may already end in what looks like a port.
function providerAddress(text) {
  const match = /^([^:\s]+|\[[\da-f:.]+\]):(\d{1,5})$/i.exec(text.trim());
  if (!match || !portNumber(match[2])) return null;
  const host = match[1];
  if (hostName(host)) return [host, match[2]];
  if (host.startsWith("[") && ipv6(host.slice(1, -1))) return [host.slice(1, -1), match[2]];
  return null;
}

function addressIssue(name, value) {
  if (!value) return null;
  if (name === "MELETE_SEEDBOX_HOST" && !hostName(value) && !ipv6(value)) {
    return "Enter the SFTP host alone. Split the port into its own field and keep login links out of Host.";
  }
  if (name === "MELETE_SEEDBOX_PORT" && !portNumber(value)) return "Enter an SFTP port from 1 to 65535.";
  if (name === "MELETE_DELUGE_URL") {
    if (/^https?:\/\/[^/?#]+/i.test(value) && !/[\s\\@?#]/.test(value)) {
      try {
        if (new URL(value).hostname) return null;
      } catch { /* Use the same message for every invalid URL. */ }
    }
    return "Use the Deluge Web address without a login, query or fragment. Enter its password separately.";
  }
  return null;
}

// Never silently change a destination or submit a discovered address.
export function setupAddress(inputs) {
  const host = inputs.find(([name]) => name === "MELETE_SEEDBOX_HOST")?.[1];
  const port = inputs.find(([name]) => name === "MELETE_SEEDBOX_PORT")?.[1];
  if (!host || !port || host.input.disabled || port.input.disabled) return;
  const split = h("button", { class: "quiet", type: "button", hidden: true }, "Split host and port");
  const status = h("p", { class: "note", role: "status" });
  const changed = () => {
    split.hidden = !providerAddress(host.input.value);
    status.textContent = "";
  };
  host.input.addEventListener("input", changed);
  port.input.addEventListener("input", changed);
  split.addEventListener("click", () => {
    const parsed = providerAddress(host.input.value);
    if (!parsed || host.input.disabled || port.input.disabled) return;
    [host.input.value, port.input.value] = parsed;
    for (const field of [host, port]) {
      field.clear();
      field.input.dispatchEvent(new Event("input", { bubbles: true }));
    }
    port.input.focus();
    status.textContent = "Check the new host and port. Confirm the SSH fingerprint with your provider before entering the login. Nothing was saved.";
  });
  host.box.append(split, status);
}

// One field's input, and how to read what's to be saved from it: a value, null to clear, or
// undefined to leave it as it is.
export function input(service, f) {
  const id = `service-${f.name.toLowerCase()}`;
  const fixed = f.from === "environment";
  if (f.input.toggle) {
    const note = fixed ? locked(f) : f.hint || null;
    const box = h("input", { type: "checkbox", id, checked: f.value === f.input.toggle.on, disabled: fixed, "aria-describedby": note ? `${id}-hint` : null });
    const el = h("div", { class: "check" }, box, h("label", { for: id }, f.label));
    return {
      box: h("div", { class: "field" }, el, note ? h("p", { class: "note", id: `${id}-hint` }, note) : null),
      input: box,
      clear() {},
      fail() {},
      read: () => (fixed ? undefined : box.checked ? f.input.toggle.on : "off"),
    };
  }
  if (f.input.choice) {
    const { options } = f.input.choice;
    const current = f.value ?? options[0]?.value;
    const select = h("select", { disabled: fixed }, options.map((o) => h("option", { value: o.value, selected: o.value === current }, o.label)));
    const made = field(id, f.label, select, fixed ? locked(f) : f.hint || null);
    // Only a change is sent, so saving the service's other settings doesn't judge every title again.
    return { ...made, read: () => (fixed || select.value === current ? undefined : select.value) };
  }
  if (f.input === "secret") {
    const hint = fixed ? locked(f) : f.set ? `Set. Leave it empty to keep it.${f.hint ? ` ${f.hint}` : ""}` : f.hint || "Not set.";
    const made = field(id, f.label, h("input", { type: "password", autocomplete: "new-password", spellcheck: "false", disabled: fixed }), hint);
    const removeId = `${id}-remove`;
    const remove = h("input", { type: "checkbox", id: removeId });
    if (f.set && f.from === "settings") {
      const taken = clearedWith(service, f);
      if (taken) remove.setAttribute("aria-describedby", `${removeId}-hint`);
      made.box.append(h("div", { class: "check" }, remove, h("label", { for: removeId }, "Remove it")), taken ? h("p", { class: "note", id: `${removeId}-hint` }, taken) : null);
    }
    return {
      ...made,
      read: () => (fixed ? undefined : remove.checked ? null : made.input.value.trim() || undefined),
    };
  }
  const made = field(
    id,
    f.label,
    h("input", {
      value: f.value ?? "",
      inputmode: f.input === "number" ? "numeric" : null,
      autocomplete: "off",
      spellcheck: "false",
      disabled: fixed,
      class: f.input === "number" ? "year" : null,
    }),
    fixed ? locked(f) : f.hint || null,
  );
  if (!fixed && ["MELETE_SEEDBOX_HOST", "MELETE_SEEDBOX_PORT", "MELETE_DELUGE_URL"].includes(f.name)) {
    made.input.addEventListener("paste", (event) => {
      const value = event.clipboardData?.getData("text/plain")?.trim();
      // Permit partial pastes. Stop full sign-in links before displaying them.
      if (!value || !/[\\/@?#]/.test(value)) return;
      const reason = addressIssue(f.name, value);
      if (reason) {
        event.preventDefault();
        made.fail(reason);
      }
    });
    made.input.addEventListener("input", made.clear);
    if (f.set && f.value == null) made.fail("The saved address cannot be shown. Replace it with a plain address before saving.");
  }
  return { ...made, read: () => {
    if (fixed) return undefined;
    const value = made.input.value.trim();
    const reason = addressIssue(f.name, value);
    if (reason) {
      made.fail(reason);
      throw new Error(reason);
    }
    return value || null;
  } };
}

// The values to send: only what's changed or to be cleared.
export function values(inputs) {
  const out = {};
  for (const [name, i] of inputs) {
    const value = i.read();
    if (value !== undefined) out[name] = value;
  }
  return out;
}
