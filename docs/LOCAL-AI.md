# Melete's own AI (proposal)

Status: a proposal, being built from step 1: the groundwork is in (`src/local_ai.rs`, built with the `local-ai` feature). Decided so far: permissive weights only (rule 5),
models published by the project itself (rule 4), Rust only with Burn (rule 9), and OpenRouter
kept as an admin's option.
Each step below becomes its own issue and decision when it's taken up.

Melete's AI features today go to an outside service, OpenRouter, or need a GPU sidecar. This
proposal is for models that run on the server itself, so a household gets the same features
without sending anything out, and on the smallest hardware that can do each job. The target is
the hardware Melete itself is meant to run on: a NAS or a small low-power PC, with a few CPU
cores, integrated graphics and a few GB of memory to spare, not a gaming GPU.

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
4. **Nothing leaves the server, and models come only from Melete.** Every model is published by
   the project, from the same place as Melete itself, so a server downloads nothing from anyone
   it doesn't already trust for Melete. The project's models repository, Helicon, holds how each
   model is made (the source weights' licence and checksum, the conversion and quantisation, the
   test results) and publishes the files it makes as release assets, each with its checksum and
   build provenance. Melete's release adds an image variant (`<version>-ai`, as `-stems` and
   `-trailers`) with the code that runs them, built with the `local-ai` feature; the files stay
   out of every image. Melete checks each file against the checksum it was released with; an
   admin can also place the files in the models folder by hand, for a server with no internet.
   Downloading them from Helicon's release (one pinned release per Melete version) is an admin's
   choice, off by default, and only ever started by an admin on the Local AI page; the request
   for each file is all that leaves the server. Nothing is sent back. The source weights are
   permissively licensed (rule 5), which allows publishing them again; the licences and
   attributions ship beside them.
5. **Permissive weights only.** A model's weights are checked like a dependency: only weights
   under a permissive licence (Apache-2.0, MIT, BSD, CC-BY, CC0) are used, and the same for the
   data a model shipped by the project is trained on. Weights that forbid commercial use or add
   use restrictions are left out, however good.
6. **The cheapest model that does the job**, quantised where that holds the quality, chosen
   against a test set with a number it must reach before it's offered.
7. **Background work yields.** One job at a time, at low priority, and never while a video is
   being transcoded, as stem separation does today.
8. **What is learned from a household stays there.** Models trained on a household's plays or
   library are trained on its server and never leave it.
9. **Rust only.** Models are defined, trained, converted and run in Rust: no Python, no C++
   runtime. The weights are only numbers, so a model made elsewhere is used by loading its
   weights into a Rust definition of it, or by distilling it into a smaller one (see Training
   our own). The stem separator, which is Python today, is ported when a Rust version matches
   it.

## Hardware tiers

| Tier | Needs | Runs |
|---|---|---|
| 0 | Nothing | Today's rules. Every feature works without a model, as now |
| 1 | Any CPU a NAS has, ~1 GB of memory free; integrated graphics used when there | Small models (tens to a few hundred MB, 8-bit): text and audio embeddings, voice activity, language identification, tiny classifiers, per-person taste models |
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

