Decision: Melete's images are built with the pieria feature and hold the matching Pieria release,
fetched by its checksum, with its licences. Everything that uses it stays off by default, and while
no helper is set a build with the feature answers as one without it. MELETE_PIERIA_CHECK, a switch
among the library scans' settings, compares Pieria's reading of every film and episode here with a fresh ffprobe
reading, one file at a time, after any video being converted, once per version of the file and of
Pieria. Neither reading is stored as the file's probe. What each file came to is kept in
pieria_checks. The log has the first file of each kind of disagreement and the totals: container,
codecs, field names, numbers and ffprobe's own technical terms, and the file's id, never a name,
title or language. The earlier MELETE_PIERIA_COMPARE, a path, still compares files as they are first
probed, and names the program for this comparison too.

Why: The earlier comparison only saw files waiting for their first probe, so on a library already
scanned it compared next to nothing, and it needed an image built by hand. Real libraries hold files
no test does, and where the two readers part on them is what has to be known before Pieria answers
for any. A bundled copy pinned with the code that reads its reports can't drift from it.

Date: 2027-01-01
