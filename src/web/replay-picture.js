// A picture of one Replay card to keep or share, upright or square, made on this device: the
// card is laid out off screen at the picture's size and painted onto a canvas as the browser
// laid it out, so it always looks like the card. Nothing is uploaded, and no name is on it
// unless one is typed.
//
// offerPicture({ name, year, make }) opens the dialog; make() gives a fresh stage with the card.

import { icon } from "/web/icons.js";
import { h } from "/web/lib.js";

// CSS pixels laid out, and how much larger the picture is.
const SHAPES = {
  upright: { label: "Upright", width: 360, height: 640, scale: 3 },
  square: { label: "Square", width: 540, height: 540, scale: 2 },
};

export function offerPicture({ name, year, make }) {
  let shape = "upright";
  let latest = 0;
  const canvas = h("canvas", { role: "img", "aria-label": `The picture of this card: ${name}` });
  const note = h("p", { class: "note", role: "status" });
  const typed = h("input", { type: "text", id: "replay-name", maxlength: "40", autocomplete: "off" });
  const save = h("button", { type: "button" }, "Save picture");
  const send = h("button", { type: "button", class: "quiet", hidden: true }, icon("share"), "Share");
  const close = h("button", { type: "button", class: "quiet" }, "Close");
  const choices = Object.entries(SHAPES).map(([key, { label }]) =>
    h("label", { class: "segment" }, h("input", { type: "radio", class: "visually-hidden", name: "replay-shape", value: key, checked: key === shape }), label),
  );
  const dialog = h(
    "dialog",
    { class: "replay-picture", "aria-labelledby": "replay-picture-title" },
    h("h2", { id: "replay-picture-title" }, "A picture of this card"),
    h(
      "div",
      { class: "replay-picture-parts" },
      canvas,
      h(
        "div",
        {},
        h("p", { class: "note" }, "This device makes the picture. Nothing is uploaded and there's no link."),
        h("fieldset", { class: "appearance" }, h("legend", { class: "visually-hidden" }, "Shape"), choices),
        h("label", { for: "replay-name" }, "Your name on it (optional)"),
        typed,
        h("div", { class: "row-actions" }, save, send, close),
        note,
      ),
    ),
  );
  const file = async () => {
    const blob = await new Promise((done) => canvas.toBlob(done, "image/png"));
    return new File([blob], `replay-${year}-${name.toLowerCase().replaceAll(" ", "-")}.png`, { type: "image/png" });
  };
  const draw = async () => {
    const mine = ++latest;
    const { width, height, scale } = SHAPES[shape];
    const stage = make();
    const mark = h("div", { class: "replay-mark" }, h("span", {}, `Melete Replay ${year}`), h("span", { class: "clip" }, typed.value.trim()));
    stage.querySelector(".replay-progress").replaceWith(mark);
    stage.classList.add("off-screen");
    stage.inert = true;
    stage.style.setProperty("--picture-width", `${width}px`);
    stage.style.setProperty("--picture-height", `${height}px`);
    document.body.append(stage);
    try {
      await Promise.all([document.fonts.ready, ...[...stage.querySelectorAll("img")].map((img) => img.decode().catch(() => {}))]);
      if (mine !== latest) return;
      canvas.width = width * scale;
      canvas.height = height * scale;
      paint(canvas.getContext("2d"), stage, scale);
      note.textContent = "";
    } catch {
      note.textContent = "Couldn't make the picture in this browser.";
      save.disabled = true;
    } finally {
      stage.remove();
    }
    // Sharing needs a browser that takes files, which most only do over HTTPS.
    send.hidden = save.disabled || !navigator.canShare?.({ files: [await file()] });
  };
  dialog.addEventListener("change", (event) => {
    if (event.target.name === "replay-shape") shape = event.target.value;
    draw();
  });
  save.addEventListener("click", async () => {
    const made = await file();
    const url = URL.createObjectURL(made);
    const link = h("a", { href: url, download: made.name });
    dialog.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
    note.textContent = "Saved to your downloads.";
  });
  send.addEventListener("click", async () => {
    try {
      await navigator.share({ files: [await file()] });
    } catch (err) {
      if (err.name !== "AbortError") note.textContent = "Couldn't share it from here. Save it instead.";
    }
  });
  close.addEventListener("click", () => dialog.close());
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
  draw();
}

