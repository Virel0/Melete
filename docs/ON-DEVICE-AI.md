# Music AI offline, with the models on the device

Status: the scope and the choices are decided (see Decided); nothing is built yet. Each step
below becomes its own issue when it's taken up. It builds on `docs/LOCAL-AI.md` and follows its
rules.

The apps' AI features ask the server, so away from it, or with no signal, they stop working. Two
of them are the ones people want most with no signal, in a car, on a plane, on a walk, with
downloaded music: **mixes from a mood** and **music by a sentence**. This design lets Aoide on
iPhone and iPad and Aoide-Linux fetch the model files those two need from their own server,
keep them, and answer on the device when the server can't be reached. They need one text encoder
and a tiny head, about 225 MB on disk, and no library data from the server: they answer over the
music the device already holds.

Every other AI feature stays on the server; why is under "Left out".

## What runs where today

| Feature | Route | Answered on the server by | What the app does with the answer |
|---|---|---|---|
| Mixes from a mood | `POST /api/v1/ai/music/mix` | The text encoder and the mix-rules head (`src/local_ai/mix.rs`), or OpenRouter | Both Aoide apps run the rules in their own SQLite store |
| Music by a sentence | `POST /api/v1/ai/music/search` | OpenRouter only for now; local in #698 | Both Aoide apps run the filters as a songs query |

