// Manage → System → Firewall: what Melete sends outside itself, and what it may. The first tab
// shows how much was sent by the hour and what for, and the latest requests one by one, asked
// for again every few seconds while the page is in view; Melete leaves out whatever could be a
// secret before the page ever sees it. The second is what the firewall allows
// (firewall-rules.js).

import { group } from "/web/forms.js";
import { SignedOut, api, h, number, plural, size } from "/web/lib.js";
import { byPurpose, columns, parameters } from "/web/firewall-figures.js";
import { rules } from "/web/firewall-rules.js";
import { emptyState, stateLabel, unlessEmpty } from "/web/page-parts.js";

const EVERY_MS = 5000;
const PAGE = 50;
const HERE = "#/admin/system/firewall";

const time = new Intl.DateTimeFormat(undefined, { timeStyle: "medium" });
const full = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "medium" });
const hourOf = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const dayOf = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long" });
const dayShort = new Intl.DateTimeFormat(undefined, { weekday: "short" });
const on = (unix, words) => words.format(new Date(unix * 1000));

export async function firewallPage(ctx) {
  const allowed = ctx.id === "allowed";
  const tabs = h(
    "nav",
    { class: "tabs", "aria-label": "Firewall" },
    h("a", { href: HERE, "aria-current": allowed ? null : "page" }, "What leaves"),
    h("a", { href: `${HERE}/allowed`, "aria-current": allowed ? "page" : null }, "What’s allowed"),
  );
  return [tabs, ...(allowed ? await rules(ctx) : await traffic(ctx))];
}

// ---------- How much, and what for ----------

// What a column holds, in words.
function told(col, period) {
  const when = period === "week" ? on(col.at, dayOf) : `${on(col.at, hourOf)} to ${on(col.at + 3600, hourOf)}`;
  if (!col.requests && !col.refused) return `${when}: nothing.`;
  const parts = [plural(col.requests, "request", "requests")];
  if (col.failed) parts.push(`${number.format(col.failed)} without an answer`);
  if (col.refused) parts.push(`${number.format(col.refused)} refused by the firewall`);
  return `${when}: ${parts.join(", ")}.`;
}

function chart(cols, period, state) {
  const most = Math.max(...cols.map((c) => c.requests));
  const readout = h("p", { class: "stats-readout", role: "status" });
  const buttons = cols.map((col, i) => {
    const bar = h("span", { class: "stats-bar" });
    bar.style.setProperty("--part", most ? String(col.requests / most) : "0");
    const label = period === "week" ? on(col.at, dayShort) : i % 6 === 5 || i === 0 ? on(col.at, hourOf) : "";
    return h(
      "button",
      { type: "button", "aria-label": told(col, period), title: told(col, period), onclick: () => pick(i) },
      h("span", { class: "stats-value" }, col.requests ? number.format(col.requests) : ""),
      bar,
      h("span", { class: "stats-label" }, label),
    );
  });
  const busiest = cols.findLastIndex((c) => c.requests === most);
  const mark = () => {
    const at = cols.findIndex((c) => c.at === state.at);
    buttons.forEach((b, i) => {
      b.setAttribute("aria-pressed", String(i === at));
      b.tabIndex = i === (at < 0 ? cols.length - 1 : at) ? 0 : -1;
      b.classList.toggle("busiest", most > 0 && i === busiest);
    });
    const total = cols.reduce((sum, c) => sum + c.requests, 0);
    const words = at < 0 ? `${plural(total, "request", "requests")} in all.` : told(cols[at], period);
    // Said again only when it changed, as the page asks every few seconds.
    if (readout.textContent !== words) readout.textContent = words;
  };
  const pick = (i, keep = false) => {
    state.at = !keep && state.at === cols[i].at ? null : cols[i].at;
    mark();
  };
  const row = h("div", { class: "stats-columns firewall-columns", role: "group", "aria-label": period === "week" ? "Requests day by day" : "Requests by the hour" }, buttons);
  row.addEventListener("keydown", (event) => {
    const from = buttons.indexOf(event.target);
    const to = { ArrowLeft: from - 1, ArrowRight: from + 1, Home: 0, End: buttons.length - 1 }[event.key];
    if (from < 0 || to === undefined) return;
    event.preventDefault();
    if (!buttons[to]) return;
    pick(to, true);
    buttons[to].focus();
  });
  mark();
  return [row, readout];
}

function shares(items) {
  const most = Math.max(...items.map((i) => i.requests));
  return h(
    "ul",
    { class: "stats-shares" },
    items.map((i) => {
      const bar = h("span", { class: "stats-share", "aria-hidden": "true" }, h("span"));
      bar.firstChild.style.setProperty("width", `${most ? (100 * i.requests) / most : 0}%`);
      const refused = i.refused ? h("span", { class: "note" }, ` ${number.format(i.refused)} refused`) : null;
      return h("li", {}, h("span", { class: "clip", title: i.name }, i.name, refused), bar, h("span", { class: "stats-time" }, number.format(i.requests)));
    }),
  );
}

