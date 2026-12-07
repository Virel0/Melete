# Melete's own AI (proposal)

Status: a proposal. Nothing here is built or decided yet; each step below becomes its own issue
and decision when it's taken up.

Melete's AI features today go to an outside service, OpenRouter, or need a GPU sidecar. This
proposal is for models that run on the server itself, so a household gets the same features
without sending anything out, and on the smallest hardware that can do each job.

## What uses a model today

| Feature | How | Where it runs |
|---|---|---|
| Finding movies and series by description | A language model answers with titles it knows; Melete looks for them in the library (`src/ai.rs`) | OpenRouter |
| Music search by description, mixes from a mood | The model answers with filters and rules over the library's genres, never tracks (`src/ai/music_search.rs`, `src/ai/music_mix.rs`) | OpenRouter |
| AI picks ("Featured for you", titles like one) | The model ranks candidates from the library (`src/ai_picks.rs`) | OpenRouter |
| Splitting music into its parts for the Auto DJ and sing-along | Mel-Band RoFormer for the voice, HTDemucs 6s for the rest (`stems/separate.py`) | A GPU sidecar (`compose.stems.yaml`) |
| Translating lyrics | LibreTranslate's Argos models (`src/libretranslate.rs`) | A local container (`compose.libretranslate.yaml`) |

Tempo, key, beats, a song's sections, where someone sings, loudness (`src/sound/`), intros,
credits and recaps (`src/segments/`) and backdrop focus (`src/backdrop_focus.rs`) are rules and
signal processing, not models. They stay: they're cheap, predictable and testable, and a model
below only covers what a rule can't.

## Rules

1. **Local first.** Every feature works with no outside AI. OpenRouter stays an option, never
   a requirement.
2. **Off by default, one switch per feature.** Each says what it costs (memory, disk, time per
   file) on this server, measured, before it's turned on.
3. **A model suggests or holds back; it never decides alone where a mistake costs.** It never
   imports, renames, moves or deletes anything, and never picks which title a download is. In a
   check it can hold something for an admin (fail closed), never wave it through. Where a rule
   and a model both answer, the rule wins.
4. **Nothing leaves the server.** Models are downloaded once from their publishers when a
   feature is turned on, checked against a pinned checksum, and kept in a models folder; never
   in the image or this repository, as the stem separator's are today. Nothing is sent back.
5. **Weights are checked like dependencies.** Only weights under an open licence that allows
   this use are shipped. Many published weights forbid commercial use or add use restrictions;
   those are left out.
6. **The cheapest model that does the job**, quantised where that holds the quality, chosen
   against a test set with a number it must reach before it's offered.
7. **Background work yields.** One job at a time, at low priority, and never while a video is
   being transcoded, as stem separation does today.
8. **What is learned from a household stays there.** Models trained on a household's plays or
   library are trained on its server and never leave it.

## Hardware tiers

| Tier | Needs | Runs |
|---|---|---|
| 0 | Nothing | Today's rules. Every feature works without a model, as now |
| 1 | Any CPU, ~1 GB of memory free | Small models (tens to a few hundred MB, 8-bit): text and audio embeddings, voice activity, language identification, tiny classifiers, per-person taste models |
| 2 | A GPU, or a fast CPU and patience | Speech to text, separating music or dialogue, a small local language model |

An admin page, Local AI, lists each feature with its tier, its model's size and licence, and how
long it took per item on this server, so an admin can see what the hardware runs before turning
anything on.

## Where a model would help

Ranked by what it gives for what it costs. "Self-labelled" means the labels come from Melete's
own rules, so no one labels anything by hand.

### Skipping intros, recaps and credits

Matching audio fingerprints across a season (`src/segments/mod.rs`) is exact and stays the main
way. A model covers the cases it can't:

- **Credits over pictures.** Credits found in one file alone need a black picture or silence;
  "rolling credits over pictures with sound aren't found" (`src/segments/ending.rs`). A tiny
  image classifier, "is this frame credits text?", read a frame a second, finds them.
  Self-labelled: every credits sequence found by fingerprints gives frames that are credits,
  and the rest of the episode frames that aren't. Tier 1, a few MB, trained on the server.
- **Scenes after the credits.** Credits must run to within 10 seconds of the end (`TAIL` in
  `src/segments/ending.rs`), so a movie with a scene after its credits gets no credits at all:
  safe, but nothing to skip. The same classifier finds where the credits stop and a scene starts,
  so a player can skip the credits and still show the scene, and not jump to the next episode
  over it.
- **Recaps with nothing to compare.** A recap is found by sharing audio with earlier episodes
  (`src/segments/recaps.rs`), so the first episode of a library's run, or one whose earlier
  episodes aren't on disk, gets none. Speech to text on its first two minutes finds "Previously
  on…" and its equivalents in the series' language. Tier 2.

### Subtitles and tracks

- **Syncing a subtitle to the film.** Subtitles from OpenSubtitles are often a few seconds off
  for a given release. Voice activity detection (when someone is speaking) lined up against the
  subtitle's timings finds the offset and drift. Tier 1, a model of a few MB.
- **Untagged tracks.** "Untagged tracks are never taken for a match" (`src/track_picks.rs`), so
  a file whose audio says `und` never plays in the viewer's language by choice. Spoken language
  identification on a minute of each untagged audio track, and text language identification on
  untagged subtitles, fill in the language in Melete's records (never in the file). Tier 1.
  Commentary tracks can be told the same way.
