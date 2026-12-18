# Apps' AI features offline, with the models on the device (proposal)

Status: a proposal, for review before any code. Nothing is built or decided by merging it; each
step below becomes its own issue, and its own decision where one is needed, when it's taken up.
It builds on `docs/LOCAL-AI.md` and follows its rules.

The apps' AI features ask the server: finding films by description, music by a sentence, mixes
from a mood, music by its sound, subtitles translated or made from speech. Away from the server,
or with no signal, they stop working. This proposal is for an app to fetch some of the local
AI's model files, and the part of the library a feature needs, from its own server, keep them
for a while, and answer on the device when it can't reach the server.

The short answer, worked out below: **two music features are worth running on the device, and
the rest are better made ahead on the server and carried with the offline copy.** Mixes from a
mood and music by a sentence need one text encoder and a tiny head (about 225 MB on disk), no
library data from the server, and they answer over the music the device holds. Subtitles,
translations and book moods are made on the server before a file is downloaded. Search by
description, picks and music by sound can follow later, if they're wanted, with the per-person
data described here.

## What runs where today

| Feature | Route | Answered on the server by | What the app does with the answer |
|---|---|---|---|
| Films and series by description | `POST /api/v1/ai/search` | Title vectors from the text encoder, or OpenRouter (`src/api/ai.rs`) | Mneme lists the titles |
| Featured for you, titles like one | `GET /api/v1/ai/picks`, `GET /api/v1/{kind}/{id}/similar` | Title vectors and each person's history (`src/local_ai/taste.rs`), or OpenRouter | Mneme lists them |
| Music by a sentence | `POST /api/v1/ai/music/search` | OpenRouter only for now; local in #698 | Aoide and Aoide-Linux run the filters as a songs query |
| Mixes from a mood | `POST /api/v1/ai/music/mix` | The text encoder and the mix-rules head (`src/local_ai/mix.rs`), or OpenRouter | Both Aoide apps run the rules in their own SQLite store |
| Music by its sound | `POST /api/v1/ai/music/sound-search` | Track vectors from the sound encoder, a phrase from the description encoder (`src/local_ai/sound.rs`) | Lists the tracks |
| Subtitle translation | `POST /api/v1/files/{id}/subtitles/translate` | OPUS-MT pairs (`src/local_ai/translating.rs`) | Lists the result as a machine-made subtitle |
| Subtitles from speech | made in the background | Whisper and voice activity (`src/local_ai/subtitles.rs`) | Lists them as machine-made |

What the apps already do on their own:

