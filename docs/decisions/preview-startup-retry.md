Decision: During an active download or watch-only stream, keep the startup retry
budget if a reload fails before metadata arrives. After the first byte is readable,
use HEAD to recheck access before the next reload. Stop on a refused login, a
closed preview or an exhausted retry budget.

Why: A one-byte check can succeed while the next piece is still missing. Browsers
can report an unsupported video in that case. A bounded retry gives the download
time to catch up without adding more one-byte probes. A completed download keeps
its usual format error.

Date: 2026-12-28
