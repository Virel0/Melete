// The player's progress, told to the server (player.js): where the video is every 10 seconds
// while it plays, on pausing, and as the tab goes.

import { SignedOut, api } from "/web/lib.js";

const REPORT_EVERY_MS = 10_000;

// The language of the audio playing: the track chosen, else the file's default.
function heard(s) {
  const tracks = s.info?.media?.audio ?? [];
  const track = tracks.find((a) => a.index === s.choice?.audio) ?? tracks.find((a) => a.default) ?? tracks[0];
  return track?.language ?? null;
}

// Reports the position every 10 seconds while playing, on pausing, and as the tab goes. Returns
// `report`, and the timer and pagehide listener to stop on leaving.
export function startReports(s, restart) {
  let lastReported = -1;
  const report = (keepalive = false) => {
    const position = s.video.currentTime;
    if (!s.keepsProgress || !s.mode || !Number.isFinite(position) || position === lastReported) return;
    lastReported = position;
    const duration = Number.isFinite(s.video.duration) && s.video.duration > 0 ? s.video.duration : null;
    api(`/files/${s.fileId}/progress`, {
      method: "PUT",
      body: {
        position_seconds: Math.min(position, 604800),
        duration_seconds: duration && Math.min(duration, 604800),
        restart,
        audio_language: heard(s),
      },
      keepalive,
    }).catch((err) => {
      if (err instanceof SignedOut) s.ctx.signedOut();
    });
  };
  const timer = setInterval(() => {
    if (!s.video.paused) report();
  }, REPORT_EVERY_MS);
  s.video.addEventListener("pause", () => report());
  const onHide = () => report(true);
  addEventListener("pagehide", onHide);
  return { report, timer, onHide };
}