// Paints an element of the page as it's laid out: grounds, pictures, lines of text and the
// dial's SVG shapes, which is all a card is made of.
function paint(ctx, root, scale) {
  const origin = root.getBoundingClientRect();
  const place = () => ctx.setTransform(scale, 0, 0, scale, -origin.left * scale, -origin.top * scale);
  const element = (el) => {
    const style = getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden") return;
    const box = el.getBoundingClientRect();
    ctx.save();
    ctx.globalAlpha *= Number(style.opacity);
    const shape = new Path2D();
    shape.roundRect(box.left, box.top, box.width, box.height, corners(style, box));
    ctx.fillStyle = style.backgroundColor;
    ctx.fill(shape);
    if (style.overflow !== "visible") ctx.clip(shape);
    if (el instanceof HTMLImageElement) picture(el, style, box);
    else if (el instanceof SVGElement) drawing(el);
    else for (const child of el.childNodes) child.nodeType === Node.TEXT_NODE ? text(child, el, style) : child.nodeType === Node.ELEMENT_NODE && element(child);
    if (el.classList.contains("replay-behind")) shade(getComputedStyle(el, "::after"), box);
    ctx.restore();
  };
  // As `object-fit: cover` lays it.
  const picture = (img, style, box) => {
    if (!img.naturalWidth) return;
    const by = Math.max(box.width / img.naturalWidth, box.height / img.naturalHeight);
    const [width, height] = [box.width / by, box.height / by];
    const [x, y] = style.objectPosition.split(" ").map((part) => (parseFloat(part) || 0) / 100);
    ctx.drawImage(img, (img.naturalWidth - width) * x, (img.naturalHeight - height) * y, width, height, box.left, box.top, box.width, box.height);
  };
  // The dark over the artwork, from the stops its own CSS gives.
  const shade = (style, box) => {
    const ground = ctx.createLinearGradient(0, box.top, 0, box.bottom);
    const stops = [...style.backgroundImage.matchAll(/(rgba?\([^)]*\))(?:\s+([\d.]+)%)?/g)];
    stops.forEach(([, colour, at], i) => ground.addColorStop(at ? Number(at) / 100 : i / (stops.length - 1), colour));
    ctx.fillStyle = ground;
    ctx.fillRect(box.left, box.top, box.width, box.height);
  };
  const pen = (style, colour) => {
    ctx.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    if ("letterSpacing" in ctx) ctx.letterSpacing = style.letterSpacing === "normal" ? "0px" : style.letterSpacing;
    ctx.fillStyle = colour;
  };
  // A text's lines where the browser broke them.
  const text = (node, el, style) => {
    if (!node.data.trim()) return;
    pen(style, style.color);
    const range = document.createRange();
    const lines = [];
    for (let i = 0; i < node.length; i++) {
      range.setStart(node, i);
      range.setEnd(node, i + 1);
      const box = range.getClientRects()[0];
      if (!box) continue;
      const line = lines.at(-1);
      if (line && Math.abs(line.top - box.top) < box.height / 2) {
        line.said += node.data[i];
        line.right = Math.max(line.right, box.right);
      } else lines.push({ left: box.left, right: box.right, top: box.top, said: node.data[i] });
    }
    for (const line of lines) {
      const room = el.getBoundingClientRect().right - line.left;
      let said = line.said.trimEnd();
      if (style.textOverflow === "ellipsis" && ctx.measureText(said).width > room + 1) {
        while (said && ctx.measureText(`${said}…`).width > room) said = said.slice(0, -1);
        said = `${said.trimEnd()}…`;
      }
      // Figures of one width aren't the canvas's to choose, so what ends in line is set from there.
      const ends = style.textAlign === "end";
      ctx.textAlign = ends ? "right" : "left";
      ctx.fillText(said, ends ? line.right : line.left, line.top + ctx.measureText(said).fontBoundingBoxAscent);
    }
  };
  const drawing = (svg) => {
    for (const part of svg.querySelectorAll("rect, text")) {
      const style = getComputedStyle(part);
      const { a, b, c, d, e, f } = part.getScreenCTM();
      ctx.save();
      ctx.globalAlpha *= Number(style.opacity);
      ctx.transform(a, b, c, d, e, f);
      const of = (name) => Number(part.getAttribute(name));
      if (part.localName === "text") {
        pen(style, style.fill);
        ctx.textAlign = "center";
        ctx.fillText(part.textContent, of("x"), of("y"));
      } else {
        ctx.beginPath();
        ctx.roundRect(of("x"), of("y"), of("width"), of("height"), of("rx"));
        ctx.fillStyle = style.fill;
        ctx.fill();
      }
      ctx.restore();
    }
  };
  place();
  element(root);
}

// A box's four corner radii in pixels, from its style.
function corners(style, box) {
  return ["TopLeft", "TopRight", "BottomRight", "BottomLeft"].map((corner) => {
    const said = style[`border${corner}Radius`].split(" ")[0];
    return said.endsWith("%") ? (parseFloat(said) / 100) * box.width : parseFloat(said) || 0;
  });
}
