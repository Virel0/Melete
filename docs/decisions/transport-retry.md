Decision: Let the signed-in file player switch from an MPEG-TS video
copy to H.264 once for the current file. Request a new playlist on
a 422 at link creation or a fatal hls.js manifest or fragment load
failure with a 422 or 502 response. Keep the selected tracks and ask
for the current playhead, including zero. Before metadata arrives,
use the requested position when there is no current seek. When a seek
stays stuck while hls.js still retries a refused fragment, switch then
rather than loading the same copy again, and keep a paused film paused.

Why: A transport schedule can verify the opening and still encounter
a later group that exceeds a copy limit. The next player request
must pass the normal permission and bitrate checks. A new playlist
keeps the timestamps and headers of different renditions separate.
A stale player, revoked link, network interruption or ordinary
retry should never initiate this conversion. Keep the fallback reason
fixed and omit playback URLs from the diagnostic log. Native browser
HLS does not expose fragment response codes, so only the initial
link refusal is handled there.

Date: 2026-12-26
