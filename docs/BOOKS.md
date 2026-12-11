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

Two new library kinds:

- `books`: ebooks and audiobooks. An ebook and an audiobook of the same book are linked as one
  work, so a reader can switch between them.
- `comics`: manga, comics and webtoons, as series of volumes or chapters.

Folders are read as people keep them today: `Author/Title/` or `Author/Series/01 Title/` for
books; `Series/Volume 01.cbz` or `Series/Chapter 012/` for comics; an audiobook as one file or a
folder of files, one per part. Numbers like `10.5` (an extra chapter) sort in place.

| Format | Read with | Licence | Notes |
|---|---|---|---|
| EPUB 2 and 3 | `rbook` | Apache-2.0 | Metadata (OPF), reading order, table of contents (nav or NCX), landmarks |
| PDF | PDFium through `pdfium-render`, or `hayro` | BSD-3 / Apache-2.0; MIT / Apache-2.0 | Served as is, and as page images for comics in PDF. PDFium is a native library like ffmpeg; `hayro` is pure Rust but not yet hardened against hostile files. MuPDF is AGPL and left out |
| CBZ | `zip` | MIT | |
| CB7 | `sevenz-rust2` | Apache-2.0 | |
| CBR (RAR 4 and 5) | libarchive through `compress-tools` | BSD-2 / MIT | UnRAR's own licence isn't open source, and the pure-Rust RAR readers are a few months old |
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
- **Soulseek** (slskd, already there) for ebooks and audiobooks, searched only for what was asked.
- **Picking a download** by title, author, format, language and size, preferring the formats an
  admin ranks first (EPUB over PDF, M4B over MP3).
- **Importing** only when the file's own metadata (the EPUB's title, author and ISBN; the
  archive's ComicInfo; the audiobook's tags) fits what was asked. Otherwise it's held for an
  admin. A book is never imported to the wrong title.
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
| Read aloud, a voice for each character | For books with no audiobook: who says each line and how, a cast of voices that fit the characters, and the audio with a time for each sentence | Models (below) |

Moods can also be set by hand: an admin edits a book's chapter moods in the web UI, and a book
can carry them in a small sidecar file Melete reads, for anyone who wants to author them.

### Ebook and audiobook as one

The audiobook is transcribed on the server with Helicon's Whisper, and its sentences are matched
to the ebook's: each chapter's start found in the transcript by fuzzy search, sentences matched
within a window around it, and times for unmatched sentences filled in between their
neighbours. This is how the open-source Storyteller project (MIT) does it; Melete does it in
Rust with its own models. The result is a time for each sentence, kept by Melete: the app
switches between reading and listening at the same sentence, and highlights each one as it's
read aloud. Speech to text needs a GPU to be quick (tier 2); on a CPU it takes hours per book
but still finishes.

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

### Read aloud, a voice for each character

Books with no audiobook can be read aloud: a narrator, and a voice for each character that
sounds the way a reader would imagine them (gruff, nervous, cold; robotic only for a robot),
each line said the way the scene calls for. Melete makes the audio ahead of the reader's place
and keeps it, with a time for each sentence, so the app plays and highlights it exactly as it
does an aligned audiobook. Voices are only ones the project designs or a model ships with:
never a copy of a real person's voice. Machine-read audio is marked as such in the app.

1. **Who speaks, and how.** Once per book, a character sheet: names and aliases, age, gender,
   manner. For every quote, its speaker and its delivery: one of about ten emotions, how
   strongly, and a few words ("whispered, hurried"). Speaker and emotion come from a small model
   trained in Helicon from the project's teacher's labels on public-domain books, and checked on
   PDNC, a corpus of novels with every quote's speaker marked (CC-BY-4.0). Published results
   suggest that's enough: a small encoder finds 94.5% of PDNC's speakers when given the
   character list, where an 8B language model finds 89.8%. The character sheet is written by a
   small local language model.
2. **Casting.** Each character's voice is designed from a description written from the sheet
   ("an old man, deep and gravelly, slow and warm"). Several candidates are made and checked:
   transcribed back so every word is there, and compared with the voices already cast so no two
   characters in a scene sound alike. An admin approves or makes more on a casting page, and
   anyone can recast a character for themselves in the app. Each voice is kept (its
   description, seed and a short reference clip) per character per series, so the next book
   keeps the cast.
3. **Speaking.** Each line in its character's voice with its delivery, narration in the
   narrator's. Every line is transcribed back, and one with missing or repeated words is made
   again.

Models, with licences checked when this was written (to be checked again when the step starts):

