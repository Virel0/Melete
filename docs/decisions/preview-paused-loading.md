Decision: An explicit readiness or startup buffer check can end early
if the browser stays idle with the same playable reserve for three
seconds. Require at least one second at the selected playback speed
and count only the buffered range at the playhead. Report the reserve
and warn that playback can stall. Restore the previous preload hint
and leave Play to the viewer. Keep the original deadlines while the
browser is loading or has no playable reserve.

Why: A paused browser may suspend downloading after a fixed number of
bytes. A high bitrate can leave just a few playable seconds, so waiting
for a longer reserve can waste the whole check. The observed amount
says nothing about future delivery. The check uses the open player
without extra network probes, a second cache or stored measurements.

Date: 2026-12-29
