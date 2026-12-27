Decision: When the response has fresh scheduling advice for a paused
primary, recover up to four adjacent holes per supporting file open.

Why: Rechecking both tickets and opening the supporting path for each
small piece adds round trips. Keep each extra piece wholly inside the
current foreground read. Require all of them to match the same file and
alignment rule. Keep the existing live ticket, path, search, source and
digest checks. Verify every piece again against the primary before using
any part. Hold just the final verified piece after serving the block.

A failed batch may retry its first piece alone under the original
deadline, then fall back to the primary. No new background reads,
cross-request handles, remote submissions or access across logins.

Date: 2026-12-25