- **Qwen3-TTS** (Apache-2.0: code, weights and audio codec) first. English, French and Japanese
  in one model; voices designed from a description; delivery given as instructions; it reads
  text directly, with no separate phoneme step (most of those are GPL); and it is built on
  Qwen3, already in Helicon. One gap: the model that reuses a designed voice takes no
  instructions, so each main character gets a few reference clips, one per emotion.
- **VoxCPM2** (Apache-2.0) reuses a voice and follows a delivery in the same call. In a blind
  listening test on eleven scenes from public-domain books, it fitted English characters more
  often, but Qwen3-TTS sounded more natural in every scene, kept voices steadier, and won
  every French and Japanese question. Qwen3-TTS's two modes split the job: designing a voice
  per line acts but drifts from line to line, and reusing a designed voice holds it but barely
  acts, and stronger reference clips didn't change that.
- **MOSS-TTSD** (Apache-2.0) reads a whole scene in one pass, up to five speakers, each from a
  short sample of its designed voice. In a second blind test against Qwen3-TTS reusing the same
  designed voices, it fitted the characters better (six scenes to two), sounded as natural (four
  each) and held voices as steadily. Its costs: about 24 GB of GPU memory, odd sounds at the
  start of some takes, and misread Japanese words. It is the first choice for character voices on
  a large GPU, with Qwen3-TTS (about 6 GB) for narration alone and smaller GPUs.
- **On a server with no GPU**, Kokoro-82M (Apache-2.0) or Kyutai's Pocket TTS (CC-BY-4.0): a
  narrator and a fixed voice per character, without per-line emotion. Kokoro's French relies on
  espeak-ng (GPL), so French on a CPU needs Pocket TTS or another way to phonemes.
- **Left out for their licences:** non-commercial or custom ones (F5-TTS, XTTS, Spark-TTS, Fish
  Audio, IndexTTS2, Higgs TTS) and ones built on Llama (Orpheus, Sesame CSM). Some of them sound
  best today: permissive models are about a generation behind the best paid services, most
  noticeably in acting sustained over a chapter and in French and Japanese delivery.

Manga uses the same voices and casting, with lines taken from the page:
- speech bubbles found by a permissive detector (RT-DETR models trained on Manga109-s,
  Apache-2.0) and read by `manga-ocr`;
- put in reading order with the panels;
- given a speaker by a model trained on Manga109-s with the Manga109Dialog speaker annotations
  (CC-BY-4.0), with a vision-language model (Qwen3-VL, Apache-2.0) as the teacher for comics
  outside Manga109.

The best model that does all of this together (Magi) is non-commercial, so this is the least
mature part and comes last.

A novel is ten hours of audio or more. With a GPU (tier 2) a book is ready in well under its
reading time; on a CPU Melete uses the small models and makes only the next few chapters ahead
of each reader.

## Steps

The first version is steps 1 to 3: books on disk readable in the app and in other readers, and
new ones found and downloaded.

1. **Libraries and the reading API**: the `books` and `comics` kinds, scanning and formats,
   metadata from the files, works and editions, manifests, EPUB resources, pages, audio
   chapters, progress, offline. A simple reader in the web UI to check what the app will get.
2. **Finding and downloading**: requests for books, series and audiobooks from the web UI and
   the app; book categories on indexers; Soulseek; import checks; Open Library and MangaUpdates.
3. **Open standards**: OPDS 1.2 and 2.0, OPDS-PSE, KOReader's progress sync with per-device keys.
4. **Pacing and atmosphere by rule**: word counts, reading speed, time left, chapter-break art,
   double pages and webtoons, moods set by hand.
5. **Panels by rule**: the panel cutter, reading order, panel crops, time per panel.
6. **Ebook and audiobook as one**: alignment, read-along, Media Overlays export.
7. **Moods by model** and the ambient sound set.
8. **Models for panels, bubbles, sound effects, depth and upscaling**, as permissive ones are
   found or trained.
9. **Read aloud**: a narrator first, then character voices for books, then for manga.

## To decide

- PDFium (mature, a native library) or `hayro` (pure Rust, younger) for PDF pages.
- Whether Manga109-s may be used to train the project's panel and bubble models.
- Where the ambient sound set comes from (CC0 recordings the project picks and publishes, as it
  does models).
- Whether ebooks and audiobooks share one library or each has its own (one is simpler to link;
  two match how many people keep them).
- Wikidata and ComicVine: offered as optional sources or left out.
- Read aloud: catching MOSS-TTSD's odd sounds and Japanese misreadings (more takes, checks on
  each), women's voices that both models did poorly, and whether its smaller 1.7B version is
  good enough for smaller GPUs.
- How machine-read audio is marked in the app (with machine-made subtitles, `docs/LOCAL-AI.md`).
