// A watch party guest's player: the household's own, as far as a guest's stream allows. The
// picture fills the screen with the party's title on it, Melete's controls over it (the seek bar,
// play, the sound, full screen) and the same menus: Subtitles and audio, Settings (their quality)
// and Watch together (who's in it, and Leave). Why the picture is black or still is said on it,
// as on the household's (player-state.js).
//
// guestStage(video, title) → { stage, card, bodies: { listen, settings, together }, stop }: the
// stage for the page, the state card, the menus' bodies for guest-party.js to fill as the party
// changes, and what takes the page-wide listeners away on leaving.
//
// The seek bar has no chapters, intro or credits marks or previews yet: the server doesn't yet
// give them to guests.

import { h } from "/web/lib.js";
import { controlBar } from "/web/player-controls.js";
import { panelButtons } from "/web/player-menus.js";
import { previewBar } from "/web/player-previews.js";
import { stageFullscreen } from "/web/player-keys.js";
import { stateCard } from "/web/player-state.js";

export function guestStage(video, title) {
  const bodies = {
    listen: h("div", { class: "guest-menu" }),
    settings: h("div", { class: "guest-menu" }),
    together: h("div", { class: "guest-menu together" }),
  };
  const card = stateCard({ video });
  const top = h("div", { class: "stage-top" }, h("div", { class: "player-head" }, h("h1", { class: "player-title" }, title)));
  const stage = h("div", { class: "stage player-stage guest-stage" }, video, card.el, top);
  const panels = panelButtons(
    [
      { name: "subtitles", label: "Subtitles and audio", short: "Subtitles", body: [bodies.listen] },
      { name: "settings", label: "Settings", body: [bodies.settings] },
      { name: "together", label: "Watch together", short: "Together", body: [bodies.together] },
    ],
    () => controls?.wake(),
  );
  const seek = previewBar(video, null, null, { trickplay: false });
  const { fullscreen, onFullscreen } = stageFullscreen(video, stage);
  const controls = controlBar(video, stage, { seek, panels, fullscreen });
  stage.append(controls.el);
  document.addEventListener("fullscreenchange", onFullscreen);
  const stop = () => {
    controls.stop();
    panels.stop();
    document.removeEventListener("fullscreenchange", onFullscreen);
  };
  return { stage, card, bodies, stop };
}
