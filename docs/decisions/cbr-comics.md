Decision: CBR and CB7 comics are read with libarchive's `bsdtar`, which the image now has. It writes the archive out again as an uncompressed ZIP, and that goes through the same reader, caps and checks as a CBZ. It runs as a program of its own with no environment and with limited memory, time and output, and it can write no file. What it wrote is kept, at most 2 GB of it, while comics are being read, in files without a name that go when Melete stops. What a file is, is told from its first bytes, so a ZIP named `.cbr` and a RAR named `.cbz` are read too. Where `bsdtar` isn't installed they're listed, unread, as before.

Why: libarchive is over 20 years old, under a free licence, reads RAR 4 and 5 and 7-Zip, and gets its security fixes from Debian. The pure-Rust RAR readers are under a year old, and UnRAR's own licence isn't open source. Reading an archive that may be hostile with a C library belongs outside the server's process.

Date: 2026-12-27
