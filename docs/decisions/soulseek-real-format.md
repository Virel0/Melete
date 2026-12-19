Decision: before a Soulseek download is imported, ffprobe says what each track is. A track whose content isn't what its name says is imported as what it is, renamed to the extension of its content, when its real quality is one the music profile it was searched with allows and, beside the album's other tracks, still of the quality the result was taken at (FLAC and FLAC 24bit count as one); otherwise the download is unsuitable: nothing is placed, it's marked failed and its result is blocklisted. A track ffprobe can't read is imported as its name says, as before; ffprobe unable to run tries again later.

Why: A Soulseek result's quality is read from its files' names and what the sharer's client reports, so a mislabelled file passed for lossless. Only the downloaded bytes say what it is. Naming a file for what it is keeps the library honest for the tag reader and players, and a quality the profile doesn't want shouldn't reach the library under another name.

Date: 2026-12-19
