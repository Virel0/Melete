# Books, audiobooks and manga (proposal)

Status: a proposal, for review before any code. Each step below becomes its own issue and
decision when it's taken up.

Melete gets three new kinds of reading: ebooks, audiobooks, and manga and comics. A reader app
of the project's own reads all three. Melete is its backend: it keeps the libraries, finds and
downloads what's asked for, reads the files' own metadata, serves text, pages and audio, keeps
each person's place, and prepares the data that lets the app make reading immersive. The aim
for the app is a full-screen experience where the interface disappears and the story holds
attention the way a film does: pacing, atmosphere and continuous flow. That shapes what the
server prepares: whatever the app needs to stay in the moment (the next page, the next panel,
the mood of the next scene) is ready before it's asked for.

Decided so far:

- One reader app for ebooks, audiobooks, manga and comics, built by the project.
- From the first version, people add books from Melete's web UI and from the reader app: search,
  request and download, as for films, series and music.
- Melete also speaks the open reading standards (OPDS catalogues, KOReader's progress sync), so
  e-ink readers and other reading apps work too.
- The usual formats: EPUB and PDF; CBZ, CBR, CB7 and folders of images; M4B, MP3 and the other
  usual audio formats.

## Rules

1. **Read in place, never change a file.** Book libraries are scanned read-only, as the others
   are. Nothing is renamed, moved, retagged or rewritten. What Melete learns (metadata, panels,
   timings) is kept in its own database.
2. **No copy protection is ever removed.** A file with DRM is listed as such and not served.
3. **The same access rules as everything else.** Libraries are given to people as today, and
   age limits apply where a book carries a rating (ComicInfo's `AgeRating`, a source's adult genres).
4. **Outside services are off by default and anonymous.** Each metadata source is turned on by an
   admin, sends only a title, an author or an id, and is cached so it's asked once. No contact
   details in requests, even where a service gives more requests for them.
5. **Models follow `docs/LOCAL-AI.md`.** Everything a model makes (moods, panels, alignment) is
   made in the background, at low priority, kept, and never sent anywhere. Permissive weights
   only, which rules out most of today's manga models (see "Manga panels" below).
6. **The app never waits.** Anything the app shows while reading is prepared ahead: page sizes
   known before pages load, pages and panel crops sized for the device, the next chapter's data
   ready before it's reached.

## Libraries and formats

Three new library kinds:

- `books`: ebooks.
- `audiobooks`: audiobooks, in a library of their own, as most people keep them in separate
  folders. An ebook and an audiobook of the same book are still linked as one work (by title,
  author and identifiers such as ISBN), so a reader can switch between them.
- `comics`: manga, comics and webtoons, as series of volumes or chapters.

Folders are read as people keep them today: `Author/Title/` or `Author/Series/01 Title/` for
books; `Series/Volume 01.cbz` or `Series/Chapter 012/` for comics; an audiobook as one file or a
folder of files, one per part. Numbers like `10.5` (an extra chapter) sort in place.

| Format | Read with | Licence | Notes |
|---|---|---|---|
| EPUB 2 and 3 | `rbook` | Apache-2.0 | Metadata (OPF), reading order, table of contents (nav or NCX), landmarks |
| PDF | `hayro` | MIT / Apache-2.0 | Served as is, and as page images for comics in PDF. Pure Rust, so no native library joins the image; as it is young, pages are drawn with a time and memory limit and a file it can't draw is reported, not retried. PDFium is the fallback if it falls short; MuPDF is AGPL and left out |
| CBZ | `zip` | MIT | |
| CBR (RAR 4 and 5), CB7 | libarchive's `bsdtar`, a program of its own | BSD-2 | It writes the archive out again as a ZIP, which is read as a CBZ is; its memory, time and output are limited. UnRAR's own licence isn't open source, and the pure-Rust RAR readers are under a year old |
| Folders of images | the `image` crate | MIT / Apache-2.0 | JPEG, PNG, WebP, AVIF; JPEG XL with `jxl-oxide` |
| ComicInfo.xml | read with `quick-xml` | (schema MIT) | Series, number, title, writer, artist, `Manga` (right to left), `AgeRating`, page types (front cover, double page) |
| M4B, M4A | `mp4ameta` for chapters | MIT / Apache-2.0 | `lofty` (already used) doesn't read MP4 chapters yet |
| MP3, Opus, Ogg, FLAC | `lofty` | MIT / Apache-2.0 | ID3 chapters (`CHAP`/`CTOC`); a folder's files are its parts in order |
| MOBI, AZW3 | listed, not read | | No maintained Rust reader; most are DRM-protected. Shown with a note to convert |

EPUB text is served to the app cleaned: scripts, forms, frames, event attributes and links to
outside resources are removed by an allowlist before anything leaves the server, and every
resource is served from Melete with a strict content security policy. EPUB is XHTML with SVG
and MathML, so the cleaning works on the XML itself rather than through an HTML5 sanitiser,
which would rewrite it as HTML.

## What Melete keeps

- **Works**: a book as an idea, with its authors, series and number, description and subjects.
  Its editions are the files: an EPUB, a PDF, an audiobook. Manga and comics have series,
  volumes and chapters.
- **People**: authors, narrators, illustrators, translators.
- **Chapters**: for text, where each starts and its word count; for audio, its start time and
  length; for comics, the pages it spans.
- **Pages** (comics and PDFs): each page's width and height, whether it's a double page, and
  its panels (below).
- **Progress**: each person's place per edition, as a Readium Locator (a resource, a position
  within it, the progress through the whole book, and a few words of the text around it), with
  the device and time. A Locator survives a change of font size, which a page number doesn't,
  and other reading apps use the same model.
