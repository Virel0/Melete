Decision: In a build with the pieria feature, set MELETE_PIERIA_PREVIEW
to an absolute trusted helper with transcode-source. Unset and restart
to remove the option. Existing uncapped preview permissions still apply.
Conversion is an explicit choice, never an automatic download or retry.

GET the existing watch selector with ?convert=main for a VOD playlist.
Each relative ?convert=N uses the same admin login and a new verified
reader. No credential, path or selector goes in the playlist or helper
arguments. Recheck the login before and after reads, during computation
and before returning a response. Keep the direct option for anything
unsupported or unavailable.

Only try SDR MP4 with a single H.264 or HEVC video and optionally
one mono or stereo AAC-LC track. Use CPU H.264 at up to 360 lines by default and
copy audio. Limit the run to one conversion request at a time, 45 seconds
overall, and the existing per-command source read limits. A fresh probe
and each converted part can cost additional network traffic. Prefer a
helper with indexed audio seeks on long sources.

An independent request starts at its chosen four-second cut. Combine
the short tail with the final cut. Ask for no more than two output
segments, cap each file at 12 MiB, use a private temporary directory
and discard it with the request. For an intermediate cut, Pieria first
renames the finished transport and atomically publishes its duration
and name. Stop the remaining work once this is visible. For a completed
run require a matching count and successful exit. Check the requested
name, duration and packet framing. Never send partial files, helper logs
or private filesystem names to the player.

Why: An incompatible player should be able to request a different
video codec without importing a movie. Independent parts allow a
seek without keeping a full transcode. Conversion need not be fast
enough on every CPU. A small read cache cannot replace network speed.

Optional HD previews

Set MELETE_PIERIA_PREVIEW_HEIGHT to 720 or 1080 and restart to offer
HD choices. An absent or unrecognized setting keeps the 360p ceiling.
The client still starts at 360p for each new choice. Request a higher
limit with ?convert=main&height=720 or ?convert=main&height=1080.
The playlist carries that choice into each cut. The server checks the
limit again for every request. Lowering the ceiling invalidates requests
above it. No per-user preference or viewing history is stored.

Fit the video within 640 by 360, 1280 by 720 or 1920 by 1080. Keep
the shape to the nearest even pixel and never enlarge a small source.
Reject odd source sizes and scaled dimensions below 16 pixels.
The CPU path, one-job limit, timeout, read and disk caps apply at every
size. A busy CPU or very detailed HD material can still exceed a limit.
Reopen at a lower quality or play the original when this happens.

Date: 2026-12-26
