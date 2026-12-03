// A watch party guest's player: the household's own, as far as a guest's stream allows. The
// picture fills the screen with the party's title on it, Melete's controls over it (the seek bar,
// play, the sound, full screen, Skip intro) and the same menus: Subtitles and audio, Settings
// (their quality) and Watch together (who's in it, and Leave). Why the picture is black or still is said on it,
// as on the household's (player-state.js).
//
// guestStage(video, title, lowered) → { stage, card, bodies: { listen, settings, together }, showFile,
// stop }: the stage for the page, the state card, the menus' bodies for guest-party.js to fill as
// the party changes, `showFile(file, streamBase)` to give the seek bar the file's chapters,
// credits and previews once it plays (`/party/file`, its sheets from the guest's own stream), and
// what takes the page-wide listeners away on leaving. `lowered()` is asked when the picture
// stalls, and lowers the guest's Auto quality (true when it did). Its Skip buttons skip for everyone, by
// hand only, as a household member's do in a party (skip-buttons.js).

import { h } from "/web/lib.js";
import { controlBar } from "/web/player-controls.js";
import { panelButtons } from "/web/player-menus.js";
import { skipButtons } from "/web/skip-buttons.js";
import { previewBar } from "/web/player-previews.js";
import { stageFullscreen } from "/web/player-keys.js";
import { stateCard } from "/web/player-state.js";

export function guestStage(video, title, lowered = null) {
  const bodies = {
    listen: h("div", { class: "guest-menu" }),
    settings: h("div", { class: "guest-menu" }),
    together: h("div", { class: "guest-menu together" }),
  };
  // A stall lowers the guest's Auto quality (auto-quality.js).
  const card = stateCard({ video }, { lowered });
  const top = h("div", { class: "stage-top" }, h("div", { class: "player-head" }, h("h1", { class: "player-title" }, title)));
  // Skip recap, intro, credits and preview, once the file's marks come: for everyone, by hand.
  const over = h("div", { class: "stage-over" });
  const stage = h("div", { class: "stage player-stage guest-stage" }, video, card.el, top, over);
  const panels = panelButtons(
    [
      { name: "subtitles", label: "Subtitles and audio", short: "Subtitles", body: [bodies.listen] },
      { name: "settings", label: "Settings", body: [bodies.settings] },
      { name: "together", label: "Watch together", short: "Together", body: [bodies.together] },
    ],
    () => controls?.wake(),
  );
  const seek = h("div", { class: "scrub-slot" }, previewBar(video, null, null, { trickplay: false }));
  const showFile = (file, streamBase) => {
    seek.replaceChildren(
      previewBar(video, file.id, streamBase, { trickplay: Boolean(file.trickplay), chapters: file.chapters ?? [], credits: file.segments?.credits ?? null, indexPath: "/party/trickplay" }),
    );
    over.replaceChildren(...[skipButtons(video, file.segments, null, { together: () => true })].filter(Boolean));
  };
  const { fullscreen, onFullscreen } = stageFullscreen(video, stage);
  const controls = controlBar(video, stage, { seek, panels, fullscreen });
  stage.append(controls.el);
  document.addEventListener("fullscreenchange", onFullscreen);
  const stop = () => {
    controls.stop();
    panels.stop();
    document.removeEventListener("fullscreenchange", onFullscreen);
  };
  return { stage, card, bodies, showFile, stop };
}