- **Highlights and bookmarks**: each person's own, per edition: a chapter's block and the
  characters in it with the words themselves, so a highlight can be found again if the file
  changes, or a comic's page.
- **Reading speed**: from progress over time, per person, in words per minute for text and
  seconds per page for comics. It feeds "12 minutes left in this chapter".

## Serving the reader app

Melete's own API (`/api/v1`), described in `openapi.json` like the rest:

- **A manifest per edition** in the Readium Web Publication Manifest's shape (JSON), with its
  profiles: EPUB, PDF, Divina for comics (a reading order of images with their sizes, and
  `scrolled` layout for webtoons) and Audiobook (a reading order of audio with durations and
  chapters). The Readium toolkits for iOS and Android (BSD-3) open such a manifest directly, so
  the app doesn't need to start from nothing.
- **EPUB resources** read straight from the file, cleaned, with caching headers.
- **Pages and panel crops** at the size and format the device asks for (WebP, AVIF or JPEG),
  made once and cached; the manifest says which come next, so the app can fetch ahead.
- **Audio** through the existing audio streaming and conversion, with chapters.
- **Progress** read and written per edition. The newest write wins, and a reader opening a book
  is told when another device is further on, so the app can offer to jump there.
- **Highlights and bookmarks** sent as they're made and fetched since a cursor, over every book
  at once, deletions included. The newest change to each wins (`/books/marks`).
- **Offline**: a whole edition, or the next few chapters, downloaded with its prepared data, as
  films are today.

## Open reading standards

So e-ink readers and other apps work as well as the project's own:

- **OPDS 1.2 and 2.0 catalogues**: browse, search, covers and downloads, per person, limited to
  the libraries they can see. Many readers still speak only 1.2 (KOReader without a plugin);
  2.0 is built on the same manifest as above.
- **OPDS-PSE** for comics: pages streamed one at a time at the reader's width, with the last page
  read (Panels, KOReader, Readest).
- **KOReader's progress sync** (`/users/auth`, `/syncs/progress`): the protocol, written in
  Melete (the reference server is AGPL, so nothing is copied). KOReader names a document by a
  hash of samples of its bytes, which Melete computes for each file so a position lands on the
  right book. KOReader signs in with a hash of the password, so Melete gives each e-reader its
  own sync key, made on the person's account page and revoked there, never their password.
- **OPDS Progression** (a draft) once it settles.
- **EPUB 3 Media Overlays** for read-along: an ebook with its audiobook aligned (below) can be
  downloaded with the timings inside, for readers that play them (Thorium, Readest).

A position doesn't move perfectly between apps: KOReader's own position format isn't a Locator,
and other servers that sync with it note that a place mid-chapter can be lost. Melete keeps the
nearest it can (the chapter and the progress through it) and says so in the docs.

## Finding and downloading

As for films and music, a person asks for a book, a series or an audiobook from the web UI or
the app, and an admin's rules decide what's fetched:

