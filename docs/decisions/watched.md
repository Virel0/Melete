Decision: CI runs the real image from `compose.yaml` on a network that leads nowhere, with strace in
a container beside it (`tests/watched`), and holds it to `docs/PROMISES.md`: no name looked up and
nothing connected to with nothing turned on; only names in `docs/OUTSIDE-ADDRESSES.md` with services
on; nothing written outside `/config` and `/transcode`, with the library mounted writable and the
same to the byte after; no program started beyond ffmpeg, ffprobe, bsdtar and Melete.

Why: Tests inside the program check what its code means to do; this checks what the running
container does, its libraries and ffmpeg included. The image isn't changed for it, so what's watched
is what people run. It answers no request, so what a service's answer would lead to isn't seen.

Date: 2026-12-31
