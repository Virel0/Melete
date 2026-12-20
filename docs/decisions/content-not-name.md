Decision: a music file's kind is told by its content, never by a guess. The tag reader reads a file only as a kind its first bytes show (after an ID3v2 tag), or, when they show nothing, the kind its name says; a kind found only by searching the file for something like an MPEG or AAC frame, against its name or in a file that starts as another container, is refused, and the file is left to ffprobe. Fixing an album at import asks ffprobe what each track is and writes a tag only into a file the tag reader opened as that kind; content it can't tag, such as FLAC in Ogg, stays as it came.

Why: The tag reader doesn't know FLAC in Ogg and, searching such a file for a frame, can "open" it as MP3 or AAC. It then read a wrong length and codec, and an album fix wrote an ID3 tag into the front of the Ogg file. A wrong tag in a library file is worse than none, so the write is checked against the content, failing closed.

Date: 2026-12-19
