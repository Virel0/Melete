// A WireGuard config made by Melete, for a guest's or a household device's WireGuard app: saved
// as a file, or shown as the QR code the server drew. Both hold that one device's private key.

import { h } from "/web/lib.js";

// Saves `text` as the file `name`, as a download.
export function saveConfig(name, text) {
  const url = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
  const a = h("a", { href: url, download: name });
  document.body.append(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

// The server's SVG of the config, hidden until its button shows it: { button, figure }, both
// null if `svgText` isn't an SVG element.
export function qrToggle(svgText, { id, label, caption }) {
  const figure = svgText ? qrFigure(svgText, id, label, caption) : null;
  if (!figure) return { button: null, figure: null };
  const button = h("button", { type: "button", class: "quiet", "aria-expanded": "false", "aria-controls": id }, "Show QR code");
  button.addEventListener("click", () => {
    figure.hidden = !figure.hidden;
    button.setAttribute("aria-expanded", String(!figure.hidden));
    button.textContent = figure.hidden ? "Show QR code" : "Hide QR code";
  });
  return { button, figure };
}

// The server's SVG, as an element of the page; null if it isn't one.
function qrFigure(text, id, label, caption) {
  const svg = new DOMParser().parseFromString(text, "image/svg+xml").documentElement;
  if (svg.namespaceURI !== "http://www.w3.org/2000/svg" || svg.localName !== "svg") return null;
  // Sized by the page; its viewBox keeps it square.
  svg.removeAttribute("width");
  svg.removeAttribute("height");
  svg.setAttribute("role", "img");
  svg.setAttribute("aria-label", label);
  return h("figure", { class: "tunnel-qr", id, hidden: true }, document.importNode(svg, true), h("figcaption", { class: "note" }, caption));
}