- **Mixes already run offline once they're rules.** A mix is smart-playlist rules, and both Aoide
  apps evaluate rules against their own SQLite store (`CurationStore.evaluate` in Aoide's
  CurationKit, `Store::evaluate` in Aoide-Linux's `aoide-store`). Only turning the words into
  rules needs the server.
- **Offline copies.** Mneme downloads converted copies of films and episodes on iPhone and iPad,
  not on Apple TV (its `DownloadStore` is built for iOS only). Aoide downloads tracks to
  Application Support with a background session. Offline copies carry the file's own and
  sidecar subtitles, but not machine-made ones: a copy takes only `s` and `x` tracks
  (`src/offline/making.rs:233`).
- **Translation on the device.** Aoide translates lyrics with Apple's Translation framework;
  the system downloads each language pair from Apple once.
- **Books.** Arche reads aloud with the voices installed on the device and guesses a chapter's
  mood from its words until Melete's mood model serves them (`docs/BOOKS.md`).

## Rules

1. **The server answers first.** The device answers only when it can't reach the server, so the
   freshest library, search memory and the limits per hour stay where they are.
2. **The same files, the same code, the same answers.** The device runs the model files the
   server runs, by the same Rust code, and gives answers in the shape the route gives, so the
   app's screens don't change. A Swift copy of the logic would drift.
3. **Nothing leaves the household.** A device gets models and library data from its own server
   and from no one else. A device's request never makes Melete fetch anything from outside: the
   server serves only files already in its models folder. Apps never contact Helicon.
4. **Each person gets only what they may see.** Any library data sent for a feature is filtered
   by that person's access, as every route is (`src/access.rs`): their libraries, their age
   limit, unrated titles hidden under a limit.
5. **Checked before it's loaded.** Every model file is checked by size and SHA-256 after download
   and again before each load, as the server does.
6. **Off until chosen.** An admin lets apps keep AI features offline (off by default); then each
   person turns it on in an app that shows what it takes (size, which features).
7. **Made ahead rather than on the device, where that works.** What can be made on the server
   before a file leaves (subtitles from speech, translations, a book's moods) is made there and
   carried with the offline copy. A phone shouldn't spend its battery redoing the server's work.
8. **Kept for a while, then gone.** Library data expires when the device hasn't reached the
   server for a while; everything goes on sign-out, revocation, or when the person turns it off.

## Which features are worth it

Sizes are the catalogue's (`src/local_ai/catalogue.rs`). Memory and speed on a phone are
**estimates**, from Helicon's server measurements and published measurements of similar models
on phones, until step 1 measures them.

| Feature | Model files on disk | Memory while answering (est.) | Speed on a phone (est.) | Library data on the device | Verdict |
|---|---|---|---|---|---|
| Mixes from a mood | text encoder 223 MB (weights 213.7, tokenizer 9.1) + mix-rules head 0.4 MB | 300 to 500 MB, only while asked | Under 0.1 s a phrase; the library's genre names once, a few seconds, then kept | None from the server: the genres of the tracks the device holds | **Yes, first** |
| Music by a sentence | the same encoder (shared), plus #698's head or rules | as above | as above | as above | **Yes, first, once #698 is built** |
| Music by its sound | description encoder 503 MB at 32 bits | 0.6 to 1 GB | 0.1 to 0.5 s a phrase | 2,048 bytes a track: 4 MB for 2,000 downloaded tracks, 102 MB for 50,000 | Later, Aoide-Linux first |
| Films and series by description | text encoder 223 MB | 300 to 500 MB | Under 0.1 s | About 2 KB a title: about 5 MB for 2,000 films and 500 series | Not now |
| Featured for you, titles like one | None: picks rank vectors | small | instant | Vectors, crowding, the person's history | No: keep the last answer |
| Subtitle translation | 296 to 342 MB per language pair, one way | 0.4 to 0.7 GB | Minutes per film on a phone CPU | None | No: made ahead on the server; Apple's own framework at most |
| Subtitles from speech | Whisper large-v3 turbo 1.62 GB; tiny 76 MB but weak outside English | 2 GB+; tiny 0.2 GB | Too slow on a phone for a whole film; tiny near real time | None | No: made ahead on the server |
| Books: moods, panels, read-along | made on the server (`docs/BOOKS.md`) | | | Carried with the offline edition | No model on the device |
| Books: read aloud | a narrator needs 6 to 8 GB of GPU memory | | | | No: Arche keeps the device's voices |

### Mixes from a mood, music by a sentence: yes

These are the features people want with no signal: in a car, on a plane, on a walk, with
downloaded music. The answer is rules or filters, and both Aoide apps already run those against
their own store, so only the reading of the words moves. The device needs the text encoder and
the mix-rules head, and the genre names of the music it holds, which it already has in its store.
It turns each genre name into a vector once and keeps those beside the model's id. Offline,
the rules run over what's playable: the tracks downloaded to the device.

The encoder is not small: 213.7 MB of weights, of which 192 MB is its token table (250,002
pieces × 384 numbers × 2 bytes), the price of reading a hundred languages. Its body is six layers
384 wide, the size of the small embedding models that published measurements put at 1 to 3 ms a
phrase on a 2024 iPhone's CPU through Core ML. Burn's CPU backend is less tuned than Core ML;
Helicon measured it at 11.9 whole titles a second on a low-power 4-core x86 CPU without AVX, and a
phrase is far shorter than a title's text. Hence the estimate of well under 0.1 s, to be measured.
In memory, Helicon measured 287 MB once loaded and 490 MB at its peak (Helicon's
`text-encoder-memory` decision), on a server encoding batches of titles; one short phrase at a
time should peak lower. It's loaded when asked and dropped when idle: the server drops it after
ten minutes (`src/local_ai/search.rs`), a phone sooner, after a minute.

### Music by its sound: later

The description encoder (the text half of CLAP) is 503 MB at full precision, more than twice the
text encoder, with a body about eight times heavier (12 layers, 768 wide). Track vectors are 512
numbers of 4 bytes, 2,048 bytes a track. Offline only the downloaded tracks matter, so the data is
small (4 MB for 2,000 tracks), but the model isn't. Worth it on Aoide-Linux, where it's the same
crate and a laptop has the memory; on a phone only once a 16-bit file exists (about 251 MB) and
someone asks for it.

### Films and series by description, picks: not now

Offline, Mneme can only play its downloads, and a few dozen downloaded films don't need search by
description. Apple TV has no downloads and stays at home beside the server. The data would be
cheap: a title's vector is 384 numbers of 4 bytes, 1,536 bytes; with its ids, year, running time,
genres and top-billed cast for the phrase filters (`src/local_ai/phrase.rs`), about 2 KB, so
about 5 MB for 2,000 films and 500 series. The cost is the 223 MB encoder in a second app. If
it's wanted later, searching the household's catalogue offline to plan what to download, the
titles pack below serves it.

Picks need no model at all on the device, only vectors, crowding and the person's history. But a
pick that can't be played offline is no use, so the app keeps the last list it was given and
shows that.

### Subtitles and translation: made ahead on the server

A film's subtitles are known before it's downloaded. So the server makes them, as it does now,
and the offline copy carries them: machine-made subtitles from speech, and translations into the
person's languages (`/api/v1/me/languages`), asked for with the copy. That needs one change in
Melete (step M2): copies take machine-made tracks as well as `s` and `x` ones.

On the device itself, a translation pair is 300 MB for one direction, and Whisper turbo 1.6 GB;
transcribing a film on a phone would take a long time and much of the battery. For a subtitle
nobody prepared, the Apple apps can use Apple's Translation framework on iPhone and iPad, as
Aoide does for lyrics. It isn't Melete's model: the system downloads the language from Apple, so
it is offered as the person's own choice and named as Apple's. It isn't available on tvOS.

### Books: nothing to run on the device

`docs/BOOKS.md` already makes moods, panels and alignment on the server and sends an offline
edition "with its prepared data". The narrator needs a GPU. If bubbles are later read and
translated on a tap, their text is found on the server and carried with the edition, and
translating it on the device is the case above.

## Running the models on Apple devices

The device must place a phrase where the server placed the titles and tracks, so it must run the
same model, not one like it. Apple's own embeddings (`NLContextualEmbedding`) are a different
space and can't be compared with the server's vectors.

| Option | What Helicon would publish | Licence | Added to the app | tvOS | Same answers as the server | Fits the rules |
|---|---|---|---|---|---|---|
| **Burn, compiled for iOS** (CPU; Metal through `wgpu` later) | Nothing new: the same `.bpk` and tokenizer files; a library for the app built from Helicon's crates | MIT/Apache-2.0 (Burn), GPL-3.0 (Helicon) | A static library, a few MB (to measure) | Rust's `aarch64-apple-tvos` is now tier 2; not needed here | Yes: the same code and files | Yes: Rust only (decision 421) |
| ONNX Runtime with its Core ML provider | An ONNX file, exported in Rust by `burn-onnx` (experimental in Burn 0.22), checked against the `.bpk` | MIT | 20 to 35 MB static, reported | Builds | Close, not exact; tokenizer, pooling and heads written again in Swift | A C++ runtime in the app, and a second file per model |
| Core ML | An `.mlpackage`, made by Apple's `coremltools` (Python) from PyTorch | System framework | Nothing | Yes | Close; the Neural Engine is the fastest and most frugal | No: Python in Helicon's chain |
| MLX Swift | The weights as safetensors, the model written again in Swift | MIT | A few MB and Metal shaders | Builds; GPU unclear | Close; a second definition to keep in step | A second definition of every model |
| ExecuTorch | A `.pte` exported from PyTorch | BSD-3 | A few MB | Unclear | Close | No: Python |

**Recommended: Burn, the same files.** Helicon's `helicon-models` crate is pure Rust with no
network code, so it builds for `aarch64-apple-ios` with Burn's CPU backend (unverified until step
1). The device then runs the same tokenizer, the same encoder and the same head on the same file
as the server, and the answer logic in Rust gives the answer's JSON directly. Nothing new for
Helicon to export, one file per model, checked by the same SHA-256. The cost: CPU only at first
(no Neural Engine), a Rust library inside Swift apps, and more memory than Core ML would use.

The fallback, if step 1 finds Burn too slow or too heavy on a phone: ONNX exported by `burn-onnx`
from the same weights, checked against the `.bpk` by Helicon's eval, run by ONNX Runtime with the
Core ML provider. That needs Python nowhere, but adds a second file per model and a C++ runtime
to the app, against decision 421, so it would need its own decision.

What Helicon would add (steps H1 to H3): a crate for the device that checks and loads the files
and answers in JSON over a small C interface; the answer logic Melete and the device share; and a
build of that crate for iOS and the iOS simulator, as an XCFramework published with Helicon's
releases with its SHA-256, so Swift Package Manager pins it by checksum and the apps build without
a Rust toolchain.

Other limits on Apple devices:

- **Memory.** Apple publishes no per-app limit; going past it ends the app. 300 to 500 MB while
  answering is fine on phones with 4 GB or more in the foreground, and too much in the
  background, so the model is loaded only for a request someone makes in the app and dropped
  after. The Increased Memory Limit entitlement isn't needed at these sizes.
- **Storage.** Files go in Application Support, excluded from backups, with the system's file
  protection, never in Caches, which the system may empty. Two apps don't share a copy unless
  they share an App Group; only Aoide needs one at first.
- **Apple TV: no.** tvOS guarantees an app only 500 KB of lasting local storage; everything else
  can be purged when the app isn't running. Apple TV stays beside the server, has no downloads in
  Mneme, and has no Translation framework.
- **App Store.** The apps aren't on the App Store today. Apple documents downloading models after
  install (Core ML's "Downloading and compiling a model on the user's device"), and model files
  are data, not code. Being GPL-3.0, the apps' place on the App Store is a separate question that
  this doesn't change.

## Running them on Linux

Aoide-Linux is Rust (GPL-3.0, edition 2024). It depends on Helicon's crates directly, with Burn's
CPU backend, as Melete does: no export, no C interface, the same files. Its tests can use the
same fixtures. The Flatpak build vendors the crates as it does the others. Files go in
`~/.local/share/aoide/models`, readable by the user only; there is no system file protection, so
disk encryption is the person's. Music by its sound fits here first: a laptop has the memory for
the description encoder.

## What Melete serves

New routes, all for anyone signed in (`x-melete-access: user`), all off until an admin turns on
`MELETE_LOCAL_AI_ON_DEVICE`, and each feature offered only while the server's own local AI answers
it and its files are present and checked.

### What a device may keep: `GET /api/v1/ai/device`

```json
{
  "on": true,
  "helicon": "0.1.0",
  "features": [
    { "feature": "music_mix", "models": ["text-encoder-1", "mix-rules-1"], "packs": [] },
    { "feature": "music_search", "models": ["text-encoder-1", "mix-rules-1"], "packs": [] }
  ],
  "models": [
    { "id": "text-encoder-1", "licence": "Apache-2.0", "attribution": "…",
      "files": [{ "name": "text-encoder-1.bpk", "bytes": 213700352, "sha256": "19f3…" }] }
  ],
  "packs": [],
  "keep_days": 30
}
```

It lists what this person's devices may fetch, from the catalogue this Melete version pins.
#697's `GET /api/v1/ai` gains, per feature, `device: true` when it's offered here, so an app
reads one route to know what answers where.

### Model files: `GET /api/v1/ai/device/files/{name}`

- `{name}` must be a file name in the catalogue (`catalogue::MODELS`); anything else is a 404,
  never a path.
- Served from the models folder only while it's the catalogue's file: checked by size and
  SHA-256 once, the check kept against the file's size and time, and done again when either
  changes. A file that fails is a 404 and is reported on the Local AI page. Fail closed.
- Byte ranges and `If-Range`, so a download resumes; the `ETag` is the SHA-256, which never
  changes for a name. `Cache-Control: private`.
- The bearer token as on every route; a background download on iOS sends it with the request. If
  that turns out not to hold, the offline copies' short-lived link (`POST …/link`, a token kept
  hashed, 24 hours) is the pattern to copy.
- At most two downloads at once per person, so one device can't take the server's disk or line.

### Library data: `GET /api/v1/ai/device/packs/{name}` (later)

Not needed for mixes and music search. For the later features:

- `titles`: each film and series the person may see that has a vector: id, kind, TMDB id, year,
  running time, genres, the top-billed people's ids and names (for the phrase filters), crowding,
  and the vector. About 2 KB a title.
- `tracks-sound`: the sound vectors of tracks the person may see, for the ids the device asks
  for (its downloads), 2,048 bytes each.

Each pack is built with the same access SQL as the route it stands in for, and keyed on the
server by `Access::key()`, so people who see the same share a cached pack. Its header names the
model that made its vectors (`text-encoder-1`), and its version: a digest of the model, the
access key and the newest change. `If-None-Match` answers 304; `?since=<version>` answers the
rows added or changed and the ids gone since; a different access key or model answers the whole
pack with `"replace": true`, and the device drops everything else. Vectors travel as the 32-bit
little-endian bytes they're kept as (`vectors::to_blob`), in a binary body for the large packs.

### Keeping devices up to date

- On `/api/v1/events`, `ai_device_changed` tells a device that's connected when the models
  change, the feature is turned off, or the person's access changes. It carries nothing else.
- Otherwise the app looks at `GET /api/v1/ai/device` when it starts and at most once a day.
- New models download in the background, on Wi-Fi unless the person allows otherwise. The old
  model and data stay in use until the new ones are complete and checked, then are swapped at
  once and deleted.

### On the device

- Only what the features turned on need: about 225 MB for the music features.
- Library data is deleted after `keep_days` (30) without reaching the server; models stay while
  the feature is on in the app, and are deleted 90 days after last use.
- Everything is deleted on sign-out, when the server answers 401 (the session was revoked), when
  the server says on-device AI is off, or when the person turns it off.
- Each person signed in on a device has their own folder; a device signed in as one person
  never opens another's data.

## Security and privacy

- **Nothing beyond the household.** Devices fetch from their own server only, through the same
  way in they use now. A device's request never starts a download from Helicon; that stays an
  admin's action on the Local AI page. On the device, phrases typed offline never leave it.
- **Vectors show what's in the library.** A pack is never shared between people with different
  access, and never served to someone who can't see the titles in it. Mixes and music search send
  no library data at all.
- **Age limits.** The same filter as search: a person under a limit gets only titles rated
  within it, and none without a known rating.
- **A lost device.** Revoke its session (`DELETE /api/v1/auth/tokens/{id}`); the app deletes its
  data at its next contact, and at the latest after 30 days without one. On Apple devices the
  files sit under the system's file protection, readable only once the device has been unlocked.
  Model files are the project's public files and hold nothing of the household.
- **A swapped model file.** The app checks size and SHA-256 after download and before every
  load, against the values the server gave when the file was fetched; hashing 225 MB takes well
  under a second on a phone. A file that fails is deleted and fetched again; it's never loaded.
  The app also refuses a model id whose architecture its library doesn't know.
- **Packs.** Each is checked for the model id it names before use, and isn't used with any other
  model.
- **No secrets travel.** Model files and packs hold no tokens or keys; download URLs carry
  nothing but the file name.

## Offline and online answers

The same features with the same answer shapes:

- **Mixes** give `MusicMix` (rules, names, rejected) and **music search** `MusicFilters`, built
  by the same Rust code on both sides (step H1), so the app decodes the same type whichever
  answered.
- **Search** (later) gives the route's `results` and an empty `suggested`, as a local answer does
  now, with `search` null: an offline search isn't kept in search memory, and search memory
  doesn't move offline results.

How the app chooses:

1. If the server is reachable, it asks the server, with a short timeout (3 seconds).
2. If not, or the request fails for the network, and the device has the feature's models (and
   pack, where one is needed) ready and checked, it answers on the device and says so quietly
   ("Answered on this device").
