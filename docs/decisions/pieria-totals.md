Decision: With the pieria feature and the corresponding helper enabled,
log cumulative counts at info level every 100 decisions of each kind.
Read the latest total for a kind since process start. Never add snapshots.

- Probe counts library extension skips and completed native probe answers.
  A non-native answer selects ffprobe. A failed initial disk check, disabled
  trials and comparison-only runs are outside these numbers.
- Playlist counts main playlist requests reaching the configured library
  remuxer, including reuse of a plan and cached refusals. A decline may
  select FFmpeg or refuse a request that requires the native route.
- Preparation counts completed preflights including required-copy checks.
  Concurrent requests sharing a preparation count that preparation once.
- Segment counts native media cuts attempted after preparation, including
  retries. A failed cut is declined. The preflight cut, initialization
  maps, invalid names and requests rejected before cutting are excluded.

Each decision contributes to exactly one field. Used means the native
operation succeeded. Bypassed means the input was outside the trial.
Busy covers capacity or slot limits. Read covers source errors and
version changes. Unavailable covers an unavailable helper or unexpected
exit. Timed_out records an explicit timeout. Invalid includes malformed
and oversized answers. Declined covers unsupported or rejected probes,
unsuccessful plans or cuts and previously failed sessions. A lower-level
failure without a specific cause stays in declined.

Why: Keep the playback and scanning decisions independent. A failed
segment need not lead to a new playlist. No counter proves the player
finished playback or the fallback succeeded. There is no outgoing request,
new endpoint, record per file or persistent counter. The server's usual
log retention and access controls still apply.

Date: 2026-12-26
