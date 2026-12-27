Decision: Offer Auto alongside the fixed H.264 sizes for a private
download preview when HD is enabled and the browser supports H.264
and AAC through MediaSource. Direct playback stays the default. Each
conversion choice starts at 360p. Only Auto chooses the bundled HLS
player over a native one. If it cannot start that player, the browser
can still open the same 360p playlist with native HLS.

Use the existing playlist with a discontinuity before each new cut.
Ask only for numbered segments from the original selection. The server
continues to authorize each request and check its own height limit.
Use the delay to first byte as a conservative estimate of setup,
source reads and conversion. Measure delivery from the bytes and time
after that. Increase by one size after two consecutive samples with
at least two seconds in reserve and headroom for a more expensive cut.
Estimate cost using pixel count and a minimum rate for the larger
picture. These are estimates because content and latency can vary.

Drop one step if a cut takes three quarters of its playback time.
A late cut, stall, seek or retry starts low again. Do not replay a
failed conversion as a direct download. Close when authorization
is lost. Keep the measurements in this preview only. There are no
extra measurement requests, storage writes or reports to the server.

Why: A fast connection can still wait for a busy processor or a slow
remote source. A single recent speed reading cannot account for both
that time and the work of a larger conversion.

Date: 2026-12-26