function asTable(cols, period) {
  const heads = [period === "week" ? "Day" : "Hour", "Sent", "No answer", "Refused"];
  return h(
    "details",
    { class: "stats-tables" },
    h("summary", {}, "Show as a table"),
    h(
      "table",
      {},
      h("thead", {}, h("tr", {}, heads.map((name) => h("th", { scope: "col" }, name)))),
      h("tbody", {}, cols.map((c) => h("tr", {}, h("th", { scope: "row" }, period === "week" ? on(c.at, dayOf) : on(c.at, hourOf)), [c.requests, c.failed, c.refused].map((n) => h("td", {}, number.format(n)))))),
    ),
  );
}

// ---------- The latest requests ----------

// How one went: its mark, and its answer's status, size and time.
function answer(sent) {
  if (sent.outcome === "waiting") return stateLabel("coming", "Waiting for an answer");
  if (sent.outcome === "refused") return stateLabel("off", "Refused by the firewall");
  if (sent.outcome === "failed") return stateLabel("failed", "No answer");
  const facts = [sent.answer_bytes === null ? null : size(sent.answer_bytes), sent.took_ms === null ? null : `${number.format(sent.took_ms)} ms`].filter(Boolean).join(", ");
  return [stateLabel("have", sent.status ? `Answered ${sent.status}` : "Connected"), facts ? h("div", { class: "note" }, facts) : null];
}

const LEFT_OUT = "left out, as it could be a secret";
const named = (parts) => parts.flatMap((p) => [h("dt", {}, p.name === "…" ? "A name left out" : p.name), h("dd", {}, p.value ?? h("span", { class: "note" }, LEFT_OUT))]);

// Everything Melete kept of it.
function whole(sent) {
  const lists = [
    ["Parameters", sent.query],
    ["Headers", sent.headers],
  ];
  return h(
    "details",
    { class: "firewall-whole" },
    h("summary", {}, "All of it"),
    h(
      "dl",
      { class: "kv" },
      h("dt", {}, "Sent"),
      h("dd", {}, on(sent.at, full), sent.proxied ? ", through the proxy" : ", directly"),
      sent.redirected_to.length ? [h("dt", {}, "Sent on to"), h("dd", {}, sent.redirected_to.join(", "))] : null,
      sent.body_bytes ? [h("dt", {}, "Body"), h("dd", {}, size(sent.body_bytes), sent.body === null ? [", ", h("span", { class: "note" }, "not kept, as it can hold a secret or what someone watched")] : null)] : null,
    ),
    sent.body === null ? null : h("pre", { class: "report-details" }, sent.body),
    lists.map(([name, parts]) => unlessEmpty(parts, () => [h("h4", {}, name), h("dl", { class: "kv" }, named(parts))])),
  );
}

const COLUMNS = ["When", "For", "To", "Asked", "Answer"];
function requestRow(sent, names) {
  const asked = parameters(sent.query);
  const cells = [
    names.get(sent.purpose) ?? sent.purpose,
    [h("span", { class: "firewall-to" }, h("b", {}, sent.method), ` ${sent.host === "…" ? "the webhook" : sent.host}`), sent.path && !["/", "…"].includes(sent.path) ? h("div", { class: "note firewall-to" }, sent.path) : null],
    [asked ? h("div", { class: "firewall-to" }, asked) : null, sent.path ? whole(sent) : h("span", { class: "note" }, "A connection; what it carried isn’t noted")],
    answer(sent),
  ];
  return h("tr", {}, h("th", { scope: "row", title: on(sent.at, full) }, on(sent.at, time)), cells.map((cell, i) => h("td", { "data-label": COLUMNS[i + 1] }, h("div", {}, cell))));
}

// The list of them, kept up to date in place, so a row that's open stays open.
function requestList(ctx, names) {
  const rows = new Map();
  const body = h("tbody");
  const table = h("div", { class: "table-wrap stacks" }, h("table", { class: "data firewall-requests" }, h("caption", { class: "visually-hidden" }, "The latest requests"), h("thead", {}, h("tr", {}, COLUMNS.map((c) => h("th", { scope: "col" }, c)))), body));
  const none = emptyState("Melete has sent nothing in the last day.");
  const older = h("button", { type: "button", class: "quiet", hidden: true }, "Show older");
  const said = h("p", { class: "error", role: "alert", hidden: true });
  let purpose = "";
  const ask = (before) => api(`/admin/outgoing?limit=${PAGE}${purpose ? `&purpose=${purpose}` : ""}${before ? `&before=${before}` : ""}`);
  const put = (requests) => {
    for (const sent of requests) {
      const text = JSON.stringify(sent);
      const had = rows.get(sent.id);
      if (had?.text === text) continue;
      const el = requestRow(sent, names);
      if (had) {
        const open = had.el.querySelector("details")?.open;
        if (open && el.querySelector("details")) el.querySelector("details").open = true;
        had.el.replaceWith(el);
      } else {
        const next = [...rows].filter(([id]) => id < sent.id).sort(([a], [b]) => b - a)[0];
        body.insertBefore(el, next?.[1].el ?? null);
      }
      rows.set(sent.id, { text, el });
    }
    table.hidden = rows.size === 0;
    none.hidden = rows.size > 0;
  };
  const latest = async (first = false) => {
    const asked = purpose;
    const { requests } = await ask();
    if (asked !== purpose || !ctx.current()) return;
    // After a long pause there may be more in between than one page: begin again.
    const newest = Math.max(0, ...rows.keys());
    if (first || (requests.length === PAGE && requests.at(-1).id > newest)) {
      rows.clear();
      body.replaceChildren();
      older.hidden = requests.length < PAGE;
    }
    put(requests);
  };
  older.addEventListener("click", async () => {
    older.disabled = true;
    said.hidden = true;
    try {
      const asked = purpose;
      const { requests } = await ask(Math.min(...rows.keys()));
      if (asked !== purpose) return;
      put(requests);
      older.hidden = requests.length < PAGE;
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      said.textContent = err.message;
      said.hidden = false;
    } finally {
      older.disabled = false;
    }
  });
  return { el: [table, none, h("div", { class: "form-actions" }, older), said], latest, only: (chosen) => (purpose = chosen) };
}