- **Mixes already run offline once they're rules.** A mix is smart-playlist rules, and both Aoide
  apps evaluate rules against their own SQLite store (`CurationStore.evaluate` in Aoide's
  CurationKit, `Store::evaluate` in Aoide-Linux's `aoide-store`). Only turning the words into
  rules needs the server.
- **Downloads.** Aoide keeps downloaded tracks in Application Support, fetched with a background
  session; offline, those are what can play.
- **Genres.** The server reads a mood against the genre names of the music the asker may see
  (`src/api/ai/music.rs`); each app's store keeps the genres of the tracks it holds, so the
  device has the names it needs.

## Rules

1. **The server answers first.** The device answers only when it can't reach the server, so the
   freshest library and the limits per hour stay where they are.
2. **The same files, the same code, the same answers.** The device runs the model files the
   server runs, by the same Rust code, and gives answers in the shape the routes give, so the
   apps' screens don't change. A Swift copy of the logic would drift.
3. **Nothing leaves the household.** A device gets models from its own server and from no one
   else. A device's request never makes Melete fetch anything from outside: the server serves
   only files already in its models folder. Apps never contact Helicon.
4. **Checked before it's loaded.** Every model file is checked by size and SHA-256 after download
   and again before each load, as the server does.
5. **Off until chosen.** An admin lets apps keep these features offline, and each person turns it
   on in the app, which shows what it takes.
6. **Kept for a while, then gone.** Models go when the feature is turned off or long unused, and on
   sign-out or revocation.

## The two features on the device

Sizes are the catalogue's (`src/local_ai/catalogue.rs`). Memory and speed on a phone are
**estimates**, from Helicon's server measurements and published measurements of similar models
on phones, until step 1 measures them.

| | Mixes from a mood | Music by a sentence |
|---|---|---|
| Model files | text encoder 223 MB (weights 213.7, tokenizer 9.1) + mix-rules head 0.4 MB | the same encoder, plus whatever #698's local answer uses |
| Memory while answering (est.) | 300 to 500 MB, only while asked | the same |
| Speed on a phone (est.) | under 0.1 s a phrase; the genre names once, a few seconds, then kept | the same |
| Library data from the server | none | none |

The device turns each genre name in its store into a vector once and keeps those beside the
model's id. Offline, the rules and filters run over what's playable: the tracks downloaded to
the device.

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

## Left out

Considered and left out of this feature, each staying on the server: music by its sound (the
description encoder is 503 MB, and each track's vector would have to be sent), search by
description and picks (offline, the video app can only play its downloads, and the title vectors
would show each person's part of the library), subtitles from speech and their translation
(Whisper turbo is 1.6 GB and a language pair 300 MB each way, too much for a phone), and book
moods and narration (made on the server, `docs/BOOKS.md`). Nothing runs on Apple TV: tvOS
guarantees an app only 500 KB of lasting storage, and Apple TV has no downloads and stays beside
the server.

## Running the models on Apple devices

The device must read a mood the way the server does, so it must run the same model, not one like
it. Apple's own embeddings (`NLContextualEmbedding`) are a different model with different
answers.

| Option | What Helicon would publish | Licence | Added to the app | Same answers as the server | Fits the rules |
|---|---|---|---|---|---|
| **Burn, compiled for iOS** (CPU; Metal through `wgpu` later) | Nothing new: the same `.bpk` and tokenizer files; a library for the app built from Helicon's crates | MIT/Apache-2.0 (Burn), GPL-3.0 (Helicon) | A static library, a few MB (to measure) | Yes: the same code and files | Yes: Rust only (decision 421) |
| ONNX Runtime with its Core ML provider | An ONNX file, exported in Rust by `burn-onnx` (experimental in Burn 0.22), checked against the `.bpk` | MIT | 20 to 35 MB static, reported | Close, not exact; tokenizer, pooling and head written again in Swift | A C++ runtime in the app, and a second file per model |
| Core ML | An `.mlpackage`, made by Apple's `coremltools` (Python) from PyTorch | System framework | Nothing | Close; the Neural Engine is the fastest and most frugal | No: Python in Helicon's chain |
| MLX Swift | The weights as safetensors, the model written again in Swift | MIT | A few MB and Metal shaders | Close; a second definition to keep in step | A second definition of every model |
| ExecuTorch | A `.pte` exported from PyTorch | BSD-3 | A few MB | Close | No: Python |

Burn is the choice (see Decided). Helicon's `helicon-models` crate is pure Rust with no network
code, so it should build for `aarch64-apple-ios` with Burn's CPU backend (unverified until step
1). The device then runs the same tokenizer, encoder and head on the same files as the server,
and the shared answer logic gives the answer's JSON directly. The cost: CPU only at first (no
Neural Engine), a Rust library inside a Swift app, and more memory than Core ML would use.

If step 1 finds Burn too slow or too heavy on a phone, the fallback is ONNX exported by
`burn-onnx` from the same weights, checked against the `.bpk` by Helicon's eval, and run by ONNX
Runtime with the Core ML provider. It needs no Python, but adds a second file per model and a C++
runtime to the app, against decision 421, so it would need a decision of its own.

Other limits on Apple devices:

- **Memory.** Apple publishes no per-app limit; going past it ends the app. 300 to 500 MB while
  answering is fine on phones with 4 GB or more in the foreground, and too much in the
  background, so the model is loaded only for a request someone makes in the app and dropped
  after. The Increased Memory Limit entitlement isn't needed at these sizes.
- **Storage.** Files go in Application Support, excluded from backups, under the system's file
  protection, never in Caches, which the system may empty.
- **App Store.** The apps aren't on the App Store today. Apple documents downloading models after
  install (Core ML's "Downloading and compiling a model on the user's device"), and model files
  are data, not code. Being GPL-3.0, the apps' place on the App Store is a separate question that
  this doesn't change.

## Running them on Linux

Aoide-Linux is Rust (GPL-3.0, edition 2024). It depends on Helicon's crates directly, with Burn's
CPU backend, as Melete does: no export, no C interface, the same files. Its tests can use the
same fixtures. The Flatpak build vendors the crates as it does the others. Files go in
`~/.local/share/aoide/models`, readable by the user only; there is no system file protection, so
disk encryption is the person's.

## What Melete serves

Two new routes, for anyone signed in (`x-melete-access: user`), both off until an admin turns on
`MELETE_LOCAL_AI_ON_DEVICE`. They offer only the models the two features need (the text encoder,
the mix-rules head, and whatever #698's local answer adds), and a feature only while the server's
own local AI answers it and its files are present and checked.

### What a device may keep: `GET /api/v1/ai/device`

```json
{
  "on": true,
  "helicon": "0.1.0",
  "features": [
    { "feature": "music_mix", "models": ["text-encoder-1", "mix-rules-1"] },
    { "feature": "music_search", "models": ["text-encoder-1", "mix-rules-1"] }
  ],
  "models": [
    { "id": "text-encoder-1", "licence": "Apache-2.0", "attribution": "…",
      "files": [{ "name": "text-encoder-1.bpk", "bytes": 213700352, "sha256": "19f3…" }] }
  ]
}
```

It lists what devices may fetch, from the catalogue this Melete version pins. #697's
`GET /api/v1/ai` gains, for these two features, `device: true` when they're offered here, so an
app reads one route to know what answers where.

### Model files: `GET /api/v1/ai/device/files/{name}`

- `{name}` must be the name of a file of one of the offered models; anything else is a 404, never
  a path.
- Served from the models folder only while it's the catalogue's file: checked by size and
  SHA-256 once, the check kept against the file's size and time, and done again when either
  changes. A file that fails is a 404 and is reported on the Local AI page. Fail closed.
- Byte ranges and `If-Range`, so a download resumes; the `ETag` is the SHA-256, which never
  changes for a name. `Cache-Control: private`.
- The bearer token as on every route; a background download on iOS sends it with the request. If
  that turns out not to hold, the offline copies' short-lived link (`POST …/link`, a token kept
  hashed, 24 hours) is the pattern to copy.
- At most two downloads at once per person, so one device can't take the server's disk or line.

### Keeping devices up to date

- On `/api/v1/events`, `ai_device_changed` tells a connected device that the models changed or
  the feature was turned off. It carries nothing else.
- Otherwise the app looks at `GET /api/v1/ai/device` when it starts and at most once a day.
- New models download in the background, on Wi-Fi unless the person allows otherwise. The old
  model stays in use until the new one is complete and checked, then is swapped at once and
  deleted.

### On the device

- Only what the features turned on need: about 225 MB.
- Models are deleted when the person turns the feature off, 90 days after last use, on sign-out,
  when the server answers 401 (the session was revoked), or when the server says on-device AI is
  off. Anything kept per person (the genre names' vectors) goes after 30 days without reaching the
  server.
- Each person signed in on a device has their own folder.

## Security and privacy

- **Nothing beyond the household.** Devices fetch from their own server only, through the same
  way in they use now. A device's request never starts a download from Helicon; that stays an
  admin's action on the Local AI page. Phrases typed offline never leave the device.
- **No library data travels.** The routes serve the project's public model files only; the
  device reads its own store. A person's access and age limit are untouched: the rules and
  filters run over tracks the app already has.
- **A lost device.** Revoke its session (`DELETE /api/v1/auth/tokens/{id}`); the app deletes what
  it kept at its next contact. Model files hold nothing of the household.
- **A swapped model file.** The app checks size and SHA-256 after download and before every
  load, against the values the server gave when the file was fetched; hashing 225 MB takes well
  under a second on a phone. A file that fails is deleted and fetched again; it's never loaded.
  The app also refuses a model id whose architecture its library doesn't know.
- **No secrets travel.** Model files hold no tokens or keys; download URLs carry nothing but the
  file name.

## Offline and online answers

The same features, with the same answer shapes: mixes give `MusicMix` (rules, names, rejected)
and music search gives `MusicFilters`, built by the same Rust code on both sides (step H1), so
the app decodes the same type whichever answered.

How the app chooses:

1. If the server is reachable, it asks the server, with a short timeout (3 seconds).
2. If not, or the request fails for the network, and the device has the feature's models ready
   and checked, it answers on the device and says so quietly ("Answered on this device").
3. Otherwise it says the feature needs the server, as today.

When the server has moved to a newer model, a device that hasn't connected since keeps answering
with the one it has; genre vectors are kept per model id, so two versions never mix. A device
whose app is too old to know a model's architecture doesn't fetch it, and answers only online
until the app is updated.

The server can still answer with OpenRouter where an admin chose it; offline the device answers
with the local model. The answer's shape is the same; its reading can differ.

## Steps

Each with a rough size. Step 1 decides between Burn and the fallback before the rest is built.

### First

1. **Measure Burn on a phone** (Helicon, a spike, not merged as a feature): the text encoder and
   the mix-rules head built for iOS with Burn's CPU backend in a test app, timed on a phone a few
   years old and a current one: loading, hashing, a phrase, the genre names, peak memory, the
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

### Melete

- **M1. Serving devices**: `MELETE_LOCAL_AI_ON_DEVICE`, `GET /api/v1/ai/device` and the file
  route, for the models these two features need, with ranges and checks; the `device` flag in
  #697's answer; `ai_device_changed`; the contract and tests. Two routes. About 700 to 1,000
  lines.

### Apps

- **A1. Aoide on iPhone and iPad**: a setting that shows the size, background downloads checked
  by SHA-256, the device crate through Swift Package Manager, mixes and music by a sentence
  answered on the device when the server can't be reached. About 1,000 to 1,500 lines.
- **A2. Aoide-Linux**: the same with Helicon's crates directly. About 800 to 1,200 lines.

## Decided

- **Scope: mixes from a mood and music by a sentence, in Aoide on iPhone and iPad and in
  Aoide-Linux.** They're the features people want with no signal, they need no library data from
  the server, and both apps already run their answers against their own store. Every other AI
  feature stays on the server, and nothing runs on Apple TV (see Left out).
- **Apple devices run the models with Burn compiled for iOS, once step 1 shows a phrase in under
  0.2 s and a peak under 600 MB.** The device then runs the same files with the same code as the
  server, so answers match and Helicon publishes nothing new; Core ML and ExecuTorch would need
  Python, MLX a second definition of each model. If step 1 falls short, ONNX Runtime with Core ML
  comes back as a decision of its own, since it ships a C++ runtime.
- **The Swift app gets the Rust library as a prebuilt XCFramework from Helicon's releases,
  pinned by SHA-256 in Swift Package Manager and built reproducibly.** Building the app then
  needs no Rust toolchain, and the library is checked like a model file.
- **The answer logic both sides use lives in Helicon,** used by Melete and by the device crate.
  One copy keeps the server's and the device's answers the same; a Swift copy would drift.
- **A device trusts the checksums its server gives in `GET /api/v1/ai/device`, for model ids
  whose architecture the app's library knows, and checks every file after download and before
  every load.** The server's list is its own pinned catalogue, over a signed-in connection, so
  models can move with the server without an app release, and a swapped or damaged file is never
  loaded.
- **`MELETE_LOCAL_AI_ON_DEVICE` is off by default, and each person then turns it on in the app.**
  As with every local-AI feature, an admin chooses first, and a person chooses what lands on
  their device, seeing its size.
- **Models download over Wi-Fi only unless the person allows otherwise.** 225 MB shouldn't come
  out of a data plan unasked.
- **What a device keeps per person goes after 30 days without reaching the server; models go
  when the feature is turned off or after 90 days unused.** Long enough for a trip, short enough
  that a forgotten device doesn't keep things for good.
- **Subtitle translation isn't run on the device.** It stays on the server, made there ahead of
  being needed; offline, Apple's Translation framework is only the person's own choice in the
  app, named as Apple's, since the system fetches languages from Apple.
- **No 8-bit text encoder at first.** An 8-bit token table would make the file about 118 MB
  instead of 214, but as a second file with slightly different answers; one file keeps one
  artefact and answers that match the server's exactly.

## Sources

- Rust's platform support, for `aarch64-apple-ios`:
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
