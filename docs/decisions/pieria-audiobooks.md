Decision: Audiobook scans and import checks may use a checked Pieria
report. Set MELETE_PIERIA_BOOKS to the absolute path of a trusted CLI
that supports book-source. Remove the setting and restart to revert.
Comparison mode still uses the reference. Music scans are unchanged.

Use the final name only to choose the expected container. Open the
actual staged part or library file without following a final symlink.
A link inside the library is left to ffprobe, as a scan follows it.
The helper gets only the length and requested ranges through pipes.
Drop inherited environment and stderr. Do not log tags. Allow five
seconds for the helper under the existing one-minute deadline.

Use a single mono or stereo AAC-LC track in M4A or M4B, or plain
16- or 24-bit FLAC. Require 44.1 or 48 kHz, an explicit duration and
both a book title and an author. In MP4 a chapter list must have a
matching text track and named chapters covering the entire file on
millisecond boundaries. Leave other files and older CLI versions to
ffprobe. A failed file open remains unreadable.

Why: A partial title or missing author could change an import decision.
Ordinary probe-source output cannot establish that the tag area was
read completely. Keep the existing book matching rules and chapter
limits. File metadata remains an untrusted claim about the contents.

Date: 2026-12-26
