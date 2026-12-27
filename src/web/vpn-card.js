// The VPN beside Melete (Gluetun), under Outside services: how it is (running or not, the
// address the outside world sees, the forwarded port) and starting, stopping or restarting it.
// Stopping and restarting ask first: what shares its network (Soulseek, the trailer downloader,
// services sent through its proxy) waits while it's down. Check for leaks asks outside, so it
// says who first.

import { SignedOut, announce, api, h } from "/web/lib.js";
import { ago, askFirst } from "/web/manage-parts.js";
import { stateLabel } from "/web/page-parts.js";

// The latest of the regular checks, which tell admins when it goes down or comes back.
function regular(checked) {
  if (!checked.at) return "Melete checks it every 3 minutes, and says so under System and by your alerts if it goes down.";
  return `Checked every 3 minutes, last ${ago(checked.at)}${checked.trouble ? `: ${checked.trouble}` : ": all well."}`;
}

// What's known of it, as a short list.
function facts(view, checked) {
  if (!view.set_up) return [h("p", { class: "note" }, "Set the control server's address and Melete's key above, and save, to see how it is.")];
  if (view.trouble) return [h("p", {}, stateLabel("failed", "Can't ask it")), h("p", { class: "error" }, view.trouble), h("p", { class: "note" }, regular(checked))];
  const s = view.state;
  const seen = s.public_ip ? `${s.public_ip}${s.country ? ` (${s.country})` : ""}` : "Not known yet";
  return [
    h("p", {}, s.running ? stateLabel("have", "Running") : stateLabel("off", "Stopped: what goes through it waits")),
    h(
      "dl",
      { class: "kv" },
      h("dt", {}, "The outside world sees"),
      h("dd", {}, s.running ? seen : "Nothing: the VPN is stopped"),
      h("dt", {}, "Forwarded port"),
      h("dd", {}, s.forwarded_port ? String(s.forwarded_port) : "None"),
      h("dt", {}, "Server countries"),
      h("dd", {}, "As Gluetun's settings file sets them (SERVER_COUNTRIES); not changed from here"),
    ),
    h("p", { class: "note" }, regular(checked)),
  ];
}

// What a check for leaks found: the verdict in a word, what it means, and who looks names up.
const VERDICTS = {
  hidden: ["have", "It hides the server"],
  exposed: ["failed", "It doesn't hide everything"],
  unsure: ["off", "Can't say"],
};
function leaks(report) {
  const names = report.resolvers.map((r) => [r.organization || "Someone unnamed", r.country && `(${r.country})`].filter(Boolean).join(" "));
  return [
    h("h4", { tabindex: "-1" }, "Check for leaks"),
    h("p", {}, stateLabel(...VERDICTS[report.verdict])),
    h("p", {}, report.message),
    names.length ? h("p", { class: "note" }, `Names are looked up by ${new Intl.ListFormat(undefined).format(names)}.`) : null,
  ];
}

export function vpnCard(ctx) {
  const shown = h("div", { role: "status" });
  const room = h("div");
  const found = h("div");
  const buttons = h("div", { class: "form-actions" });
  let checked = { at: null, trouble: null };
  const draw = (view) => {
    shown.replaceChildren(...facts(view, checked));
    const ready = view.set_up && !view.trouble;
    const act = (label, action, ask) => {
      const b = h("button", { type: "button", class: "quiet", disabled: !ready }, label);
      const run = async () => {
        const after = await api(`/vpn/${action}`, { method: "POST" });
        room.replaceChildren();
        announce(`VPN: ${label.toLowerCase().replace("…", "")} done`);
        draw(after);
      };
      b.addEventListener("click", () => {
        if (!ask) {
          run().catch((err) => (err instanceof SignedOut ? ctx.signedOut() : room.replaceChildren(h("p", { class: "error", role: "alert" }, err.message))));
          return;
        }
        askFirst(room, { question: ask, confirm: label.replace("…", ""), keep: "Keep it running", back: b, signedOut: ctx.signedOut, run });
      });
      return b;
    };
    const running = view.state?.running;
    const startOrStop =
      running === false
        ? act("Start", "start")
        : act("Stop…", "stop", "Stop the VPN? Soulseek, the trailer downloader and the services sent through its proxy can't reach anything until it's started again; nothing goes direct meanwhile.");
    buttons.replaceChildren(
      startOrStop,
      act("Restart…", "restart", "Restart the VPN? What goes through it waits for a few seconds while it reconnects."),
      check(ready && running),
      h("button", { type: "button", class: "quiet", onclick: () => load() }, "Ask again"),
    );
  };
  // It goes outside, so what's asked and what they see is said first.
  const check = (possible) => {
    const b = h("button", { type: "button", class: "quiet", disabled: !possible }, "Check for leaks…");
    const run = async () => {
      found.replaceChildren();
      const report = await api("/vpn/leak-check", { method: "POST" });
      room.replaceChildren();
      found.replaceChildren(...leaks(report).filter(Boolean));
      found.firstChild.focus();
    };
    b.addEventListener("click", () =>
      askFirst(room, {
        question:
          "This asks two services outside. ipify (api.ipify.org) sees your own address and the VPN's; Mullvad's DNS check (am.i.mullvad.net) sees the VPN's address and a random word. Nothing else goes with it, and your own address isn't kept. It takes up to 15 seconds.",
        confirm: "Check now",
        danger: false,
        back: b,
        signedOut: ctx.signedOut,
        run,
      }),
    );
    return b;
  };
  const load = async () => {
    shown.replaceChildren(h("p", { class: "note" }, "Asking Gluetun…"));
    try {
      let view;
      [view, checked] = await Promise.all([api("/vpn"), api("/vpn/checked")]);
      draw(view);
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      shown.replaceChildren(h("p", { class: "error" }, `Couldn't ask: ${err.message}`));
    }
  };
  load();
  return h("div", { class: "vpn-card" }, h("h4", {}, "How it is"), shown, buttons, room, found);
}