3. Otherwise it says the feature needs the server, as today.

The device answers with whatever pair of model and data it has, which always agree, since a pack
names its model and a new pair replaces the old only once both are ready. When the server has
moved to a newer model, a device that hasn't connected since keeps answering with the older one:
its answers are as of its last contact, never a mix of two versions. A device whose app is too
old to know a model's architecture doesn't fetch it and answers only online until the app is
updated.

The server can still answer with OpenRouter where an admin chose it; offline the device answers
with the local model. The answer's shape is the same; its reading can differ.

## Steps

Each with a rough size. Step 1 decides between the Burn path and the fallback before any of the
rest is built.

### First

1. **Measure Burn on a phone** (Helicon, a spike, not merged as a feature): the text encoder and
   the mix-rules head built for iOS with Burn's CPU backend in a test app, timed on a phone a
   few years old and a current one: loading, hashing, a phrase, the genre names, peak memory, the
   library's size. Go if a phrase takes under 0.2 s and memory peaks under 600 MB. About 300
   lines.

### Helicon

- **H1. Shared answers**: the music phrase rules (years, lengths) and mixes into rules, moved from
  Melete into a Helicon crate both use, with Melete's tests moving with them. About 800 to 1,200
  lines, much of it moved.
- **H2. The device crate**: checks files, loads and drops models, answers in JSON, with a small C
  interface for Swift and a Rust interface for Aoide-Linux; no network code. About 600 to 900
  lines.
