Decision: After playback starts, a watch-only preview can mark the first
two retry checks with the fixed X-Melete-Check-Gap header. Only a direct
HEAD without a range or query qualifies. On a failed verified read from
an active public torrent, remember one piece window in the selector's
memory. Consult it at most twice and only within twenty seconds. Include
up to three following whole pieces in this file, with at most one extra
MiB. A new direct GET invalidates earlier reads and probes. A fresh
Deluge map with up to 32,768 entries can defer the reload with the usual
pending reply. Keep the six checks, slowing only prolonged gaps. A marked HEAD
that returns 503 with Retry-After 2 can preserve a missed reopen once
playback advances for at least one second after the gap. Allow up to two
extra ordinary checks, each after 45 seconds, for at most six automatic
reopens in total. A seek away from the saved position drops this
allowance. Ten seconds of sustained playback resets the retry budget.

Why: A normal HEAD can succeed while the required bytes are missing.
Reloading can fetch the opening data again and play only a fraction of
a second before the next hole. The browser hides the failed offset.
Melete already knows which piece failed verification. Keep the hint in
the existing login-bound selection and out of storage and responses.
A check requests the whole map for this torrent alongside its normal
status, sending no position. A missing or malformed map gives no advice.
A stale map or a newly available backup can make waiting unnecessary,
so leave later attempts free to retry directly. Every read must still
pass its access and verification checks.

Date: 2026-12-29
