Decision: With the pieria feature, set MELETE_PIERIA_KEYFRAMES to an
absolute path to a trusted Pieria CLI supporting keyframes-source to
compare segment starts, audio boundaries and seek offsets after a fresh
reference index. Reuse the bounded file reader, cap output at 16 MiB
and allow only one background comparison. Leave cached data unchanged.
Log elapsed time and agreement flags or a fixed failure category.
Unset the variable and restart to stop the comparisons.

Why: A matching stream summary can hide different boundaries on seeks.
A second index can cost disk bandwidth. Skip samples while busy and
when the index needs more data than the reader allows.

Date: 2026-12-21
