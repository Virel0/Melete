Decision: When two consecutive samples of at least two seconds each show
  positive delivery below 90% of playback speed, the Downloads player can
  refill for the shortfall over twenty seconds at the faster of those rates.
  Only an actual stall starts a refill. When a first refill reaches its
  original goal and delivery has outpaced playback for two seconds, the
  player can resume. Keep the cap of nine seconds of media, the twelve
  second limit with continued progress and the viewer's controls.

Why: A shared connection can deliver continuously while the buffer drains.
  Waiting longer at the first stall can cover the time until smooth playback
  resets the stall count. Measure only this player's contiguous buffer.
  There is no need to identify other viewers or send or store observations.

Date: 2026-12-31