- **Indexers**: the book categories of the indexers Melete already uses (books, ebooks, comics,
  audiobooks), and the anime indexer already there, which also carries manga.
- **Soulseek** (slskd, already there) for ebooks, audiobooks and comics, searched only for what
  was asked.
- **Picking a download** by title, author, format, language and size, preferring the formats an
  admin ranks first (EPUB over PDF, M4B over MP3).
- **Importing** only when the file's own metadata (the EPUB's title, author and ISBN; the
  archive's ComicInfo; the audiobook's tags) fits what was asked. Otherwise it's held for an
  admin. A book is never imported to the wrong title.
- **New volumes** learnt from MangaUpdates, or from the release names found for a series when
  MangaUpdates is off or doesn't say: only names that are the series' exactly, in the language
  wanted, count.
- **Manga by chapter or by volume**, as the series is released; volumes replace the chapters
  they collect only when an admin's rule says so, through the trash like an upgrade.

## Metadata sources

Files first: the EPUB's OPF, ComicInfo.xml, the audiobook's tags. Then, each off until an admin
turns it on, anonymous and cached:

| Source | For | Recommendation | Why |
|---|---|---|---|
| Open Library | Books, authors, covers, editions (links an audiobook to its book) | **Use, first** | No key; anonymous at 1 request a second; asks to be cached. Covers by ISBN are limited to 100 per 5 minutes, by cover id not limited |
| MangaUpdates | Manga series, authors, genres, publication status | **Use, first** | Most reads need no account; asks for spacing, caching and a credit |
| MusicBrainz | Audiobooks published as releases | Use (already in Melete) | Has audiobook and spoken-word release types; core data CC0 |
| Wikidata | Series order, authors' other works | Optional | CC0, but its policy wants contact details in requests, and anonymous ones can be refused |
| MangaDex | Manga metadata | Optional, off | Credit required to MangaDex and scanlation groups; no paid services; its images must not be linked to |
| AniList | Manga metadata | Not offered | Its terms forbid using it as a data store and mass collection, which caching is |
| ComicVine | Western comics | Optional, with the admin's own key | Needs an account key and allows non-commercial use only |
| Google Books | Books | Not offered | Needs a key tied to a Google Cloud project and forbids keeping its data |
| Hardcover | Books | Not now | Needs a personal account token; the API is in beta |
| Audnexus | Audiobooks | Not offered | Depends on Audible's private API and pages; now marked legacy by its authors |

Audiobooks are the gap: no open source has narrators and chapter lengths for most of them.
The file's tags come first, Open Library links the audiobook to its book, and an admin can fix
the rest by hand.

## Preparing immersion

What the app needs for each part of the experience, and where it comes from. Everything here is
made in the background and kept; anything made by a model is off until turned on.

| In the app | What Melete prepares | How |
|---|---|---|
| Full-screen reading with no waiting | Page sizes in the manifest, pages sized for the device, the next ones named for fetching ahead | Rules, no model |
| Literary typography | The EPUB as its parts, cleaned, so the app lays it out itself | Rules |
| Player-like pacing | Word counts per chapter, each person's reading speed, time left | Rules |
| Chapter-break art | The book's own illustrations, marked by where they fall, and its cover | Rules |
| Double pages and webtoons | Double pages from their shape and ComicInfo; long-strip series from their pages' shape | Rules |
| Panel-by-panel reading | Each page's panels and their order (right to left for manga), and a time per panel from how much text it holds | A panel cutter, then a model (below) |
| Full-bleed panels | Panel crops at the device's size; low-resolution scans upscaled | Crops by rule; upscaling by a model |
| Ambient audio and adaptive atmosphere | A mood and an intensity for each chapter and scene (calm, tense, warm, dark…) | A small head on the text encoder for prose; the image encoder and the page's text for comics; or set by hand |
| Ambient sounds | Sounds for the app to play under a scene: a set Melete serves, or the household's own music through mood mixes | A sound set published by the project, under CC0; mood mixes already in Melete |
| Motion-comic touches | Speech bubbles' positions, key panels (splash pages, reactions), a depth map per panel for a slight parallax | Models (below) |
| Sound for onomatopoeia | Sound-effect lettering found on the page, and a kind of sound for each | Models (below) |
| Switching between ebook and audiobook | The audiobook aligned to the text sentence by sentence | Speech to text (below) |
| Read aloud | For books with no audiobook: the book read by a narrator, with a time for each sentence | A speech model (below) |