- **Subtitles where there are none.** Speech to text makes subtitles in the spoken language, and
  a translation model in others, marked as machine-made wherever they're listed. Tier 2.

### Checking downloads before import (holding back only)

A download is checked before it's imported, and these would only ever hold one for an admin:

- **The wrong language.** A release named as the original but carrying a dub: spoken language
  identification on the main audio track. Tier 1.
- **A camera copy or burned-in foreign subtitles**, from a few frames. Tier 1 to 2, lower
  priority: release names and the running-time check (`src/runtime_checks.rs`) already catch
  most.

### Finding and recommending

- **Search by description, locally.** A small multilingual text embedding model turns each
  title's premise, genres and keywords into a vector once, and a search phrase into one; the
  nearest titles in the library answer. A household's library is small enough to search every
  vector each time, with no index. Tier 1. It covers "a heist in space" but not "like Inception
  but funny", which needs a model that knows films: OpenRouter stays for that, optional.
- **Titles like one, and picks.** The same vectors give "more like this" with nothing sent. A
  per-person taste model, trained on the server from what each person finished, abandoned,
  liked or skipped, ranks them. Tier 1, kilobytes per person, retrained nightly.
- **Mixes from a mood.** An audio and text embedding model (CLAP-style) places each track by
  how it sounds, so "rainy night jazz" matches the music, not only its tags. Each track is read
  once in the background; a phrase is one quick step. Tier 1 to ask, Tier 2 to read a large
  library quickly.

### Music

- **Where someone sings.** `src/sound/vocals.rs` guesses from the mid channel because it has
  "no way to isolate a voice"; a track already separated has its voice stem, whose loudness is
  the answer. No new model.
- **Beats in hard music.** Where the beat tracker's confidence is low (live recordings, swing,
  changing tempo), a small published beat and downbeat model. Tier 1.
- **Lyrics for what LRCLIB lacks.** Speech to text on the voice stem gives plain lyrics; forced
  alignment syncs plain lyrics, found or transcribed, to the voice. Marked as machine-made.
  Tier 2.
- **Genre and mood for untagged music**, from the audio embeddings, kept in Melete's records as
  suggestions. Files are never retagged.
- **Translating lyrics** with a better local model than Argos where the hardware allows; the
  Apple apps keep translating on the device.

### Not proposed

- **Parsing release names or matching downloads to titles.** That must be exact; a model's
  mistake would import a download to the wrong title.
- **Generating artwork, covers or summaries that pass as real.** A missing cover stays missing
  rather than invented.
- **Recognising faces or people** in videos or pictures.
- **Upscaling or frame interpolation** on the server: it costs GPU time on every play, and
  players do it better on their own screens.

## Training our own

Training large models from scratch isn't realistic: the data and the GPU time are far beyond a
household project, and a household's own history is far too small. Four kinds are:

1. **Self-labelled classifiers**, trained on each server from what its own rules found: credits
   frames first. Small enough to train in minutes on a CPU.
2. **Per-person taste models** on top of the embeddings, trained on each server.
3. **Distilled small models.** For tasks that need language (a mood into mix rules), the project
   makes a public training set once, from phrases it writes, never from a household's data,
   labels it with a large model, and fine-tunes a small open model on it; the result ships as a
   download like any other model. The large model's terms must allow training on its answers;
   some providers forbid it.
4. **Fine-tuning a published model** (a frame classifier, an embedding model) on a public
   dataset where it falls short, when a test set shows it does.

Each comes with a test set, and a model is only offered once it beats the rule it adds to
without making anything worse (a credits skip that cuts into a scene is worse than none).

## How it would run

- **Tier 1 in Melete itself**, in Rust: ONNX Runtime (the `ort` crate) or `candle`. Either way,
  libraries are pinned and built from source or from pinned binaries, never fetched at build
  time unchecked.
- **Tier 2 in a sidecar** beside Melete, as the stem separator is: a container of its own, on the
  GPU, talking through a folder of job files, publishing no port. One sidecar for all Tier 2
  models, so the GPU has one queue.
- **Vectors in SQLite**, as blobs beside the title or track: a few hundred floats per item, a
  few tens of MB for a large library.
- **Decoding through Pieria** in time: the frames and audio a model reads come from the same
  engine that probes and repackages the files, in place of ffmpeg.
- **Clients** use their platform's on-device frameworks where they exist (the iPhone app already
  translates lyrics that way), and otherwise ask the server.

## Steps

1. Groundwork: the models folder, downloads checked against pinned checksums, the Local AI admin
   page with tiers and measurements; text embeddings for search by description and titles like
   one.
2. Voice activity for syncing subtitles; language identification for untagged tracks.
3. The credits classifier, self-labelled, and scenes after the credits.
4. The voice stem for where someone sings; per-person taste models.
5. Speech to text: subtitles, recaps with nothing to compare, lyrics.
6. Audio and text embeddings for mixes.
7. A distilled small model for mix rules; a better local translation model.

## To decide

- ONNX Runtime or `candle` for Tier 1 (more hardware supported against pure Rust).
- Which weight licences are accepted: permissive only (Apache-2.0, MIT, BSD, CC-BY, CC0), as
  for dependencies, or also open weights with use restrictions.
- Whether search by description keeps OpenRouter once local search exists, and how the two are
  offered.
- How machine-made subtitles and lyrics are marked to viewers.
- The smallest hardware Tier 1 is tested on.

Candidate models for each step, with their licences checked, are chosen when the step is taken
up: model releases move quickly, and a licence or a size noted now would be stale by then.