- **H3. The iOS build**: an XCFramework for iOS and its simulator, built reproducibly on a macOS
  runner, published with the release and its SHA-256. About 200 lines and CI.
- H4. Only if needed: a 16-bit description encoder for phones, or ONNX export for the fallback.

### Melete

- **M1. Serving devices**: `MELETE_LOCAL_AI_ON_DEVICE`, `GET /api/v1/ai/device`, the file route
  with ranges and checks, the `device` flag in #697's answer, `ai_device_changed`, the contract
  and tests. Two routes. About 700 to 1,000 lines.
- **M2. Offline copies carry machine-made subtitles**, and can ask for translations into the
  person's languages, made before the copy is ready. About 500 to 800 lines.
- M3. Later: the `titles` pack, for search by description and picks on the device. About 900 to
  1,200 lines.
- M4. Later: the `tracks-sound` pack. About 400 to 600 lines.

### Apps

- **A1. Aoide on iPhone and iPad**: a setting that shows the size, background downloads checked
  by SHA-256, the device crate through Swift Package Manager, mixes and music search answered on
  the device when the server can't be reached. About 1,000 to 1,500 lines.
- **A2. Aoide-Linux**: the same with Helicon's crates directly. About 800 to 1,200 lines.
- **A3. Mneme**: offline copies list the machine-made subtitles M2 adds. Small. No model.
- **A4. Arche**: nothing for models; prepared data comes with offline editions (`docs/BOOKS.md`).
- Later: music by its sound on Aoide-Linux (after M4), then search by description in Mneme (after
  M3), if asked for.

