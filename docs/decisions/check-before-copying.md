Decision: Before a film's or episode's download is copied home, each of its videos (extras aside) is
looked inside on the download server. Its first 8 MiB and last 1 MiB are read over SFTP into a file
in memory as long as the video, with a hole between, and ffprobe reads that. When that isn't enough
and the video is at least 384 MiB, the first 48 MiB are read, as fonts can come before the picture.
The rules are those of the check after copying: running times, and audio or subtitles in the language
the profile needs. A download that fails them is held back, blocklisted and searched for again in the
same way, with nothing copied. A video its ends don't explain, one that takes over 90 seconds, or a
download partly copied already goes on to be copied and checked whole, as does every one that passes.

Why: A wrong film or a raw episode was found out only after all of it had been copied, which for a
large release is hours of the line and tens of gigabytes written for nothing. The ends hold what
ffprobe reads of a whole file, at the same places, so both looks see the same length and tracks; only
a plain no counts, so looking early can't turn down what the full check would take. Nothing new is
installed on the download server, and no more than a small part of each file is read twice.

Date: 2026-12-31
