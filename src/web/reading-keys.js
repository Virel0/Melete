// E-readers: a reading key per e-reader, on your account page, for KOReader's progress sync
// and OPDS catalogues. A key is shown once when it's made; revoking one cuts that e-reader off
// at once. Your password is never typed into an e-reader.

import { confirmInline, field, form, group, secret, when } from "/web/forms.js";
import { announce, api, h } from "/web/lib.js";

export async function readingKeysGroup() {
  const list = h("ul", { class: "rows" });
  const empty = h("p", { class: "status" }, "No reading keys yet.");
  const draw = (keys) => {
    list.replaceChildren(...keys.map((k) => keyRow(k, list, refresh)));
    list.hidden = keys.length === 0;
    empty.hidden = keys.length > 0;
  };
  const refresh = async () => draw(await api("/me/reading-keys"));
  draw(await api("/me/reading-keys"));
  return group(
    "E-readers",
    h(
      "p",
      { class: "note" },
      "Give each e-reader its own key, and sign it in with your user name and that key, never your password. For an OPDS catalogue, add this server's address followed by /api/v1/books/opds/v2/catalog.json, or /api/v1/books/opds/v1.2/catalog.xml for readers that take only OPDS 1.2. For KOReader's progress sync, set its custom sync server to this server's address followed by /api/v1/koreader. A key only reads books and syncs your place, and changing your password revokes them all.",
    ),
    list,
    empty,
    ...makeForm(refresh),
  );
}

// A key, with Revoke.
function keyRow(k, list, refresh) {
  const actions = h("div", { class: "row-actions" });
  const revoke = h("button", { type: "button", class: "quiet" }, "Revoke");
  revoke.addEventListener("click", () =>
    confirmInline(actions, {
      question: `Revoke “${k.name}”? That e-reader is signed out at once.`,
      confirm: "Revoke key",
      run: async () => {
        await api(`/me/reading-keys/${k.id}`, { method: "DELETE" });
        announce(`Revoked ${k.name}`);
        await refresh();
        list.querySelector("button")?.focus();
      },
    }),
  );
  actions.append(revoke);
  return h(
    "li",
    {},
    h("div", {}, h("strong", {}, k.name), h("p", { class: "note" }, `Made ${when(k.created_at)}; last used ${when(k.last_used_at)}.`)),
    actions,
  );
}

// Making a key, shown once; the form and where the key appears.
function makeForm(refresh) {
  const name = field("reading-key-name", "E-reader", h("input", { autocomplete: "off", maxlength: "100" }), "Which one it's for, e.g. “Kobo”.");
  const result = h("div");
  const made = form([name], "Make reading key", async () => {
    const typed = name.input.value.trim();
    if (!typed) {
      name.fail("Name the e-reader.");
      return null;
    }
    const key = await api("/me/reading-keys", { method: "POST", body: { name: typed } });
    name.input.value = "";
    result.replaceChildren(
      secret(
        `Reading key for “${key.name}”`,
        key.key,
        `Copy it now: it won't be shown again. Sign in on the e-reader as ${key.user_name} with this key as the password.`,
      ),
    );
    await refresh();
    return null;
  });
  return [made, result];
}