## To decide

- **Which features first.** Recommended: mixes from a mood and music by a sentence, in Aoide and
  Aoide-Linux. Nothing on Apple TV. Video features stay on the server.
- **How Apple devices run the models.** Recommended: Burn compiled for iOS, the same files as the
  server, if step 1 meets its marks; else ONNX Runtime with the Core ML provider, from ONNX that
  Burn exports, as a separate decision since it ships a C++ runtime.
- **How the Swift apps get the Rust library.** Recommended: a prebuilt XCFramework from Helicon's
  releases, pinned by SHA-256 in Swift Package Manager, built reproducibly, so building an app
  needs no Rust toolchain.
- **Where the shared answer logic lives.** Recommended: in Helicon, used by Melete and the
  device crate, rather than written again in Swift.
- **Which checksums a device trusts.** Recommended: those the server gives in
  `GET /api/v1/ai/device` (its own pinned catalogue, over a signed-in connection), for model ids
  whose architecture the app's library knows, so models can move with the server without an app
  update. Pinning them in the app instead would tie every model change to an app release.
- **The admin switch.** Recommended: `MELETE_LOCAL_AI_ON_DEVICE`, off by default, and then each
  person turns it on in the app.
- **Downloads over mobile data.** Recommended: Wi-Fi only unless the person allows otherwise.
- **How long data is kept.** Recommended: library data 30 days without reaching the server;
  models until the feature is turned off or 90 days unused.