- **Search by description, with no outside model.** (On a server without tier 2, layer 3 below
  can be OpenRouter's, sent the phrase alone, as search is today.) The answer is always a title in the
  library, and Melete already keeps what describes each one: its premise, genres, top-billed
  cast with their characters, key crew and franchise (TMDB's data, migration 0086). Three
  layers, each working without the next:
  1. *Embeddings* (Tier 1). A small multilingual text embedding model turns each title's
     description into a vector once, and a search phrase into one; the nearest titles answer.
     A household's library is small enough to compare every vector each time, with no index.
     This covers what a title is about: "a heist in space", "a sad film about a dog".
  2. *Filters from the phrase* (Tier 1). Names of people, years, decades, genres and running
     times in the phrase are matched against the library's own records, so "90s Tom Hanks
     comedies under two hours" narrows by cast, year and length before the embeddings rank.
  3. *A small local language model* (Tier 2). For phrases the first two don't parse ("like
     Inception but funny"), it turns the phrase into filters and a description to embed, using
     what Melete knows of a title named in it (its premise and genres, from TMDB, if it's in the
     library or a discovery list). It never invents an answer: it only shapes the question the
     first two layers answer.

  OpenRouter stays as it is today, an option an admin turns on with a key, not the way search
  works. What a
  local model can't know is a film it has never seen described, so a phrase naming a title
  that's in neither the library nor TMDB's lists is answered by the description alone.
- **Titles like one, and picks.** The same vectors give "more like this" with nothing sent. A
  person's picks are ranked by how much of what they finished or liked lies close to each title,
  against how crowded the library is there (`helicon_models::taste`): nothing is trained or kept
  per person, their history is their taste. Built: `src/local_ai/taste.rs`.
- **Looking things up on the web.** Picks and "for you" don't need a web search: TMDB's similar
  titles and trending lists (already an outside service, sending a title's id only) and
  ListenBrainz give what's new and what's like something, and the local models rank them. A
  general web search would add little and cost much: searches built from someone's viewing
  would describe their taste to a search engine. So it isn't done for picks. At most, as a later
  option of its own, off by default and through the proxy: a search someone types and sends
  themselves, the phrase alone, through a search API or a self-hosted metasearch, its results
  read by the local model as in layer 3 above.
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
household project, and a household's own history is far too small. Four kinds are, and the two
done on each server need no GPU:

1. **Self-labelled classifiers**, trained on each server from what its own rules found: credits
   frames first. Only the last layer is trained: a published image model, unchanged, turns
   each frame into a few hundred numbers (running a model, not training one), and a tiny model
   on top learns which numbers mean credits. That's thousands of examples of a few hundred
   numbers each, a few seconds on any CPU; the slow part is reading the frames, which credits
   detection does already.
2. **Per-person taste** on top of the embeddings, with nothing to train: each person's picks
   are scored from the vectors of what they finished or liked when asked (Helicon measured
   that counting what they abandoned or skipped made picks worse). Milliseconds on a CPU.
3. **Distilled small models, written in Rust.** A large model (the teacher) answers a task over
   many examples, and a far smaller model (the student) is trained to give the same answers.
   The student needn't resemble the teacher: it's a model of the project's own, defined and
   trained in Rust with Burn, sized for a NAS, and doing one task only. For a mood into mix
   rules, the student isn't a language model at all: a small text encoder with one output per
   rule (genres, energy, tempo, decade), a few MB. For search, a small embedding model trained
   to place titles and phrases where a large embedding model does. The project does this once,
   on its own GPU, from inputs it writes or that are permissively licensed, never a household's
   data, and ships the student like any other model. The teacher counts as a source like any
   other: an open model under a permissive licence, or a hosted one whose terms allow training
   on its answers (many forbid training a competing model). The student does its one task well
   and nothing else, which is the point.
4. **Fine-tuning a published model** (a frame classifier, an embedding model) on a public
   dataset where it falls short, when a test set shows it does.

Each comes with a test set, and a model is only offered once it beats the rule it adds to
without making anything worse (a credits skip that cuts into a scene is worse than none).

## How it would run

- **In Melete, not Pieria.** Pieria reads, repackages, decodes and encodes media and nothing
  more, and makes no network requests; models need downloads, a household's records and
  background jobs, which are Melete's. Pieria's part is the input: the decoded audio and frames
  a model reads. If an app (the Linux music player, say) later runs the same models on the
  device, the model code moves into a crate of its own that both use.
- **Burn to define, train and run models.** Burn is a pure-Rust framework that both
  trains and runs models, on the CPU or, through `wgpu`, on any GPU with Vulkan or Metal:
  the integrated graphics a NAS has (Intel, AMD), a discrete GPU, and Apple devices, with no
  vendor's library. It loads published weights (safetensors, PyTorch files) into a model
  written in Rust and can turn an ONNX file into Rust code. `tract`, a pure-Rust runner for
  ONNX files on CPUs, is the alternative for the smallest models if it proves faster there;
  `candle` runs models on CPUs and NVIDIA or Apple GPUs but has no way to reach integrated
  graphics on a NAS. Step 1 measures Burn's CPU and `wgpu` backends on NAS-class hardware.
- **Kept apart from Melete's own image**: the code that runs the models comes in the `-ai`
  image variant (`compose.ai.yaml`), and the models in the models folder, so Melete's own image
  stays as it is and runs with tier 0 without them.
- **Tier 1 in Melete itself**, in-process, at low priority.
- **Tier 2 in a sidecar** beside Melete, as the stem separator is: a container of its own, on the
  GPU, talking through a folder of job files, publishing no port. One sidecar for all Tier 2
  models, so the GPU has one queue.
- **Vectors in SQLite**, as blobs beside the title or track: a few hundred floats per item, a
  few tens of MB for a large library.
- **Decoding through Pieria** in time: the frames and audio a model reads come from the same
  engine that probes and repackages the files, in place of ffmpeg.
- **Clients**: the server does the work by default, and the apps ask it. An app may run a
  published model itself where that helps (offline, or to spare the server): the Linux app,
  being Rust, with the same code and files, and uses its platform's own on-device frameworks where they exist (the iPhone app
  already translates lyrics that way).

## Layout

### Helicon, the models repository

Helicon (`github.com/Virel0/Helicon`) is a Rust workspace, separate from Melete so the weights and training never weigh on it:

| Part | What |
|---|---|
| `crates/models` | Each model's definition in Burn, and its inference: the text encoder, the frame classifier, the taste model, voice activity, language identification. No files, no network, no clock: it's given numbers and gives numbers back, so Melete, the Linux app and training share it |
| `crates/convert` | Loads a published model's weights (safetensors) into its definition, shrinks them to 8 bits where the test set allows, and writes Burn's record |
| `crates/train` | Distillation and fine-tuning, run by the project on its own GPU; a teacher's answers are read from files made beforehand |
| `crates/eval` | Each model's test set and the number it must reach; a release fails if one falls short |
| `models.toml` | Every published model: name, version, tier, size, the source weights' licence, attribution and checksum, and the published file's checksum |

A release publishes each model's file and the licences beside it, with checksums and build
provenance. Melete pins the `models` crate and the manifest's version, so each Melete version
knows exactly which files it runs.

### In Melete

- **`src/local_ai/`, the groundwork**: the catalogue of models this version runs (from the
  pinned manifest); the models folder (`<config>/models`), each file checked against its
  checksum before it's loaded; fetching a model from the project's release when it isn't there,
  through the proxy like any outside service, the only request this part makes; the backend
  (`wgpu` when the server has a GPU it can use, else the CPU, with a thread limit); one queue of
  background work at low priority that waits while a video is transcoded; and measurements per
  model, for the admin page. A model is loaded when a job or a search needs it and dropped when
  idle, so a NAS doesn't hold it in memory for nothing.
- **One module per feature, beside the code it serves**: search by description beside
  `src/ai/` (step 1), the credits classifier in `src/segments/`, subtitle sync in
  `src/subtitles/`, language identification beside `src/track_picks.rs`, taste models beside
  `src/for_you/`. Each uses the groundwork and nothing else of the others.
- **The database**: the models a server has and their state; each title's vector, kept with the
  model version and a digest of the text it was made from, so a changed premise or a new model
  is embedded again in the background; later, tracks' vectors and each person's taste model.
- **Settings**: a Local AI group with the backend (`auto`, `cpu`) and a thread limit, and for
  each feature who answers it: off, local, or OpenRouter. OpenRouter is offered only for what
  a hosted language model can do with text and only once an admin has set it up: the third
  layer of search, picks, mix rules, and translating lyrics and subtitles. So a NAS can run tier
  1 locally and hand those tier 2 tasks to OpenRouter, as today. What leaves the server for each
  is what leaves it today (the phrase typed, the lines to translate), shown beside the choice.
  Never offered to OpenRouter: anything that would send the household's audio or pictures
  (speech to text, stem separation, frames).
- **The API**: what apps call stays as it is. `/api/v1/ai/search`, `/api/v1/ai/music/search`,
  `/api/v1/ai/music/mix` and `/api/v1/ai/picks` answer from the local models or from OpenRouter,
  as an admin chose, with the same answers, so Mneme and Aoide need no change. New admin routes
  list the features and models with their state and measurements, and fetch or remove a model.
- **The admin page, Local AI**: each feature with its tier, model, size, licence, state (not
  fetched, ready, indexing 1,200 of 4,000) and measured time per item on this server, and its
  switch.
- **Tier 2 work in a second process**: the same `melete` binary started as a worker in a
  container of its own, given the GPU, reading jobs from a folder as the stem separator does
  today, so a GPU driver's crash never takes the server down.
- **Images**: Melete's own image is unchanged and runs tier 0. `<version>-ai` is the same
  Dockerfile built with the `local-ai` feature, without the models; once models run on a GPU, it
  adds the GPU's user-space drivers (Mesa's Vulkan drivers for Intel and AMD), and the compose
  file passes the GPU device through, as hardware transcoding on Intel and AMD will need too
  (#580).

### Models: a few shared ones, not one per feature

Most features share a model and add a small part on top: one encoder turns text, sound or
frames into numbers, and a head of a few kilobytes to a few MB turns those numbers into a
feature's answer. Sizes are rough, at 8 bits, until each model is chosen.

| Model | Tier | Rough size | Features |
|---|---|---|---|
| Text encoder (multilingual) | 1 | 30 to 120 MB | Search by description, titles like one, picks, the mix-rules and phrase heads |
| Audio and text encoder | 1 | 100 to 200 MB | Mixes from a mood, music search by sound, genre and mood for untagged music, tracks like one, music taste |
| Image encoder | 1 | 5 to 20 MB | Credits over pictures, scenes after the credits, later camera copies and burned-in subtitles |
| Voice activity | 1 | 2 MB | Subtitle sync; finding speech for the models below |
| Spoken language identification | 1 | 20 to 80 MB | Untagged audio tracks, downloads in the wrong language |
| Beats and downbeats | 1 | a few MB | The Auto DJ on hard music |
| Speech to text | 2 | 0.5 to 1.5 GB | Subtitles where there are none, recaps with nothing to compare, lyrics |
| Translation | 2 | 0.3 to 1 GB | Translating subtitles and lyrics |
| Small language model | 2 | 1 to 2 GB | The third layer of search |
| Stem separation (ported) | 2 | 0.3 to 0.6 GB | The Auto DJ, sing-along, where someone sings, lyrics |

Heads the project ships on top of the encoders: mix rules, reading a search phrase, genre and
mood. Heads each server trains for itself and never downloads: the credits classifier and each
person's taste. Text language identification for subtitles needs no model: counting letter
sequences is enough.

All of tier 1 together is a few hundred MB on disk; each is loaded only while it's working.

### Search by description, step 1, end to end

1. After a scan or a metadata refresh, each movie's and series' text is put together from what
   Melete keeps (title, premise, genres, top-billed cast and characters, key crew, franchise).
   When its digest changed, it's queued, and the text encoder turns it into a vector.
2. A search phrase is read for names, years, decades, genres and running times, matched against
   the library's own records: those narrow the candidates to what fits, and only to titles the
   asking user may see.
3. The rest of the phrase is embedded, and the candidates are ranked by how near their vectors
   are; the answer has the shape `/api/v1/ai/search` gives today.

Nothing leaves the server at any point; the only outside request is fetching the model once,
from the project's own release, and with the files placed by hand not even that.

## Steps

1. Groundwork: the models folder, downloads checked against pinned checksums, the Local AI admin
   page with tiers and measurements; search by description with no outside model (embeddings
   and filters from the phrase) and titles like one.
2. Voice activity for syncing subtitles; language identification for untagged tracks.
3. The credits classifier, self-labelled, and scenes after the credits.
4. The voice stem for where someone sings; per-person taste models.
5. Speech to text: subtitles, recaps with nothing to compare, lyrics.
6. Audio and text embeddings for mixes.
7. A small local language model: the third layer of search, mix rules (distilled), and a better
   local translation model.

## To decide

- Whether `tract` runs the smallest models faster than Burn's CPU backend, from step 1's
  measurements.
- Building Melete for arm64 as well: releases are amd64 only today, and many NAS are ARM.
- How machine-made lyrics are marked to viewers. Machine-made subtitles are listed with
  `"machine_made": true` and the title "Machine-made".
- The exact NAS-class machine tier 1 is measured on (a low-power x86 CPU with integrated
  graphics, at first).

Candidate models for each step, with their licences checked, are chosen when the step is taken
up: model releases move quickly, and a licence or a size noted now would be stale by then.
