// A dry run only. Never connect to either address or put them in a link.
import { field, group } from "/web/forms.js";
import { api, h, SignedOut } from "/web/lib.js";

const note = (text) => h("p", { class: "note" }, text);

function localMessage(status) {
  switch (status) {
    case "running_match": return "Tailscale is running on this server and reports the entered server IP. This does not test the port, firewall, or device connection.";
    case "running_mismatch": return "Tailscale is running, but this server has a different Tailscale IP. Check the server IP and address family.";
    case "running_unassigned": return "Tailscale is running without an assigned IP. Check the server’s Tailscale settings.";
    case "disabled": return "Local checks are off. The operator can set MELETE_TAILSCALE_CLI to the absolute path of the Tailscale program and restart Melete.";
    case "busy": return "Another local check is running. Try again shortly.";
    case "stopped": return "Tailscale is stopped. Start it on the server and check again.";
    case "starting": return "Tailscale is starting. Check again shortly.";
    case "sign_in": return "Sign in to Tailscale on the server and check again.";
    case "approval": return "Ask your tailnet administrator to approve this server.";
    default: return "Local status is unavailable. Check the program, permissions and Tailscale daemon on the server.";
  }
}

function preview(result, requested) {
  if (result.trusted_proxy) {
    return [note("This device matches a trusted proxy. Keep personal devices out of MELETE_TRUSTED_PROXIES before setting up direct access.")];
  }
  const local = requested ? [note(localMessage(result.local_status))] : [];
  const parts = result.current_parts.join(", ") || "nothing";
  const limit = result.max_bitrate ? ` (video up to ${result.max_bitrate / 1_000_000} Mbps)` : "";
  const findings = [
    ...local,
    h("p", {}, "Server address ", h("code", {}, result.server)),
    note(result.same_peer
      ? "The direct connection to Melete has this device IP. That alone cannot verify Tailscale membership."
      : "This request arrived from a different address. Check the device IP and use a direct connection."),
    note(`The current network rules allow ${parts}${limit}. Account permissions still apply.`),
  ];
  if ((requested && result.local_status !== "running_match") || !result.rule) {
    return [...findings, note("No rule suggested. Check the server setup, or turn off the local check for a manual preview.")];
  }
  return [
    ...findings,
    result.unrestricted
      ? note("No network restrictions are set. Keep an explicit home rule with admin access when enabling rules or you could lock yourself out.")
      : note(result.matched
        ? "An existing rule already matches. Put the device rule before that rule. The first match wins."
        : "Keep an admin route you can use. The proposed rule allows media access only."),
    h("p", {}, "Suggested entry for MELETE_WAYS_IN in .env"),
    h("code", {}, result.rule),
    note("Separate entries with a semicolon and restart Melete after editing. Nothing has been changed."),
  ];
}

export function tailscale(ctx) {
  const ip = () => h("input", { type: "text", autocomplete: "off", spellcheck: "false", required: true, maxlength: 45 });
  const server = ip();
  const device = ip();
  const port = h("input", { type: "number", min: 1, max: 65535, value: 8100, required: true });
  const access = h("select", {},
    h("option", { value: "music" }, "Music"),
    h("option", { value: "video" }, "Video"),
    h("option", { value: "both" }, "Music and video"),
  );
  const limit = h("input", { type: "number", min: 0, max: 200, value: 0, disabled: true });
  const local = h("input", { type: "checkbox", autocomplete: "off" });
  const result = h("div", { role: "status" });
  const button = h("button", { type: "submit" }, "Check access");
  const form = h("form", { autocomplete: "off" },
    field("ts-server", "Server Tailscale IP", server, "Leave blank with the local check enabled to find one server IP matching the device’s IP version.").box,
    field("ts-port", "Melete port", port).box,
    field("ts-device", "Device Tailscale IP", device, "Use two different IPv4 addresses or two different IPv6 addresses.").box,
    field("ts-access", "Proposed access", access).box,
    field("ts-limit", "Video limit in Mbps", limit, "0 means no limit.").box,
    field("ts-local", "Also check Tailscale on the server", local,
      "When enabled by the operator, compare the server IP against local Tailscale status. No peer list or device probes.").box,
    button, result,
  );
  let version = 0;
  form.addEventListener("input", () => {
    ++version;
    server.required = !local.checked;
    limit.disabled = access.value === "music";
    result.replaceChildren();
  });
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (button.disabled) return;
    button.disabled = true;
    const current = ++version;
    const requested = local.checked;
    result.replaceChildren(note(requested ? "Checking local Tailscale and access rules…" : "Checking access rules…"));
    try {
      const answer = await api("/tunnel/tailscale", { method: "POST", body: {
        server: server.value.trim() || (requested ? "auto" : ""), device: device.value.trim(), port: Number(port.value),
        access: access.value, video_mbps: limit.disabled ? 0 : Number(limit.value),
        ...(requested ? { local_status: true } : {}),
      } });
      if (ctx.current() && current === version) result.replaceChildren(...preview(answer, requested));
    } catch (err) {
      if (err instanceof SignedOut) return ctx.signedOut();
      if (ctx.current() && current === version) result.replaceChildren(note(err.message));
    } finally {
      button.disabled = false;
    }
  });
  const panel = h("details", {},
    h("summary", {}, "Check one device on an existing tailnet"),
    note("For direct connections only. Restrict access with your tailnet policy and host firewall first. Check access sends the entered addresses to this Melete server to preview its current rules. Melete saves neither input and never contacts the supplied addresses."),
    form,
  );
  panel.addEventListener("toggle", () => {
    if (panel.open) return;
    ++version;
    form.reset();
    local.checked = false;
    server.required = true;
    limit.disabled = true;
    result.replaceChildren();
  });
  return group("Tailscale", panel);
}