// ---------- The tab ----------

async function traffic(ctx) {
  let [hours, firewall] = await Promise.all([api("/admin/outgoing/hours"), api("/admin/firewall")]);
  const names = new Map(hours.purposes.map((p) => [p.key, p.name]));
  const state = { period: "day", purpose: "", at: null };
  const list = requestList(ctx, names);
  await list.latest(true);

  const graph = h("div");
  const what = h("div");
  const table = h("div");
  let drawn = "";
  const draw = () => {
    const cols = columns(hours.hours, state.period, state.purpose);
    const items = byPurpose(hours, cols[0].at);
    const now = JSON.stringify([cols, items, state]);
    if (now === drawn) return;
    drawn = now;
    const focused = [...graph.querySelectorAll(".stats-columns button")].indexOf(document.activeElement);
    const open = table.querySelector("details")?.open;
    graph.replaceChildren(...chart(cols, state.period, state));
    if (focused >= 0) graph.querySelectorAll(".stats-columns button")[focused]?.focus();
    what.replaceChildren(items.length ? shares(items) : h("p", { class: "note" }, "Nothing was sent in this time."));
    table.replaceChildren(asTable(cols, state.period));
    table.firstChild.open = Boolean(open);
  };

  const periods = [
    ["day", "Last 24 hours"],
    ["week", "Last 7 days"],
  ].map(([key, name]) => {
    const b = h("button", { type: "button", "aria-pressed": String(state.period === key) }, name);
    b.addEventListener("click", () => {
      Object.assign(state, { period: key, at: null });
      for (const other of periods) other.setAttribute("aria-pressed", String(other === b));
      draw();
    });
    return b;
  });
  const choice = h("select", { id: "firewall-purpose" }, h("option", { value: "" }, "Everything"), hours.purposes.map((p) => h("option", { value: p.key }, p.name)));
  const problem = h("p", { class: "error", role: "alert", hidden: true });
  const attempt = async (run) => {
    try {
      await run();
      problem.hidden = true;
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      problem.textContent = `Couldn't update the page: ${err.message}`;
      problem.hidden = false;
    }
  };
  choice.addEventListener("change", () => {
    Object.assign(state, { purpose: choice.value, at: null });
    list.only(choice.value);
    draw();
    attempt(() => list.latest(true));
  });
  draw();

  const refresh = () =>
    attempt(async () => {
      if (document.visibilityState !== "visible") return;
      hours = await api("/admin/outgoing/hours");
      if (!ctx.current()) return;
      draw();
      await list.latest();
    });
  const again = async () => {
    if (!ctx.current()) return;
    await refresh();
    setTimeout(again, EVERY_MS);
  };
  setTimeout(again, EVERY_MS);

  return [
    h("p", { class: "firewall-state" }, firewall.on ? stateLabel("have", "The firewall is on: only what you allowed is contacted") : stateLabel("off", "The firewall is off: Melete contacts whatever is set up"), " ", h("a", { href: `${HERE}/allowed` }, firewall.on ? "See what’s allowed" : "Choose what’s allowed")),
    h("p", { class: "note" }, `Every request Melete sends is noted as it leaves, in memory only: ${kept(hours.since)}. Keys, passwords, and what someone watched or listened to are left out before that.`),
    h("div", { class: "toolbar firewall-tools" }, h("div", { class: "filters", role: "group", "aria-label": "Period" }, periods), h("div", { class: "field" }, h("label", { for: "firewall-purpose" }, "What for"), choice)),
    problem,
    group("How much was sent", graph, table),
    group("What for", what),
    group("The latest requests", list.el),
    h("p", { class: "note" }, "Not shown here: names looked up, what devices on Melete’s own tunnel send and get, commands run in the container, and other programs (Deluge, slskd, Gluetun, FlareSolverr), which have connections of their own."),
  ];
}

const kept = (since) => `the last 2,000 of the last day, and how many there were each hour for a week, since Melete started ${on(since, full)}`;
