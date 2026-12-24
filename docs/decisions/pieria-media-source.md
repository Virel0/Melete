Decision: Serve Pieria probes and keyframe comparisons through one
seekable media interface. Keep the open descriptor and the size it
reported when opened. Reject any answer whose length differs from the
validated request before writing media bytes to the command.

Why: A probe can revisit the same bytes or seek backwards while other
readers use the file. Positional reads avoid sharing a cursor or opening
a replacement at the same path. An unlinked temporary file stays readable.
A truncated range fails the comparison. The interface lets a future remote
reader keep its connection details inside Melete. This change only opens
regular local files and adds no new network access.

Date: 2026-12-22