Moods can also be set by hand: an admin edits a book's chapter moods in the web UI, and a book
can carry them in a small sidecar file Melete reads (`Dune.epub.moods.json` beside `Dune.epub`),
for anyone who wants to author them, down to a scene.

### Ebook and audiobook as one

The audiobook is transcribed on the server with Helicon's Whisper, and its sentences are matched
to the ebook's: runs of words that come up once in both, the longest first, then word by word
between those; a sentence misheard between two heard ones gets the time between them, when
somebody speaks in it for about as long as reading it takes. Speech to text places a line only
roughly, so a sentence starts where the nearest pause ends. When fewer than six words in ten
match, the recording is of another text (an abridgement, a translation) and gets no times. The
result is a time for each sentence, kept by Melete: the app switches between reading and
listening at the same sentence, and highlights each one as it's read aloud. The large model
needs a GPU to be quick (tier 2) and takes hours per book on a CPU; the small one takes minutes
on a CPU and is good enough for English, since words it mishears are matched around.

### Manga panels

Panels are where the licences bite. The best manga models today are non-commercial only (Magi),
AGPL (anything built on Ultralytics YOLO, and the Kumiko panel cutter), or GPL (comic text
detectors), and the main manga dataset, Manga109, is for academic use only. Its smaller
Manga109-s allows using what a model learns from it, if the model says so. The plan:

1. **A panel cutter by rule**, written in Rust: most manga pages separate panels with white or
   black gutters, which are found by scanning for straight empty bands. Reading order follows
   the page's direction. Pages where it finds nothing are shown whole, as today.
2. **A model trained by the project** for the pages the cutter can't read (borderless panels,
   art crossing gutters), in Helicon, from pages the cutter does read (self-labelled, as the
   credits classifier in `docs/LOCAL-AI.md`) and, if accepted, Manga109-s.
3. **Speech bubbles and sound effects** the same way. Reading their text uses `manga-ocr`
   (Apache-2.0, trained partly on Manga109-s), which also lets a reader tap a bubble to
   translate it with Helicon's translation models.
4. **Depth and upscaling** from permissive models, chosen with their licences checked when the
   step is taken up.

### Read aloud

Books with no audiobook can be read aloud by a narrator: one voice for English books and one for
French, both made by the project. There is no cast of character voices, now or later.
Melete makes the audio ahead of the reader's place and keeps it, with a time for each sentence,
so the app plays and highlights it exactly as it does an aligned audiobook. Machine-read audio
is marked as such in the app.

Why a narrator and not a cast: most audiobooks are read by one narrator who shifts a little for
each character, and what puts people off machine narration is flat delivery, not characters
sounding alike. Casting by machine is fragile: in blind listening tests on scenes from
public-domain books, two current models given careful voice descriptions still miscast some
characters, and in Melete that would happen for every book with nobody to check it. A narrator
also needs far less: no working out who says each line, no casting, a smaller model.

What the tests showed, and what follows from it:

- **Qwen3-TTS** (Apache-2.0: code, weights and audio codec) sounded the most natural and kept
  voices steadiest, in English, French and Japanese. It reads text directly, with no separate
  phoneme step (most of those are GPL), it is built on Qwen3, already in Helicon, and it needs
  6 to 8 GB of GPU memory. It is the model the narrator voices are built on.
- **Voices that come out the same every time.** Designing a voice from a description gives a
  slightly different voice each call, and reusing a designed voice from a sample holds it but
  barely acts. Qwen3-TTS can also be trained on one voice, which holds the voice without a
  sample. Both start from a voice the project designs, never from a real person's, and each
  narrator uses whichever read better in a blind test: the English one is trained, the French
  one reuses a sample (narrowly preferred over its trained version). Either way the result is
  Apache-2.0 like the model.
- **Trained on calm readings.** The English voice is trained on about 800 public-domain
  sentences, three readings each, keeping only readings that are word-perfect, true to the
  voice and natural, and of those the slowest. It reads a few percent slower than the sample
  it came from, which suits a long book.
- **A sentence at a time.** Read a paragraph at a time, the voice rushed and ran sentences
  together; read a sentence at a time, it sounded most natural in blind tests. A little more
  pause than the model's own goes between sentences, and a longer one at a paragraph's end.
  English text is tidied first (quotes, dashes, abbreviations such as Dr., broken-off words);
  French reads best as written.
