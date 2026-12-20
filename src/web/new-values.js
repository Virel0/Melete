// New keys and logins for what runs beside Melete (Soulseek, the VPN), to copy by hand into
// .env, Gluetun's roles file and Settings. Melete makes them and keeps none, and writes neither
// slskd's nor Gluetun's files itself; they're shown here once, until the page is left.

import { SignedOut, api, h } from "/web/lib.js";

// A block of text to copy: read-only, selected once shown, with a Copy button.
function copyBlock(label, text, note) {
  const id = `copy-${Math.random().toString(36).slice(2)}`;
  const rows = Math.min(24, text.split("\n").length + 1);
  const area = h("textarea", { id, rows, readonly: true, spellcheck: "false", class: "secret" });
  area.value = text;
  const copy = h("button", { type: "button", class: "quiet" }, "Copy");
  copy.addEventListener("click", async () => {
    area.select();
    try {
      await navigator.clipboard.writeText(text);
      copy.textContent = "Copied";
    } catch {
      // Clipboard access needs https; the text is selected for Ctrl+C instead.
      copy.textContent = "Selected; press Ctrl+C";
    }
  });
  return h("div", { class: "secret-box" }, h("label", { for: id }, label), h("div", { class: "secret-row" }, area, copy), note && h("p", { class: "note" }, note));
}

// The button that makes them, and where they're shown, for service `s`; `inputs` are its
// settings' inputs on the page, filled in with what's made for them.
export function newValuesMaker(ctx, s, inputs) {
  const shown = h("div", { role: "status" });
  const make = h("button", { type: "button", class: "quiet" }, "Make new keys and logins");
  make.addEventListener("click", async () => {
    make.disabled = true;
    try {
      const made = await api(`/settings/services/${s.key}/new-values`, { method: "POST" });
      const here = made.settings.map((v) => {
        const field = inputs.find(([name]) => name === v.name)?.[1];
        if (field && !field.input.disabled) field.input.value = v.value;
        return copyBlock(v.name, v.value, field ? `${v.note} Filled in above; save to keep it.` : v.note);
      });
      shown.replaceChildren(
        h("p", { class: "note" }, "Shown once: Melete keeps none of these. Copy them before leaving the page."),
        copyBlock("For .env", made.env_text, made.env.filter((v) => !v.value).map((v) => `${v.name}: ${v.note}`).join(" ") || null),
        made.files.map((f) => copyBlock(f.name, f.text, `Save as ${f.name} outside the repository, readable only by you, and set MELETE_GLUETUN_ROLES_FILE in .env to its path.`)),
        here,
      );
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      shown.replaceChildren(h("p", { class: "error" }, err.message));
    } finally {
      make.disabled = false;
    }
  });
  return h("div", {}, h("div", { class: "form-actions" }, make), shown);
}
