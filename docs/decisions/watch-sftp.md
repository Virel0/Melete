Decision: For a direct watch-only GET with at least 8 MiB to serve, allow
up to 32 SFTP reads of 128 KiB each after the initial probe. Use the
clipped HTTP range. After a successful prefix, give newly queued reads
the same 20-second SFTP timeout as a long completed preview. Keep the
25-second HTTP block deadline, whole-piece verification, per-request
connection, cancellation and login checks. Leave short ranges, HEAD,
conversions and managed downloads on their existing settings.

Why: The old queue could empty while waiting for delayed replies on a
long transfer. More, smaller requests let the sender get ahead while a
piece is verified. The maximum pending payload per file rises from about
2 MiB to 4 MiB, which can waste bandwidth on a cancelled seek. Reserve it
for requests covering at least two full queues. Longer queues can age
on slow links, so allow more time only after playback has started.

Date: 2026-12-31