- **Subtitle translation on Apple devices offline.** Recommended: translations made ahead with
  the offline copy (M2); Apple's Translation framework only as a choice the person makes, named
  as Apple's, since the system fetches languages from Apple.
- **A smaller text encoder for devices.** An 8-bit token table would make the file about 118 MB
  instead of 214, as a second file checked against the first's vectors. Recommended: not at
  first; the same file keeps one artefact and exact answers.

## Sources

- Rust's platform support, for `aarch64-apple-ios` and `aarch64-apple-tvos`:
  https://doc.rust-lang.org/beta/rustc/platform-support.html
- Burn's ONNX export (experimental since 0.22): https://github.com/tracel-ai/burn-onnx
- Core ML, downloading a model after install:
  https://developer.apple.com/documentation/coreml/downloading-and-compiling-a-model-on-the-user-s-device
- The Increased Memory Limit entitlement:
  https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.kernel.increased-memory-limit
- tvOS local storage: https://developer.apple.com/library/archive/documentation/General/Conceptual/AppleTV_PG/
- Apple's Translation framework: https://developer.apple.com/documentation/translation
- Small embedding models timed on a phone through Core ML:
  https://github.com/software-mansion/react-native-executorch/pull/1465
- ONNX Runtime on mobile, and its size: https://onnxruntime.ai/docs/build/custom.html
