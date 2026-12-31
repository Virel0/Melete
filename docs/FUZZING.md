# Fuzzing

Melete reads a lot that strangers wrote: torrents, release names, indexers' answers, subtitles,
lyrics, comics, books. A fuzzer feeds those readers changed inputs, watches which ones reach code
no earlier one did, and goes on from there. A reader may refuse an input. It may not crash, hang,
take more than 2 GB of memory, or give out a path that leads out of its folder.

| Reader | What it's fed as |
|--------|------------------|
| `torrent` | a `.torrent` file; one accepted for streaming must have the same hash read both ways |
| `release` | a release's or file's name: film, series, music and books, and the folder it would get |
| `feed` | an indexer's answer, in each of the kinds read |
| `subtitles` | a subtitle file, a styled one's script and its fonts |
| `lyrics` | an `.lrc` file |
| `archive` | a comic or another ZIP, with its files read out |
| `book` | a whole EPUB |
| `book-text` | the texts inside books and comics, and links between them |
| `nfo` | an `.nfo` file next to a film |
| `playlist` | a playlist brought along as CSV |
| `proxy-header` | what a proxy in front of Melete says of the client |

They are in `src/fuzz.rs`, which no released build contains.

**When it runs.** The tests try the same few thousand changed inputs on each reader on every
change. Once a week a workflow fuzzes each reader for eight minutes, going on from the inputs it
kept the week before.

**To run it yourself**, on Linux with a nightly Rust (`rustup toolchain install nightly`):

```sh
tests/fuzz/run.sh 60                 # every reader, a minute each
tests/fuzz/run.sh 3600 torrent book  # these two, an hour each
```

What broke a reader is kept in `target/fuzz/<reader>/broke`. To feed it that input again:

```sh
MELETE_FUZZ=book target/fuzz-build/*/release/melete target/fuzz/book/broke/crash-...
```

Something that crashes Melete or gets past a check is a security report: see
[`SECURITY.md`](../SECURITY.md).

**What it doesn't cover.** `ffmpeg` and `ffprobe` are other people's programs, fuzzed by their own
projects. Fuzzing finds what it happens to reach: a quiet week isn't a proof. For the few decisions
that are proved, see [`proofs/`](../proofs/README.md).