- **Emotion from the text, not from labels.** Asking the model for a feeling (angry, sad) on
  lines of dialogue made readings worse in blind tests, and a whisper never worked, so the
  narrator gets no emotion labels. It still reads a shouted line or a grieving one from the
  words themselves.
- **Women's voices** were designed and trained too, but came out either childlike or flat, and
  none matched the men in blind tests. They're left out until a voice-design model does better.
- **Without a GPU there is no narrator.** Smaller models that run on a CPU sound plainer, and a
  narrator that's worse than the rest of the feature isn't offered.
- Left out for their licences: non-commercial or custom ones (F5-TTS, XTTS, Spark-TTS, Fish
  Audio, IndexTTS2, Higgs TTS) and ones built on Llama (Orpheus, Sesame CSM).

A novel is ten hours of audio or more; with a GPU (tier 2) a book is ready in well under its
reading time.

## Steps

The first version is steps 1 to 3: books on disk readable in the app and in other readers, and
new ones found and downloaded.

1. **Libraries and the reading API**: the `books`, `audiobooks` and `comics` kinds, scanning and formats,
   metadata from the files, works and editions, manifests, EPUB resources, pages, audio
   chapters, progress, offline. A simple reader in the web UI to check what the app will get.
2. **Finding and downloading**: requests for books, series and audiobooks from the web UI and
   the app; book categories on indexers; Soulseek; import checks; Open Library and MangaUpdates.
3. **Open standards**: OPDS 1.2 and 2.0, OPDS-PSE, KOReader's progress sync with per-device keys.
4. **Pacing and atmosphere by rule** (built): word counts, reading speed, time left, chapter-break
   art, double pages and webtoons, moods set by hand.
5. **Panels by rule**: the panel cutter and reading order (built: `src/books/panels.rs`, served for
   each page). An app shows a panel by asking for the page at a larger size and showing that part
   of it. The time a panel needs waits for step 8, which reads the words on it.
6. **Ebook and audiobook as one**: alignment and read-along (built: `src/books/read_along.rs`, off by
   default); Media Overlays export is left.
7. **Moods by model** and the ambient sound set.
8. **Models for panels, bubbles, sound effects, depth and upscaling**, as permissive ones are
   found or trained.
9. **Read aloud**: the English and French narrators, for ebooks. Their training moves to
   Helicon's Rust code before either voice is published.

## Decided

- PDF pages are drawn with `hayro` (pure Rust), with PDFium as the fallback.
- Ebooks and audiobooks each have their own library kind, linked as one work.
- Step 2: a download that doesn't fit what was asked for is held for an admin ("Import anyway"
  or "Wrong book"); a comic's file name counts when its file says nothing; comics by volume,
  chapters later; following authors and novel series later; a language per request; MOBI and
  AZW3 never grabbed; a manga's colour (coloured, black-and-white or either) per request, the
  requester's preference by default.
- "Wrong book" on a held comic download moves the volumes it already placed to the library's
  trash, each only while it's still the very file placed; volumes the library had stay.
- Step 3: e-readers sign in with the user name and a per-device reading key, never the
  password, on the reading routes alone (HTTP Basic, or KOReader's own headers). KOReader's
  progress sync is at `/api/v1/koreader`; a CBZ's or PDF's page moves both ways with the reader
  app's place, an EPUB's place stays KOReader's. OPDS 2.0 catalogues are at
  `/api/v1/books/opds/v2/catalog.json`: only files a reader opens (EPUB, PDF, CBZ), relative links.
  OPDS 1.2 (Atom) lists the same at `/api/v1/books/opds/v1.2/catalog.xml`, with OPDS-PSE page
  streaming for comics (and folders of images, listed there only), the last page read from the
  reader app's place.

## To decide

- Whether Manga109-s may be used to train the project's panel and bubble models.
- Where the ambient sound set comes from (CC0 recordings the project picks and publishes, as it
  does models).
- Wikidata and ComicVine: offered as optional sources or left out.
- How machine-read audio is marked in the app (with machine-made subtitles, `docs/LOCAL-AI.md`).
- Whether manga is read aloud, by the narrator, from the text found in its bubbles: one voice
  for every character may feel wrong in a comic, so it needs a listening test first.
