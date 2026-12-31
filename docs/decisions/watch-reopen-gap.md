Decision: A direct watch-only seek can use its second gap probe on the
third retry if the first probe confirmed a wait in at least a second.
Require an ordinary reopen, restored metadata, another network error
and fresh waiting advice. Check at two seconds instead of eight. If
the marked HEAD still returns 503 with Retry-After 2 and Accept-Ranges
bytes, wait the remaining six seconds after the response before making
the usual authenticated media request. Keep the six-check limit.
Other failures still go through the normal retry and access rules.

Why: A piece can arrive just after an unsuccessful reopen on a slow
connection. A blind early reload can miss the same piece again and
leave the viewer waiting for a much longer retry. Spend an existing
check early and keep the original delay before reopening if the gap
persists. Response times can vary, so arrival near a boundary can still
mean a longer wait. The server checks access on every media request.
Stop, pause, a new seek or leaving cancels the wait. No new signals,
positions or timings are sent or stored.

Date: 2026-12-31
