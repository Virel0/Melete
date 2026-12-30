# Changelog

Every notable change to Melete is listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). The reasons behind each behaviour
are in the decisions table of [`docs/DESIGN.md`](docs/DESIGN.md).

## [Unreleased]

## [0.17.0] - 2026-12-30

### Added

- Manage, System, "Approved at once" shows everyone in one table, with the kinds of request
  that skip approval for them: movies, series, anime, music, books, audiobooks, comics and
  manga, each on or off, or everything.
- A request that should have been approved at once but wasn't says why, with a link to the
  setting that settles it. Before, it waited without a word, for example when there were two
  comics libraries and none was chosen for manga.
- An artist or album found on Deezer can be asked for while MusicBrainz is busy. Melete keeps
  looking it up in the background for up to three days, then makes the request. Your requests
  lists what's still being looked up, and why when it had to give up; anything there can be
  taken back.
- On compatible browsers, choose Auto for a converted download preview to adjust H.264
  quality to the time each segment takes to prepare and arrive.
- Books, audiobooks and comics have a history (Manage, Books, History), as films, series and
  music do: searched, grabbed, imported, failed, blocklisted, set aside and taken off. What was
  searched for and downloaded before is filled in as far as it's still kept.
- Highlights and bookmarks in books, and bookmarks in comics, for reader apps to keep in step
  between a person's devices, offline changes and deletions included. They're the person's own: no
  one else sees them, admins included. A book or chapter someone has them in isn't moved to the
  trash when a better copy or a volume replaces it.
- `GET` and `POST /api/v1/books/marks`.
- Moods in the web reader, for admins: choose what each chapter of a book or comic feels like
  (calm, warm, joyful, sad, tense, dark, eerie or grand) and how strongly, for reader apps to set
  their light and sound by.
- A book can bring its own: `Dune.epub.moods.json` beside `Dune.epub` is read, never written.
- `GET /api/v1/books/editions/{id}/moods` and `PUT /api/v1/manage/books/editions/{id}/moods`.
- Requests for books, audiobooks and comics show how they're getting on, as films and music do:
  looking, downloading, copying home and in the library. While one is looked for, it says how
  the last search went, such as nothing found, nothing that fits, or no indexer with comics
  categories. A series says how many volumes are here (`GET /api/v1/progress/books/{id}` and
  `/progress/comics/{id}`, and `progress` on the requests).
- Search, and Search and choose, for each wanted book and comic.
- More pages for Books in Manage: its queue, replaced files, what each indexer is asked for,
  how downloads arrive, and Formats, where the formats taken are put in order.
- `wanted_book_id` and `wanted_comic_id` on a download, and `books` for clearing failed ones.
- **Better copies of books and manga.** Turn on "Replace downloads with better copies" in
  Manage, Books, Formats, and Melete keeps looking for a book in a format you rank higher (an
  EPUB for a PDF), and for coloured copies of manga volumes it had to take in black and white.
  The old file goes to the trash for 30 days. Only files Melete downloaded are replaced. It's
  off until you turn it on.
- Add a book or comic file of your own: Books, "Add a file". Choose EPUB, PDF, CBZ, CBR or
  CB7 files; each is opened and says what it is, for you to put right, and then goes into the
  library you choose, named as downloads are. A file that's there is never replaced. Admins may always; anyone else
  once an admin ticks them on the same page.
- The Books page names comics by their series, and a long author name no longer hides the title.
- Books is in the menu as soon as there's a books or comics library, even an empty one, with
  "Ask for a book" beside "Add a file".
- For apps: `/books/uploads` to send a file, see what it says it is, and add it.
- A Library page for Books in Manage: every book, audiobook and comic series, with its files,
  search, sorting and filters. "Can't be opened" lists the files left off the shelf and why, such
  as copy protection or a format Melete doesn't read.
- `GET /api/v1/manage/books`, for admins.
- **CBR and CB7 comics** (RAR and 7-Zip) are read like CBZ: their pages, ComicInfo and covers, in the reader apps, over OPDS and with KOReader's sync. Those already in your libraries are read at the next scan. The files themselves aren't changed.
- `GET /api/v1/books/editions/{id}/illustrations`: a book's own pictures and where each one
  falls, so a reader app can show one across the whole screen between two chapters. Page
  ornaments are left out.
- **What's inside a download is checked before it's imported.** One that comes with a program, a shortcut or a script, or whose film, music, book or picture is really something else, is held: nothing of it reaches the library, Manage says why, and an admin chooses **Import anyway** or **Block it**. Subtitles or a cover that aren't what they say are left out, and the rest comes home.
- Every film and episode is opened before it's imported, also when TMDB doesn't know how long it runs. One that can't be read, or has no picture, isn't imported, and another is looked for. When an admin has said a title's running time is right after all, a video that can't be read still comes in.
- Admins can check for shared Deluge destinations while finding download folders. The optional check explains when watch-only files will need manual cleanup without enabling deletion.
- Administrators can opt in to previewing completed Deluge videos over SFTP through
  the downloads API. Playback supports seeking and needs no local import.
- Music found on Deezer can show its cover or the artist's picture. Off until an admin turns on
  "Show Deezer's covers and artists' pictures" beside the search. The server fetches each once
  and keeps it for 30 days; browsers and apps never ask Deezer.
- Music to ask for can be found on Deezer: quicker than MusicBrainz, forgiving of typos, and the
  best known first. Off until an admin turns on Music search on Deezer under Outside services;
  only the words typed, and Deezer's id for what's asked for, leave the server. MusicBrainz is
  still searched when Deezer doesn't answer, or when someone presses for it.
- "Deezer through the proxy" covers this search too, so Deezer can be kept from seeing the
  server's address.
- Admins can split a provider's SFTP address into Host and Port before testing a download server. Melete rejects sign-in links in these fields and the Deluge Web address.
- **Stream without importing** on eligible Downloads rows lets an administrator
  choose and watch a completed video in the browser. Scheduled imports still run.
- Pieria can copy compatible video while converting 96 kHz stereo or
  5.1 TrueHD and DTS-HD Master Audio to 48 kHz AAC, including the usual
  stereo mix from 5.1.
- Your viewing and reading history one entry at a time, newest first, and deleting a single
  one, for apps so far (`GET` and `DELETE` under `/api/v1/me/history/viewings` and
  `/api/v1/me/history/sittings`). Each person sees only their own.
- Your account lists your viewing and reading history one entry at a time, newest first, and
  lets you delete any of them on its own.
- In Linux builds with Pieria, admins can opt into listening suggestions
  on Downloads. Melete samples up to three short sections of an imported
  video. Findings cannot reject an import.
- Alerts by webhook or email also say when an indexer has failed in every RSS sync for 3 hours,
  and when it answers again. Only the indexer's name goes in the alert.
- **Converts video on Intel and AMD graphics chips.** Most laptops and small computers have one built in. Add `compose.vaapi.yaml` and Melete tries the chip when it starts, then converts on it, with the processor taking over whatever the chip can't do. On a small Intel computer a 4K HDR film went from 0.6 to 1.5 times playing speed, and a 1080p one from 3.6 to over 8. Not yet tried on real AMD hardware.
- Keeping a title out of your own stats: a movie, a series, a book or a whole book series
  (`/api/v1/me/history/left-out`, for apps so far). Your history of it is still kept, so
  letting it back in brings it all back.
- **Files that don't look right**, under Manage, System, Libraries: what nothing in your libraries uses, noted at each whole scan. Programs and shortcuts, half files and archives, empty folders, the same file kept twice, kinds of files Melete doesn't know, videos that can't be opened, and files that aren't what their name says. Each can be dismissed for good, and files you pick can be moved to their library's trash, which keeps them for 30 days. Melete never touches them by itself. **Full check**, below the list, reads every file from start to end to find damaged and cut-short ones: you start it, it uses the disks half the time at most, waits while someone watches, and carries on after a restart.
- A listening age in the yearly Replay and on the Music stats page: how old someone would be who
  was 18 when the music you play most came out, with the years and the songs behind it. It's
  worked out on the server from your own plays, and needs no birthday.
- Figures for a music stats page beyond Replay's: time by day, month and hour, genres, and
  the artists first played in a period (`GET /api/v1/me/stats/listening`). Each person can
  ask only about themselves.
- With a compatible Pieria helper, long M2TS library copies can seek
  across regular 24000/1001 fps movies whose keyframes land between
  whole ticks of the transport clock.
- Play supported 60000/1001 fps M2TS videos with an odd number of
  pictures per group when Pieria supplies a verified schedule.
- Explicit HEVC M2TS copies can retain mono, stereo, 3.0, 4.0, 5.0 or
  5.1 AAC with a compatible Pieria helper. The player must accept the
  original channel count.
- With a compatible Pieria helper, explicit library copies can play
  eligible HEVC M2TS movies as fragmented MP4 with stereo AAC, including
  BT.709 SDR, HDR10 and HLG.
- Manage, Books has "Add new", as the other services do: look for a book, audiobook, comic or
  manga series, or add a file you already have.
- The optional Pieria probe can keep two Matroska audio tracks, including their
  languages, titles and default flags. Uncertain tracks still go through ffprobe.
- The optional Pieria library probe can read more Matroska files, including HEVC Main
  and Main 10, selected 5.1 and 7.1 audio and up to two SubRip or ASS subtitle tracks.
- The optional Pieria library probe can keep up to sixteen Matroska subtitle
  tracks, including translations stored before or between audio tracks.
- With Pieria subtitles enabled, Melete can use the movie's timing when converting plain MP4 subtitles to WebVTT. Older helpers and unsupported edits fall back to FFmpeg.
- **Stream without importing** now appears on eligible downloads in
  progress. The player opens paused by default so you can check the
  buffer before pressing Play.
- Your account shows how much of your viewing and reading history is
  kept, and lets you stop keeping it or delete the last hour, day,
  30 days or all of it. Melete shows it to nobody else, admins
  included.
- Panel by panel, in the web reader: a comic's panels one after the other, each as large as the
  screen allows, in the order the comic reads (right to left for manga). A page whose panels
  can't be told apart is shown whole.
- `GET /api/v1/books/editions/{id}/panels/{file}`: where a comic page's panels are, in reading
  order, for the apps to do the same.
- Audiobook scans and import checks can use a local Pieria CLI with
  `book-source` for selected AAC and FLAC files. In a pieria build, set
  `MELETE_PIERIA_BOOKS` to its absolute path to opt in.
- Players that request fragmented H.264 with 7.1 AAC can now use
  Pieria for eligible MP4 library files with indexed video and
  supported lossless audio.
- Players can set `avc_fmp4` on a library HLS copy request to accept
  fragmented H.264 with 7.1 AAC from Pieria. Compatible TrueHD and
  DTS-HD Master Audio conversions keep distinct side and rear speakers.
- Builds with the pieria feature can compare library probes with a trusted
  local Pieria CLI. Set `MELETE_PIERIA_COMPARE` to its absolute path to
  compare new scans. The stored results still come from ffprobe.
- Library playback can use Pieria to find segment boundaries for copied video
  in selected MP4 and M4V files. Set `MELETE_PIERIA_COPY_INDEX` in a build
  with the `pieria` feature to opt in. Other files still use ffprobe.
- When a player asks for stereo, Pieria can now mix a compatible three-front
  or side-quad DTS-HD Master Audio track while copying the video.
- The optional Pieria library probe recognizes HEVC MP4 files with a
  single picture and optional mono or stereo AAC, including HDR10 and HLG.
- Keep distinct side and rear speakers on a requested 7.1 AAC conversion
  when copying HEVC library video from compatible TrueHD and DTS-HD
  Master Audio tracks through Pieria.
- The optional Pieria import check can verify HEVC MP4 movies and
  episodes. Staged H.264 and HEVC files with extended language tags
  use ffprobe to check the required language.
- Movie and episode imports can try Pieria for straightforward MP4 runtime checks. Enable it separately from library probes. Uncertain matches still use ffprobe.
- Operators can compare Pieria's keyframe choices with the boundaries used for playback, without changing any segments.
- The optional Pieria library route can now serve stereo or 5.1 AAC
  from DTS-HD Master Audio alongside copied H.264 or HEVC video.
- The optional Pieria library remuxer can now serve copied HEVC in fragmented MP4,
  including HDR10 and HLG, with copied AAC, AC-3, E-AC-3 or no audio.
- For a requested Dolby Vision library copy, Pieria can rebuild missing
  MP4 video headers from the first sync sample. Melete checks the
  resulting map and first fragment before issuing the playback link.
- Builds with the pieria feature can use a local Pieria CLI for simple
  H.264 and AAC-LC MP4 files in the video libraries. Set
  `MELETE_PIERIA_PROBE` to its absolute path to opt in. Other files,
  and music, still use ffprobe.
- With the Pieria feature, admins can try on-demand HLS segments for copied H.264 library video with AAC or no audio. Set MELETE_PIERIA_REMUX to the absolute path of a local Pieria program.
- With the Pieria feature, admins can try embedded WebVTT extraction by setting MELETE_PIERIA_SUBTITLES to a local Pieria program. Unsupported tracks still use FFmpeg.
- The optional Pieria library route can now keep all six speakers when
  converting 5.1 TrueHD to 5.1 AAC alongside copied H.264 or HEVC video.
- The optional Pieria library route can now convert a stereo TrueHD
  soundtrack to stereo AAC when the existing plan calls for that
  conversion and keeps the video unchanged.
- With MELETE_PIERIA_REMUX enabled, players that request Dolby Vision
  can receive compatible Profile 5 and 8 library copies through Pieria.
- The optional Pieria library probe can read mono and stereo Apple Lossless in M4A or MP4, and high-rate FLAC through 192 kHz. Match the file bit rate to ffprobe's rounded duration.
- Native library playback can seek through longer M2TS files with
  regular H.264 groups and stereo AAC when the configured Pieria helper
  supports bounded transport windows.
- With native library remuxing enabled, eligible M2TS clips up to
  12 MiB can play as H.264 and stereo AAC without a local conversion.
- The optional Pieria library probe now handles selected H.264 Matroska files with
  one AAC-LC, AC-3 or FLAC track, including short differences in track lengths.
- Players that explicitly request both layers of a single-track Dolby
  Vision Profile 7 library video can receive them through Pieria.
  Existing players keep the HDR10 base picture.
- With Pieria enabled, players that need stereo can play compatible 5.1 or
  7.1 TrueHD and DTS-HD Master Audio tracks with copied video. Melete
  keeps its normal dialogue, surround and bass levels.
- Operators trying Pieria can see local totals for probe and playback decisions, including failed segments and requests that skipped the helper. The totals contain no file or viewer details.
- Players can request a Profile 8.1 stream from single-track Dolby
  Vision Profile 7, or the HDR10 or HLG base picture of a compatible
  Profile 7 or 8 library video, through Pieria.
- You can open a completed download preview paused, check whether video
  is arriving fast enough or prepare a longer startup buffer before Play.
  These optional checks can load video and never start playback.
- Servers with a compatible Pieria helper can request larger reads for private
  MP4 previews of completed downloads with copied audio. This is off by default.
- Admins can try converting a remote MP4 preview to H.264 with Pieria. Enable the separate helper setting to offer this alongside direct playback.
- Administrators can add `melete::preview=debug` to their server log
  filter to distinguish failures opening and reading direct download
  previews. The diagnostic contains only a fixed stage name.
- Administrators with MeletePlayhead installed on Deluge can set
  MELETE_DELUGE_PLAYHEAD=1 to prioritize missing pieces after a seek
  in a public watch-only stream. Off by default.
- Admins can offer 720p or 1080p H.264 download previews. Choose the quality when opening the preview. Direct playback stays unchanged.
- Linux servers can opt into VA-API for Pieria's private preview conversions.
  A clean refusal before output can retry once on the CPU within the same limits.
- Ranking what you've finished, from each of your stats pages: say how a title was, then which
  of two you liked more until its place is found. Your list shows with the scores and tiers its
  order gives. It's always optional, any answer can be undone, and only you see it.
- Ranking what you've watched, read and heard: say how you felt about a title, answer a few
  "which did you like more?" questions, and it takes its place among your anime, films,
  shows, books or albums, with a score and a tier. For apps so far
  (`/api/v1/me/rankings`); each person sees only their own.
- An ebook and its audiobook as one: with the local AI on, "Ebooks and audiobooks as one"
  (Settings, Local AI) listens to each audiobook that has its ebook in the library, once, in the
  background, and works out when each sentence is read. Reader apps can then switch between
  reading and listening at the same sentence, and highlight the words as they're spoken. Off by
  default; nothing leaves the server, and neither file is changed.
- For apps: `GET /api/v1/books/editions/{id}/read-along` says which recordings can be followed, and
  `GET /api/v1/books/editions/{id}/read-along/{audiobook}/{file}` when each sentence of a chapter is read.
- Melete now keeps when, how long and how far each person read a book or
  comic or listened to an audiobook, for the stats and yearly recap to
  come. It stays on the server, belongs to the person who read, and goes
  with their account. Nothing shows it yet.
- How long a book, manga or comic has left, at your own reading speed, in the web reader: for
  the chapter and the whole book. It shows once you've read for about ten minutes.
- `GET /api/v1/books/editions/{id}/pace`: your speed and the time left, for the apps.
- Figures for a stats page of what you've read and listened to: books, manga, comics and
  audiobooks, over any period, with time, sittings, works finished, authors and genres
  (`GET /api/v1/me/stats/reading`). Each person can ask only about themselves.
- A missing video piece can play from another public torrent you started
  with Stream without importing in the same login. Melete checks both
  torrents and verifies the complete piece before serving any of it.
- Your Replay: the year as a story of cards over the artwork of what you watched, read and
  heard most, with your total, a guess, your favourites, your music, your fullest month and
  hour, one day that stood out and the year before. It opens on 1 December each year, counts up
  to the end of it, and stays to look back at. Home says when it's ready, and it's linked from
  each of your stats pages. Only you see yours.
- A picture of any card of your Replay, upright or square, to save or share. Your own device
  makes it: nothing is uploaded, there's no link, and your name is only on it if you type it.
- Admins can find download folders over pinned SFTP and review separate active and completed folder mappings before saving. The check reads Deluge's folder settings without listing torrents or files.
- Watch-only playback can recover an interior video piece from an
  already open public release even when an extra file shifts its piece
  boundaries. Both releases must still belong to the same public search.
- "Sign in a device" has a page of its own, in the account menu, instead of a form near the
  bottom of Your account.
- A device that gives your username when it asks for a code, from home or through your own
  device on Melete's tunnel, is shown at the top of whichever page you have open. Compare the
  code and let it in or turn it away, without typing anything. Turning one away silences its
  address for an hour.
- For apps: `username` when starting Quick Connect, the devices waiting for you at
  `/auth/quick-connect/waiting`, a `sign_in` event in the live stream, and
  `/auth/quick-connect/refuse`.
- Your stats, in the account menu: a page each for movies, shows, anime, books and music, for
  this month, this year, last year or all time. Each opens with the time it came to and your
  favourites, then figures, time by day or month, genres and the like, and the hours of the
  week, and keeps itself up to date while it's open. Only you see yours.
- A title can be left out of your stats there, and let back in.
- A book can be left out by the edition that was read, as the reading figures name it
  (`PUT /api/v1/me/history/left-out/edition/{id}`); for a manga or comic in a series, the whole
  series is.
- Admins can preview Melete's direct access rules for a single Tailscale device without changing network settings. An optional local check compares the server address without requesting peers.
- What each person has finished and not ranked yet, for apps to offer
  (`GET /api/v1/me/rankings/unranked`).
- Administrators who enable download previews can use the API to play
  verified pieces of a recent single-file v1 torrent while it downloads.
  A missing piece may interrupt playback.
- Administrators who enable download previews can play a verified
  video from a recent multi-file v1 torrent in progress. A shared
  piece may need bytes from other selected files in that torrent.
- Check for leaks, on the VPN's card under Outside services: whether what goes through the VPN
  comes out at your own address, over IPv4 or IPv6, and who looks names up for it. It asks ipify
  and Mullvad's DNS check, only when you press it, and says first what they see. From then on the
  VPN's regular check also says at once when the tunnel comes out at your own address, which is
  only kept in memory (`POST /api/v1/vpn/leak-check`).
- Melete checks the VPN every 3 minutes and tells admins when it goes down or comes back, under
  System and by the alerts already set up. Coming out in another country, and losing its
  forwarded port, are notes there. Only Gluetun beside Melete is asked, and an alert never
  holds the VPN's address. One you stop from Melete stays quiet. `GET /api/v1/vpn/checked`
  answers the latest check.
- Get a comic's or manga's newest chapters before a volume has them: Manage, Books, Wanted comics,
  "Chapters", series by series. Say from which chapter on, and searches and RSS syncs look for them
  beside its volumes. A volume is always taken before chapters, and a chapter that a volume here
  already holds isn't fetched.
- Clear chapters away once their volume is here (off unless ticked for the series): a chapter
  Melete downloaded goes to its library's trash for 30 days, only when the volume's own pages show
  that chapter and nobody is partway through it.
- On a Deluge server without the playhead plugin, administrators can set
  MELETE_DELUGE_EDGE_START=1 to give both ends of a new public watch-only
  download a head start. Off by default.
- Stream without importing can show when playback needs a verified
  piece or a backup supplies one. Retries distinguish a missing server
  reply from waiting for video.
- Melete now keeps the date, the time really played and the audio
  language of each viewing, for the stats and yearly recap to come. It
  stays on the server, belongs to the person who watched, and goes with
  their account. Nothing shows it yet.
- An admin can request automatic removal when starting a watch-only
  torrent. Once the ticket closes or sits idle for 30 minutes, Melete can
  ask Deluge to remove that whole torrent and its files if ownership is
  clear and seeding requirements are met. Checks end after six hours.
- Administrators can choose **Stream without importing** on accepted
  video torrent results and play or end their streams under **Activity →
  Queue**. Deluge can keep the whole torrent and continue seeding.
  Where available, viewers can opt into remote deletion for one stream
  and see whether Melete accepted that request.
- With download previews enabled, uncapped admins can start an accepted
  video torrent through the API and play verified ranges without an import.
  Closing a ticket ends playback access. Deluge keeps the torrent and
  files by default.
- Video search results can flag likely backups for a stream opened in this
  login. You decide whether to start a second torrent. Melete checks each
  replacement piece before serving it.
- Figures for stats pages of what you've watched, for the apps and the web pages to come:
  anime, films and shows, over any period, with time by day, month and hour, top titles,
  genres, studios and people (`GET /api/v1/me/stats/watching`). Each person can ask only
  about themselves.
- Webtoons are read by scrolling down them in the web reader, as one strip. A comic is taken for
  one when its file is tagged Webtoon or Long Strip, or most of its pages are at least twice as
  tall as wide.
- `layout: "scrolled"` in such a comic's manifest, for the apps.
- The figures and the order of the cards for a yearly Replay, for the apps and the web pages to
  come: total time, a guess, the top titles, music, months, hours, a surprise, the year before
  and your own ranking (`GET /api/v1/me/replay`). One story each for what you've watched, read
  and listened to, and one with everything. Each person can ask only about themselves.

### Changed

- Watch-only streams and download previews try smaller chunks after a slow
  read so a player can receive the next bytes sooner on a constrained link.
- Consecutive missing pieces in a paused video can share a single check
  and supporting file handle inside the current playback block.
- Previews of completed seedbox downloads can start and seek sooner on slow
  connections. Large requests deliver the first 64 KiB before filling a larger block.
- **Small computers convert fewer videos on their processor at once.** When **Conversions at once** is empty, Melete still runs up to four, but converts at most half as many on the processor as the computer has cores, so two people's films keep playing instead of four stopping and starting. Copying a film's picture isn't counted, and a number you chose stays as it is. Manage, System, Status now says what the computer has and how many it converts.
- AnimeTosho is no longer offered as a tracker to add, since it has closed. One added before
  stays, and Indexers says it can be removed.
- Searching for music to ask for finds a song or album when its artist is typed with it, such as
  "orbiter noah kahan", and puts what was typed whole first.
- "Ask for something" has books, audiobooks, comics and manga in the same list as movies, series
  and music, instead of a second form at the foot of the page. "Ask for a book" on the Books page
  opens it with books chosen.
- When a paused watch-only video has missing pieces, Melete can keep
  reading adjacent gaps from another verified stream in the same login
  without repeatedly trying the incomplete copy first.
- Eligible H.264 library copies with 7.1 AAC can play across open
  groups of pictures. Pieria now chooses independently decodable
  starts for the fragmented MP4 playlist.
- Pieria probe and keyframe comparisons now share a positional reader.
  It rejects incomplete or oversized replies before sending any data from that range.
- A Pieria build can compare MPEG program stream reports with ffprobe.
  Library scans and import checks still use ffprobe for those files.
- After repeated stalls, a download preview checks how quickly playable
  video arrived before resuming early. When pieces arrive in bursts,
  playback can wait a little longer to avoid another interruption.
- Download previews warn when a fast browser buffer may outrun a slow
  torrent. An explicit startup check can aim for 45 seconds of video
  while the download falls behind.
- Seedbox previews start SSH key exchange while Melete checks the
  selected video with Deluge. Signing in still requires a matching
  selection and a current login.
- If a preview conversion fails, you can try the original video without
  reopening the preview or finding the same file again.
- Completed download previews show how much video is buffered, pause briefly
  to refill after a stall and try to recover from a broken connection at
  the same position. You can stop retries or stay paused.
- After repeated stalls, a download preview can spend up to twelve seconds
  refilling while more video arrives. It can resume sooner if delivery
  speeds up.
- Completed seedbox previews adjust HTTP block sizes to the measured
  connection speed. Queued SFTP reads can wait through longer interruptions
  after the opening block has arrived.
- Melete reserves folder names formed by `melete-watch-` and 32 hex
  digits for streaming. Ordinary grabs, imports and leftover cleanup
  skip these folders even when previews are off.
- An automatic grab whose best release is being streamed takes the next
  best release instead of stopping.
- Send small SSH requests promptly to reduce delays when starting or
  seeking in a seedbox preview.
- Completed seedbox previews can start sooner on slow links. Melete now
  requests an initial 64 KiB over SFTP for ranges larger than 256 KiB.
- Watch-only playback can recover consecutive pieces through one pinned
  seedbox connection. Each piece still requires an active supporting
  stream and a new file check.
- Admins can leave the server IP blank during a local Tailscale check to
  find the address matching the playback device's IP version.
- Admins can preview a direct Tailscale connection from the playback
  device without typing its address. Shared connections get guidance
  for checking a device manually.
- The Tailscale preview now explains what to check when it cannot find
  a server IP, including when the server needs sign-in or approval.
- Eligible stereo and 5.1 TrueHD tracks at 192 kHz can use Pieria for 48 kHz AAC
  with a video copy, including the normal 5.1 stereo mix.
- Another open public stream of the same video can now fill a playback
  gap even when the torrents split the file into different piece sizes.
- After an open backup fills a gap, playback can keep using the completed
  copy across seeks if the whole video matches. No new download starts.
- **Background work gets out of the way of a film that's being converted.** Seek-bar previews, looking for intros and credits, offline copies, trailers' sound, compressing and the on-device AI's listening now run at the lowest priority, so on a small computer they no longer slow down what someone is watching.
- When an open stream has no video listed yet, the Queue waits briefly for
  Deluge and checks again. Choosing a video remains up to the viewer.

### Fixed

- The account page no longer scrolls sideways on a phone: the hidden field behind **Choose a
  picture** was as wide as a visible one.
- AV1 offline copies and conversions on processors without AVX, such as many small PCs' Celerons:
  the encoder crashed there. They're made with its plain code, more slowly.
- A stalled or dead torrent for a book or comic is replaced by another release, as a film's is.
- Books' downloads show under their own title in the list of what's on the move, and a failed
  one stops counting once another brought the book.
- A comic's chapter is no longer taken for the volume of the same number: chapter 12 and volume 12
  are two entries, and having the chapter doesn't stop the volume being looked for. Chapters are
  listed after a series' volumes. Every comic is read once more at the next scan.
- A file or release named "Vol.3 Ch.12" is the one chapter, not volume 3.
- A manga volume whose own details give its first chapter's number is listed by its volume.
- A chapter you add yourself is placed as one: "Chapter 012", not "Volume 12".
- The Music, Movies, Shows and other stats pages no longer slide sideways on a phone when the
  fullest month is January or December.
- Searching for music, and asking for what was found, no longer fails as soon as MusicBrainz is
  busy: it's tried for up to half a minute, goes ahead of background matching, and a search made
  before gets its last answer when MusicBrainz is slow.
- An artist search no longer waits more than three seconds for artists' portraits.
- A library whose folder is new and empty can be used. Melete takes an empty folder for a share
  that isn't mounted, so every download into one waited with no end. The Libraries page now has
  "Start using it" beside such a folder, for a library that never had files, and the warning
  says so (`GET /api/v1/libraries/to-start`, `POST /api/v1/libraries/{name}/start`).
- A tall page in the web reader is fitted to the window instead of losing its foot.
- When Pieria is enabled for library scans, Melete now uses ffprobe
  for MP4 files with extended language tags so a conflicting tag
  cannot change the audio language shown for a track.
- A long download preview stays available for seeking while the server
  sends video. The file choice still expires after 30 minutes idle.
- Download previews can distinguish a file that H.264 conversion does
  not support from a timeout. You can still try the original video.
- When Deluge lists a video before creating the file, verified playback can wait for
  the first piece or use a matching piece from a backup already open in the same login.
- When an MP4 download starts playing before its index arrives, the web
  player can wait for the missing range and retry automatically. This
  also works with Deluge servers that do not allow custom plugins.
- H.264 previews can play MP4 files whose last AAC packet or rounded
  movie duration extends just past the video. Mono and stereo AAC-LC
  at 32 kHz can also play without converting the audio.
- Download preview checks can report how much video has buffered sooner
  when the browser stops loading a paused high-bitrate video.
- A download preview could repeat a fraction of a second when playback
  resumed after a dropped connection.
- Keep retrying within the existing startup limit when the first byte of a video
  is available but a later opening piece is still downloading.
- A book or comic share that has just dropped out no longer makes its library look emptied. A
  file someone adds, a download, or a song from YouTube waits instead of going into the empty
  folder underneath, even when the share goes between two files of one download, and nothing is
  marked as gone. This also covers a library that was started as new while its share wasn't
  mounted.
- **Collected chapters go to the trash** leaves chapters alone when a volume numbers its own
  chapters from 1 again or has no number, as that volume may not be the one that holds them.
- On a small processor, a paused video keeps its place when someone else's conversion couldn't
  have started anyway.
- Streaming a download carries on when other films are grabbed meanwhile, when an admin saves
  another service's settings, and when Deluge moves the finished torrent. A stream started with
  cleanup is still cleaned up after such a save.
- `MELETE_DELUGE_EDGE_START`, `MELETE_DELUGE_PLAYHEAD` and `MELETE_DOWNLOAD_PREVIEWS` set in
  `.env` reach Melete.
- The log no longer says "making seek-bar previews stopped before the end" at each start when
  they are turned off.
- A large video header can now finish loading on a slow connection before the player
  retries the preview from the beginning.
- The web player can switch a transport copy to H.264 after the
  same video part fails three times, before retries drain the buffer.
- The signed-in browser player can resume a refused MPEG-TS video
  copy as H.264. With hls.js this also covers a later fragment that
  the server cannot safely copy.
- Releases that give a title twice, such as "Title | Other title - S01E05", are found, in searches
  and in RSS syncs, when both are names of the title. TMDB is asked what the title is also called.
  One with a name that isn't known as the title's is still refused, and says so.
  So is one of season 1 when a name could be a later season's.
- Releases whose indexer escapes their names twice ("Tom &amp;amp; Jerry") are matched to their
  title.
- Streaming a download can recover from a longer run of missing pieces.
  After playback advances, the web player can use up to two retries
  previously spent waiting for data. You can still stop retries at any time.
- While streaming an active public download, the web player can wait for
  missing pieces near a failed read before reopening the same video.
  This works with hosted Deluge without a plugin.
- A watch-only stream can keep playing through up to three consecutive
  late pieces in the same response. Melete waits up to three seconds in
  all and verifies each piece before sending any of its bytes. A larger
  piece up to 8 MiB can qualify after at least that much continuous video.
- When the same missing piece keeps interrupting a streamed download,
  the web player can wait several minutes for it to arrive before
  asking for a manual retry. Stop retries remains available.
- Melete declines remote deletion at stream start if another torrent
  already shares the destination or a parent folder. The video remains
  available and ending access frees the stream slot immediately.
- After an interruption, watching ten seconds across several short seeks
  restores the shorter initial retry delay for a watch-only stream.
  Skipping ahead does not count as watching.

### Security

- Melete asks browsers and proxies to keep download lists and refused playback requests out
  of their caches. Download responses also ask browsers to omit the referring URL.
- Changing a download server's host, port, account or SSH key now requires re-entering the SFTP password before testing or saving. A password set in `.env` is never sent to a different server.

## [0.16.1] - 2026-12-21

### Fixed

- The image builds again: the Dockerfile copies `gluetun-roles.example.toml`, which the VPN's new
  values are made from, and a test checks that every file the build compiles in is copied.
  0.16.0's build stopped there, so no 0.16.0 images were published; 0.16.1 is 0.16.0 with this
  fix.

## [0.16.0] - 2026-12-21

### Added

- `GET /api/v1/ai` gains `features`: for finding movies and series by description, music by a
  sentence, mixes from a mood, "Featured for you" and titles like one, music by its sound,
  subtitle translation (with the language pairs it can do now) and subtitles from speech,
  whether each can be asked for now and which engine answers it, `local` or `openrouter`. A
  feature is said to be on only when it will answer, so apps can show each one only where it
  works. `enabled` and `sound_search` keep their meaning.
- Music by a sentence (`POST /api/v1/ai/music/search`) is answered by the local AI wherever it
  answers mixes from a mood, in the same shape as OpenRouter's filters, with nothing sent and
  no hourly limit. Plain rules in English and French read the genres named, years, favourites,
  an order and an artist named in full; the mix-rules model reads which genres fit otherwise.
  Decades written in words ("the nineties", "les années quatre-vingt") are now read by search
  by description and mixes as well, and "rap", "électro" and "classique" name Hip-Hop,
  Electronic and Classical.
- With `MELETE_LOCAL_AI_ON_DEVICE` on (off by default), the apps may keep the text encoder and
  the mix-rules model on a device, so mixes from a mood and music by a sentence answer there
  without a connection: `GET /api/v1/ai/device` lists what a device may keep, with each file's
  size and SHA-256, and `GET /api/v1/ai/device/files/{name}` serves those files, checked before
  they're sent, with byte ranges to resume and the SHA-256 as ETag, two at once per person;
  both open through ways in that open music.
  `GET /api/v1/ai` says per feature whether a device may answer it (`device`), and the event
  stream sends `ai_device_changed` when that changes.
- An AI page under System's settings puts every AI setting in one place: first what each AI
  feature uses now (the local AI, OpenRouter or neither) and what leaves the server for it,
  then the local AI's settings and state, then OpenRouter's, with Turn off and Turn on
  buttons. `GET /api/v1/admin/local-ai` gives the same list as `features`. The
  settings keep their names and meanings, so `.env` files and saved settings work as before.
- OpenRouter has a switch of its own, `MELETE_OPENROUTER` (on or off). Turned off, nothing is
  sent to OpenRouter and the features it answered stop unless the local AI answers them,
  while its key stays stored, so turning it on again needs nothing re-entered. A setup with only a key stays on.
- Requests for books, audiobooks and comics (`POST /api/v1/requests/books`): a book or an
  audiobook by its title and author, a comic or manga series whole, from a volume on, or some
  volumes, each in the requester's language unless they name one. A manga is wanted coloured,
  black-and-white or either: as asked, else the requester's own preference, else the admins'
  default. Approved ones join the wanted lists for books and comics; what's in a library the
  requester may see already is refused.
- Downloaded ebooks and audiobooks are brought home into `Author/Title/` in their library,
  after their files are checked against the wanted book by their title, author, ISBN and
  language. One that doesn't fit is held on the download server, with the reason in the
  download's new `held` field, until an admin chooses Import anyway or Wrong book on the
  downloads page (`POST /api/v1/downloads/{id}/import-anyway`,
  `POST /api/v1/downloads/{id}/wrong-book`). Wrong book blocklists the release and searches
  for the book again.
- Wanted books, audiobooks and comics are searched for on the indexers in their own categories
  (ebooks 7000 and 7020, comics 7030, audiobooks 3030; The Pirate Bay's books, comics and
  audiobooks and Nyaa's translated literature are mapped to those), and an approved book
  request is searched for at once with its best result grabbed. Admins can search for a wanted
  book or comic and see every result with its reasons (`POST /api/v1/wanted/books/{id}/search`,
  `POST /api/v1/wanted/comics/{id}/search`). Book and comic downloads wait on the download
  server until books are imported.
- Book, audiobook and comic release names are read and judged against what's wanted: format,
  language, a comic's volumes, chapters, abridged audiobooks and colour. MOBI and AZW3 are never
  taken; chapters aren't either. A manga wanted in colour takes only coloured releases unless
  black and white is allowed as a fallback, and one wanted in black and white never takes a
  coloured one. Admins rank the formats each kind takes
  (`/api/v1/requests/settings/book-releases`) and can see why a release name would or wouldn't
  be taken for a wanted book or comic (`GET /api/v1/wanted/books/{id}/release`,
  `GET /api/v1/wanted/comics/{id}/release`).
- Admin health has a Books area: book, audiobook, comic and manga requests waiting for a
  decision are counted there, as each other kind is under its own area. The Books service in
  Manage shows them, and `GET /api/v1/admin/health` gains the `books` area, last. The Requests
  area's total still counts only the kinds apps list there.
- Wanted ebooks and audiobooks are searched for on Soulseek too when slskd is set up. An ebook
  is one file and an audiobook is a folder or a single M4B. The best accepted result is grabbed
  from either source, and Soulseek downloads of books are checked and imported like torrents.
- Wanted books, audiobooks and comics for admins (`/api/v1/wanted/books`,
  `/api/v1/wanted/comics`): each with what of it a library has, and taking one off the list,
  after which it can be asked for again. Where approved book requests go
  (`/api/v1/requests/settings/books`), with manga's default colour, and each person's own
  colour for manga they ask for (`/api/v1/me/reading`).
- Audiobooks libraries (`MELETE_LIBRARY_<NAME>=audiobooks:<path>`): each M4B, and each folder
  of audio files (MP3, M4A, Ogg, Opus, FLAC; disc folders included), is an audiobook, with its
  length, chapters, authors and narrators read by ffprobe. An audiobook and its ebook are one
  work when the author and title match, and each one's manifest links the other. Parts are
  served as they are, with ranges, or through stream links like music's, and listening places
  are kept like reading places. Audiobooks aren't listed for the reader app until it plays them.
- A comics library scan reads each CBZ's and image folder's ComicInfo.xml (series, number,
  people, year, language, manga direction, age rating, page types and double pages) and lists
  its pages in natural order, with the chapter each is in.
- `GET /api/v1/books/library`: the EPUBs and comics a person may see, in the reader apps'
  library shape.
- A books library scan reads each EPUB's own details: title, authors and other people with
  their roles, series (Calibre's or EPUB 3's), ISBN, language, publisher, date, description,
  subjects, page direction and cover. What it doesn't say still comes from its folders. A
  copy-protected EPUB is listed and noted as such; one that can't be read is listed with why.
- Books and comics libraries (`MELETE_LIBRARY_<NAME>=books:<path>` and `comics:<path>`, with
  the category `manga` for a comics library of manga). A scan lists each book and comic,
  named from its folders for now: EPUB, PDF, MOBI and AZW3 in a books library; CBZ, CBR, CB7,
  PDF and folders of images in a comics library. MOBI, AZW3, CBR and CB7 are listed with a
  note that they aren't read. Editions of the same book, or the same volume of a series, are
  one work.
- RSS syncs look out for wanted books, audiobooks and comics. When any are wanted, each
  indexer is also asked for its newest releases in the categories of the kinds wanted. A new
  release that names a wanted book (its author and title) or comic (its series) of its kind is
  decided on with the book release rules, and the best one is grabbed when nothing is on its
  way.
- "Search all missing" for books, on the Wanted books and Wanted comics pages: every
  monitored wanted book or audiobook no library has, and every comic with a wanted volume no
  comics library has, searched for one at a time (`"area": "books"` on
  `POST /api/v1/missing-searches`).
- A comic that follows new volumes wants them as MangaUpdates lists them. Its MangaUpdates
  page is read again once a week at most, before an RSS sync or a run, when MangaUpdates is
  on. A comic that doesn't follow new volumes wants only those its series had when it was
  asked for.
- RSS sync searches name the wanted book or comic they were for (`wanted_book_id`,
  `wanted_comic_id`).
- Comics can be read in the reader app: `GET /api/v1/books/editions/{id}/manifest.json` gives
  a comic's pages in the Readium Divina shape (each page's size, spreads, which way it reads,
  chapters), and `GET /api/v1/books/editions/{id}/{file}` its pages (`p000.jpg`…) and cover
  (`cover.jpg`, `cover-large.jpg`, for EPUBs too) as JPEGs sized for the device and cached.
  A scan now reads each page's size from its image's header; comics scanned before are read
  again.
- PDFs are read: a scan measures each PDF's pages, and their pages and covers are served as
  JPEGs like a comic's, drawn by Melete itself (with `hayro`, in a process of its own limited
  in time and memory). PDFs in a comics library are listed for the reader app; PDFs in a books
  library get a manifest and pages but aren't listed until the app shows them.
  An encrypted PDF is listed as copy protected and never served.
- The reader app keeps each person's place in a book or comic on the server:
  `GET` and `PUT /api/v1/books/editions/{id}/progress` read and write it as a Readium Locator
  (the chapter or page, the progression through it and the whole edition, its title, a few
  words of text, the device and when), and `GET /api/v1/books/progress` lists every place,
  newest first. The newest place wins; a device writing an older one is told the newer.
- Asking for a book, an audiobook, or a comic or manga series by its name on Requests' Ask for
  something: a series all of it, from a volume on ("5+"), or some volumes ("1-3, 7"), with or
  without its new volumes, and a manga in colour, black and white, or either. Your requests
  lists and follows them with the rest.
- A Books service in Manage: Wanted books and Wanted comics, each taken off the list from
  there, and its own To decide and Where they go, with manga's default colour. Your account
  has a Reading group for the colour your manga requests ask for.
- A simple reader in the web UI: Books under Watch (once there's anything to read) shows your
  books and comics with your place in each, and opens them in a reader: comics, manga (right
  to left when the comic says so) and PDFs a page at a time, books a chapter at a time. Your
  place is kept as the reader app keeps it, and when another device has a newer one, the
  reader offers to go there.
- `GET /api/v1/books/library?limit=N` returns only the first N editions, so an app can ask
  whether there's anything to read without loading the whole library.
- Books can be read in the reader app: `GET /api/v1/books/editions/{id}/manifest.json` gives
  an EPUB's manifest in the Readium WebPub shape (its chapters with their words and images),
  `GET /api/v1/books/editions/{id}/chapters/{file}` each chapter as clean blocks (headings,
  paragraphs, images, breaks; a very long chapter is cut and says so), and `GET /api/v1/books/editions/{id}/images/{file}` the book's
  own images as JPEGs sized for the device. The library list now gives each book's words and
  chapters. A scan now reads each EPUB's chapters; books scanned before are read again.
- Play a chosen file when a movie or an episode has several: each row of its file list has
  Play, and an episode's files are listed for everyone once it has more than one. The play
  button still picks one by itself.
- `POST /files/{id}/play` takes what the file is played as (`movie`, `series`, or `series`
  with `season` and `episode`) and answers 409 (`not_its_file`) for a file that isn't one of
  its files. The web player says it with every play.
- Downloaded comics and manga come home one volume at a time into `Series/Volume NN.ext` in
  their library (the series' own folder when the library has some of it). Each volume is
  checked by its ComicInfo (series, number, language, black and white) or, without one, by its
  name. The volumes that fit are put in place, and the download is held with the others for an
  admin to import anyway or call wrong.
- Wanted comics and manga are searched for on Soulseek too when slskd is set up, by the
  series' name. Each comic file is a result, and a folder holding two or more accepted volumes
  is offered whole as well, with only those volumes in it. A Soulseek download of comics comes
  home one volume at a time, each checked as a torrent's volumes are.
- A wanted comic or manga can follow its new volumes without MangaUpdates: the last volume
  that release names for it show, in searches and RSS syncs, stands for how many volumes the
  series has while MangaUpdates gives no count. Only names that are the series' exactly, in
  the language wanted, count. Wanted comics show it as "Releases seen up to volume N", and
  `GET /api/v1/wanted/comics` gains `volumes_seen`.
- KOReader's progress sync at `/api/v1/koreader` (set it as KOReader's custom sync server, and
  sign in with a reading key). KOReader's place in each book is kept for the person's other
  KOReader devices; in a comic's CBZ or a PDF, the page also becomes their place in the reader
  app, and a newer place there is sent back to KOReader. A place in an EPUB stays KOReader's
  own, as its position in the text doesn't match the reader app's.
- Finding manga series to request on MangaUpdates (off by default; Outside services,
  MangaUpdates). The ask form's "Find it on MangaUpdates" lists series by the title typed, with
  how many of their volumes are in your library; asking for one takes its title from
  MangaUpdates, follows new volumes only while the series isn't complete, and asks for a
  coloured edition listed as its own series when the request is for colour
  (`GET /api/v1/requests/search/manga`, `mu_series_id` on `POST /api/v1/requests/books`).
  Wanted comics show MangaUpdates' volume count and whether the series is complete.
- OPDS 1.2 catalogues at `/api/v1/books/opds/v1.2/catalog.xml`, for e-readers that speak only
  the older Atom catalogues: the same shelves, search, covers and downloads
  as the 2.0 catalogues, signed in with a reading key.
- OPDS 2.0 catalogues for e-readers and reading apps at `/api/v1/books/opds/v2/catalog.json`,
  signed in with a reading key: shelves for the newest, books and comics, search by title,
  series or author, covers, and downloads of each EPUB, PDF or CBZ the person may see (with
  byte ranges, so a download can resume). The account page's E-readers section gives the
  address.
- OPDS-PSE in the OPDS 1.2 catalogues: readers that support it (Panels, KOReader and others)
  read a comic page by page at their screen's width, starting at the last page read in the
  reader app. Comics kept as folders of images are listed there too.
- Finding books and audiobooks to request on Open Library (off by default; Outside services,
  Open Library). The ask form's "Find it on Open Library" lists works by the title and author
  typed, marked in your library, wanted or asked for by you; asking for one takes its title,
  author and editions' ISBNs from Open Library (`GET /api/v1/requests/search/books`,
  `ol_work_id` on `POST /api/v1/requests/books`). Wanted books keep those ISBNs, and a book
  is in the library when an edition has one of them.
- Reading keys: each person makes a key per e-reader on their account page (E-readers), and
  the e-reader signs in with their user name and that key, never their password, over HTTP
  Basic or KOReader's own headers. A key reaches only the reading routes, sees only what its
  person may see, and is revoked on its own; changing the password revokes them all. Wrong
  keys are slowed down as sign-ins are. KOReader can check its key at `/api/v1/koreader`; its
  progress sync follows.
- Settings for what Melete reads when it starts, beside the ports compose publishes: the
  tunnel's outside address and range (a new "Melete's own tunnel" page), HTTPS's PROXY
  protocol (a new "HTTPS" page) and how many videos are converted at once (Transcoding, under
  Features). `.env` still wins when it sets them, and a change counts from Melete's next start.
  The tunnel and HTTPS pages say which compose file to add and what to set in `.env` first.
- The PROXY protocol kept in Settings is ignored while HTTPS is off, rather than stopping
  Melete from starting; System status says so (`setting_ignored`), and where to turn it off.
- A series or anime page has "Search for upgrades…": choose the show's own audio language
  (or keep its profile's choice, the default) and the lowest quality to accept for it, then
  search for that show's upgrades (`POST /api/v1/wanted/series/{id}/upgrade-search`). The
  chosen language is used over the profile's for the show's releases, RSS and later episodes.
  A file whose audio tracks all name their language and none is the chosen one counts as below
  the cutoff, and a release in that language replaces it when its quality is allowed and its
  resolution is at least the limit: by default one step below the file's (a 2160p file may go
  to 1080p, not 720p), or a resolution chosen for the show. A file whose tracks don't all name
  their language is never replaced for its language. The managed series list gives each
  show's `audio_language` and `lowest_resolution`.
- With English chosen, a dual-audio release counts as having English. Once imported and
  probed, a release whose file proves to lack the chosen language is blocklisted, and the file
  it was to replace is kept.
- A series or anime page has its own "Search all missing" (`POST
  /api/v1/wanted/series/{id}/missing-search`), for that show alone: the series area's one run,
  paced as the area's, and followed and stopped as it is.
- Machine-made subtitles, made from speech or translated, can now be shown styled: the
  subtitle list marks them `ass` with an `ass_url`, so players that draw ASS, the web player
  among them, get them as ASS made from their lines on request
  (`GET /api/v1/stream/{token}/subtitles/{track}.ass`). White letters in Source Sans 3
  Semibold with a dark outline and a soft shadow, sized to the video, bottom centre inside safe
  margins, two lines at most (long lines split into two of even width), italics kept. The font
  comes with the video's fonts (id 80000), its licence on the Licences page. Text in a script
  the font doesn't cover, such as Japanese, stays plain, listed without `ass_url`. The WebVTT is still served, and the
  track is still marked machine-made. Nothing new is stored.
- Music titles' readings in Latin letters (Settings → Title readings, beside Lyrics
  pronunciation, `MELETE_TITLE_READINGS`, off by default): track titles and artists, album
  titles and artists, and artists' names in Japanese, Korean or Cyrillic come with their
  reading, romanised as lyrics are (青のすみか as "Ao no Sumika"), in `title_reading`,
  `artist_reading`, `album_reading` and `name_reading`. Kanji are read as Japanese when the
  text or the text beside it has kana, such as a kanji-only title by an artist whose name has
  kana. Worked out on the server after each scan, and for the whole library when turned on;
  nothing leaves the server.
- Music titles in English (Settings → Title translation, `MELETE_TITLE_TRANSLATION`, off by
  default, and only with LibreTranslate set up): the same text in a script other than
  Latin translated through the household's LibreTranslate in the background, one text a
  second, each once, in `title_english`, `artist_english`, `album_english` and `name_english`.
  A failed one is tried again an hour later, then later after each failure; a changed title is
  translated afresh. Latin text is never sent.
- Music search (`q` on tracks, albums and artists, and `q_in=track`) also finds titles and
  names by their reading and English, case, spaces, hyphens and accents aside: "aonosumika"
  and "ao no sumika" both find 青のすみか.
- `GET /api/v1/files/{id}/subtitles/translations`: a file's subtitle translations as they
  stand (`waiting` with lines done out of the total, `made` with its track, or `failed` with
  why), without asking for or starting any.
- The event stream sends `translations`: the translations the user asked for that are waiting,
  with their progress, and once more when each is made or fails, so an app knows when to read
  the subtitle list again.
- The Soulseek and VPN (Gluetun) pages under Outside services can make new keys and logins:
  "Make new keys and logins" shows the `.env` lines to paste, Gluetun's whole roles file with
  both keys filled in, and the values for Melete's own settings (filled in on the page, to
  save). They're made fresh each time, shown once and kept nowhere; Melete still writes neither
  slskd's nor Gluetun's files (`POST /api/v1/settings/services/{key}/new-values`).
- Wanted books show their cover from Open Library, when they were asked for by an Open
  Library work that has one. The cover is fetched once by its cover id while Open Library is
  on, kept on the server, and still shown after Open Library is turned off
  (`GET /api/v1/wanted/books/{id}/cover`; `cover` on `GET /api/v1/wanted/books`).

### Changed

- Local AI and OpenRouter are set up on the AI page: their lines on Features and Outside
  services link there. "AI features (OpenRouter)" is now called OpenRouter.
- Request lists and streams (`GET /api/v1/requests`, `/api/v1/requests/events`, the `requests`
  event of `/api/v1/events`) take the kinds to give (`kinds`, `request_kinds`); left out, they
  give movies, series and music only, as before, so apps that don't know book requests never
  meet one. Book, audiobook and comic requests answer with what only they have (author,
  language, a comic's volumes, a manga's colour).
- "Wrong book" on a held comic download now also moves the volumes that download had already
  put in the library to the library's trash, where they can be restored for 30 days. Only files
  the download placed are moved, and only while each is still the very file placed; volumes the
  library had already are never touched, and any file left in place is named in the download's
  message. The downloads list asks first when there are such volumes.
- A book or comic brought home from Soulseek is now recorded by which file it is (size, last
  change, inode and device), as a torrent's files are.
- A backdrop's focus, a title's own poster and backdrop, album covers' colours, and album
  covers and artists' portraits at the sizes apps ask for, are worked out by Melete itself
  instead of ffmpeg: no process is started for them, and they keep working without ffmpeg.
  Images are read under limits set before decoding (no side over 16,384 pixels, no more than
  256 MiB for the pixels), two at a time, on threads of their own. JPEGs are made at quality 86
  with full colour resolution (4:4:4): for a photo within about a dB of ffmpeg's `-q:v 3`, at
  1.2 to 1.6 times the bytes. An image with an EXIF orientation is turned upright.
- `GET /api/v1/settings/services` gives each field `clears`: for a secret saved there, the
  settings that removing it clears too.
- `compose.tunnel.yaml` no longer needs `MELETE_TUNNEL_ENDPOINT` in `.env`: it can be set in
  Settings instead. Melete still refuses to start with the tunnel's port set and no address.
- "Search all missing" for series looks for a pack of the whole show first (the complete series,
  or a batch numbering every episode TMDB lists) when at least half of a show's monitored
  episodes are missing, from two seasons or more. It uses the first missing season's search, so
  no indexer is asked more often; when there's no such pack, that season's own packs are tried
  from the same search, then the other seasons and single episodes, as before.
- When "Search all missing" looks for a pack of the whole show, the season search it uses also
  asks each indexer for the show with no season, so a pack named for all its seasons ("Show
  S01-S05") that an indexer filtering by season would hide is found too. Only that step asks so,
  paced with the rest of its search.
- "Search for upgrades" for series, and a show's own from its page, looks for a pack of the
  whole show first when at least half of a show's monitored episodes on disk are below the
  cutoff, from two seasons or more, as "Search all missing" does for a show mostly missing:
  in its first such season's search, before that season's own packs and its episodes. A
  season whose episodes a pack of several seasons is already bringing isn't searched again.
- For an anime show with its own audio choice, dual-audio releases are tried first within each
  quality rank (in searches, runs and RSS syncs), keeping the original language beside the
  chosen one.
- When full subtitles are wanted and the file has none a person or release made in any of the
  viewer's subtitle languages, playing now picks a subtitle the local AI already translated
  into one of them, with `subtitle_reason` `machine_translation`, so apps can say it's
  machine-translated. Subtitles beside the file, inside it or fetched for it in that language
  always win, and a choice made in the series or subtitles turned off still decide. Playing
  never asks for a translation to be made.

### Fixed

- The AI settings page now shows finding music by description on the local AI wherever mixes
  from a mood run there, as music by a sentence is answered there too. It used to say
  OpenRouter, or off, whatever the local AI did.
- A music file whose content isn't what its name says is no longer read or tagged on a guess.
  The tag reader took some FLAC-in-Ogg files named `.flac` for MP3 or AAC, read nonsense from
  them and, when an album was fixed at import, wrote an MP3's tag into them. Now a kind the
  reader only guessed at counts only when the name says the same and the file doesn't start as
  another container does; otherwise ffprobe says what the file is, as for formats the reader
  doesn't know. An album fix tags each track only as the kind ffprobe finds it to be, and its
  note says what a file is when that isn't what its name says: "couldn't tag 02.flac (it's Ogg
  FLAC, not FLAC)".
- A file whose name gives its episode's title in another numbering than TMDB's is recognised
  when the title differs from TMDB's only by "the", "a" or "an" ("The Power of the Uchiha" for
  "The Power of Uchiha"). It used to show as an extra untitled episode, and the episode it is
  as missing.
- A file whose name gives the title of another episode than its season and episode make it
  (a show kept in several numberings, "S02E36 - <the 36th's title>" under an order whose S02E36
  is the 88th) is counted as the episode its title names, or as none when the order followed
  leaves that one out, rather than listed and played as the episode its numbers say. Underscores
  for spaces no longer hide a name's title. Files counted wrongly before are put right when the
  server starts, and meanwhile such a file is never offered to play: not in an episode's
  file list, next up (a member's or a watch party's), continue watching or a preview clip.
- The Watch home's hero clip plays the audio track picked for the viewer (their audio
  languages, or what they chose earlier in the series), as the player does, instead of the
  file's default track. A clip whose picked track isn't the default goes through a
  conversion, so away from home it isn't played.
- A manga's coloured edition is found on MangaUpdates when it's listed as a spin-off of the
  series, as MangaUpdates mostly lists one ("Maken-ki! - Full Color"), not only as an alternate
  version. An alternate version whose name says it's coloured still comes first.
- Removing a secret under Settings now turns its service off in the same save, instead of
  being refused because another of its settings needs it. Removing OpenRouter's API key clears
  its model too, so AI features stop and nothing more is sent to OpenRouter. The same goes for
  slskd's API key (its address), Deluge's password (Download torrents), the download server's
  password (its host, user, host key and folders), the sign-in provider's client secret (its
  issuer, client id and callback address), OpenSubtitles' key (its login) and password (the
  username), the deSEC token under the DNS challenge (the domain), the email password (the
  username) and the VPN's key (its control server). Under Remove it, the page says what goes
  with it. Saving says when a service is off, and a service with only switches left on shows
  Off rather than what it needs.
- A request to an outside service that fails before any answer now says why underneath, such
  as "DNS couldn't find the name", "the connection was refused", "it didn't answer in time"
  or "the TLS connection failed", instead of only "error sending request". An indexer that
  can't be reached shows the same. The service's address and key still aren't shown.
- A Soulseek download whose track isn't what its name says (an MP3 or FLAC-in-Ogg named
  `.flac`) is checked with ffprobe before anything is imported. When what the track really is
  still meets the music profile and the rest of the album's quality, it's imported named for
  what it is (`02.mp3`, `02.oga`), and the download's message says so; otherwise the download
  isn't put in the library, and its result is blocklisted, as other unsuitable downloads are.
- ffprobe's bit depth is kept with each audio stream (`bit_depth` in a file's media info), so
  a mislabelled 24-bit FLAC counts as FLAC 24bit against the music profile.
- A FLAC or ALAC track named right whose bit depth isn't what its result was taken at (a
  "FLAC 24bit" result that is 16-bit) is checked against the music profile and the rest of the
  album the same way. It keeps its name, and the download is recorded at the quality its
  tracks really are.

## [0.15.0] - 2026-12-15

### Added

- Melete's image with the local AI: each release also publishes `<version>-ai`, the same
  program built with the local AI, so Features → Local AI can run its models. Add
  `compose.ai.yaml` to `COMPOSE_FILE` in `.env` to run it in place of the plain image
  (`MELETE_AI_IMAGE` names another, and the release notes give its digest). The models aren't
  in the image: their files go in `models/` in the config folder, placed by hand or
  downloaded from Helicon's releases (below). The plain image is unchanged.
- Album covers by name (Settings → Outside services, off by default): albums with no cover of
  their own and none from the Cover Art Archive, such as mixtapes, get one from Deezer, or from
  Apple's iTunes when Deezer has none. Only the album's artist and title are sent, a cover is
  used only when both match the album's exactly, and albums are looked up in the background,
  20 an hour, each once (again after 90 days when neither had one). Deezer and iTunes can each
  be sent through the proxy.
- Every torrent Melete adds to Deluge gets the label "melete": Melete turns Deluge's Label
  plugin on and makes the label, and torrents it added before get the label too. Torrents that
  were in Deluge before Melete grabbed them never do. With Melete's folder set
  (`MELETE_DELUGE_FOLDER`, with Deluge's settings), new torrents download into it and the label
  moves finished ones there; the folder must be inside the one the download server's SFTP
  copies from.
- Melete looks each minute for torrents left in Deluge: ones carrying its label that it no
  longer follows (added over an hour ago), and others in error that it doesn't follow. Admin
  health lists how many under System (`download_server_leftovers`, waiting for an admin).
  Melete never removes them; an admin decides in Deluge.
- A setting with Deluge's, off by default: "Let low room cut seeding short"
  (`MELETE_DELUGE_ROOM_CUTS_SEEDING`). On, when the download server is under the room to keep
  free and Melete's torrents done seeding don't free enough, it also removes its own imported
  torrents still short of the seeding their indexer or the general wait asks, with their data,
  those closest to their goal first.
- A setting with Deluge's: "Trackers not set as public or private"
  (`MELETE_DELUGE_UNKNOWN_TRACKERS`), for torrents from an indexer not set as a public or
  private tracker and from no indexer. "Follow the general seeding settings", the default, is
  what Melete did before: such a torrent waits only for the general ratio or hours, so with
  neither set it can be removed right after import, or to make room. "Wait as for a private
  tracker" keeps it until a share ratio of 1 or two weeks seeding, or the general wait where
  that asks more, both after import and when room is low. Pick it if any of your indexers
  might be a private tracker.
- Melete watches the room on the download server once a level is set
  (`MELETE_DELUGE_MIN_FREE_GB`, with Deluge's settings): Deluge's free space on the disk
  Melete downloads to, checked each minute. Below the level, admins are alerted once (and
  again when there's room), admin health shows `download_server_low` under System, new
  torrent grabs wait (`409`), and Melete removes its own torrents already in the library from
  Deluge, with their data, oldest first, until enough is freed. A torrent short of the share
  ratio or time set for seeding stays.
- With Melete's folder on the download server set and SFTP set up, Melete looks through the
  folder each hour for files and folders no torrent in Deluge holds (any torrent, Melete's or
  not) and no download of Melete's may still read (one kept on the download server after its
  torrent was removed, say). Admin health lists them under System (`download_server_files`), the first few by name
  with the day each goes, and each is removed over SFTP once nothing in it has changed for 7
  days and it has been listed for a day. Links are removed as themselves, never followed;
  nothing outside the folder is touched, and without a folder of Melete's own nothing is.
- The image has a healthcheck (`melete healthcheck`), so a Melete that stops answering shows as
  unhealthy, and the server has a watchdog: when it hasn't answered its own health check for two
  minutes, it ends, and the container's restart policy starts it again.
- Seeding per indexer, under Manage → Indexers: a public tracker's torrents are removed from
  Deluge as soon as everything they brought is in the library, and a private tracker's once
  they've seeded to its share ratio or hours, whichever comes first. An indexer not set follows
  the general setting for imported torrents, as every one did before, and that setting still
  says whether a torrent's files go too. `GET /api/v1/indexers/seeding` lists each indexer's
  and `PUT /api/v1/indexers/{id}/seeding` sets one; Prowlarr imports keep it. Each torrent
  grabbed now records its indexer; ones grabbed before count as from the one indexer whose
  results had their title, when only one did. Making room on the download server keeps to
  the same seeding.
- `melete import jellyfin <address>`: brings over each person's watched marks, where they
  stopped, and favourite movies and series from a Jellyfin server, a dry run unless `--apply`
  is given. Jellyfin users are mapped to Melete users by hand (`--user`, `--skip-user`), titles
  are found by TMDB id and episodes by their series' TMDB id with season and episode, never by
  name, and what isn't found is listed. Progress Melete already has is never taken back, so it
  can run twice. The API key comes from `--key-file` or `MELETE_IMPORT_JELLYFIN_KEY` and is
  kept nowhere. The README has a "Coming from Jellyfin" section.
- Mixes from a mood from the local AI: with it on and the mix-rules model's files in the models
  folder, Helicon's mix-rules model reads which of the library's genres fit a description, and
  any song length or part of the listening history it asks for (favourites, rarely played, not
  heard lately, never played); years, and a song length said in so many words, come from the
  words ("80s", "since 2010", "nothing over 5 minutes"). The answer is the same smart-playlist
  rules OpenRouter's mix gives, with no names, and nothing is sent anywhere; when nothing could
  be read as a rule, there are no rules and the answer says why. The model misreads some
  descriptions, so an admin can hand mixes back to OpenRouter (Local AI, Mixes from a mood).
  The apps need no change.
- Settings → Features → Local AI shows how it stands: whether this build can run models,
  whether it's on and how many cores it may use, each model's files with what's wrong with any
  that isn't ready (missing, unreadable, the wrong size or checksum) and the size and SHA-256 it
  must have, and how many of the library's titles have their vectors.
- Local search by description keeps to what the description asks besides its subject: years
  ("90s comedies", "after 2010", "in 1999"), a film's running time ("under two hours"), genres
  as the library names them, and people credited in the library ("with Bill Murray"), in
  English and French. What fits is ranked by the description as before; when nothing fits,
  nothing is found.
- "Featured for you" and titles like one from the local AI: with it on, each person's picks are
  worked out on the server from the titles they finished or put in their favourites, set against
  how crowded the library is around each title, with a reason naming the title it lies nearest.
  Titles like one are those whose vectors lie nearest its own. Nothing is sent anywhere, and
  nothing is trained or kept for anyone. An admin can hand both back to OpenRouter (Local AI,
  Featured for you and titles like one). The apps need no change.
- Search by description on the server: with the local AI on, `/api/v1/ai/search` turns the
  description into a vector and answers with the 20 movies or series the person may see whose
  vectors lie nearest, with nothing sent anywhere and no hourly limit. Search memory works as
  before. An admin can hand search back to OpenRouter (Local AI, Search by description). The
  apps need no change: `/api/v1/ai` says AI is on, and the answer has the same shape.
- Search music by its sound, on the server: with the local AI and search by sound on,
  `POST /api/v1/ai/music/sound-search` turns a description ("slow, sad piano") into a vector
  with the text half of LAION CLAP and answers with the 20 songs the person may see whose sound
  lies nearest, from the vectors the sound encoder keeps for each song. The web app's Ask by
  description shows them as "Sounds like", beside the usual results. `GET /api/v1/ai` says
  whether it answers (`sound_search`). Nothing leaves the server, and it isn't counted against
  the hourly limit.
- Songs read by how they sound, on the server (Features → Local AI, "Search music by its
  sound", off by default): with the local AI and the setting on, the sound encoder (the audio
  half of LAION CLAP) reads three ten-second stretches of each song once, in the background,
  one song at a time and never while a video is transcoded, and keeps a vector for it. It's
  read again when its file changes. Nothing leaves the server. Searching by these vectors comes
  next.
- Subtitles where there are none, made on the server (Features → Local AI, off by default):
  with the local AI on and a model chosen, videos with an audio track and no subtitles inside
  them, beside them or fetched get subtitles in the language spoken, from their speech. Voice
  activity finds where people speak and only that is read by speech to text, the small model
  (quick, good in English only) or the large one (slow on a CPU, good in many languages), one
  video at a time in the background, never while a video is transcoded. They're kept as WebVTT
  in the data folder (`subtitles/machine/`), never in the library, made again when a file
  changes, and removed when it goes. Nothing leaves the server.
- Settings → Features → Local AI shows how fast each model is on this server: how long reading
  a title took, per title, the last time titles were read, and how long a search's
  description took (`timings` on each model in `GET /api/v1/admin/local-ai`).
- The groundwork for Melete's own AI, run on the server (`docs/LOCAL-AI.md`, step 1): a build
  with the `local-ai` feature runs the project's text encoder from Helicon, reading its files
  only from the data folder's `models/` folder and only when each has exactly the size and
  SHA-256 Melete lists. With Local AI turned on (Settings, Features; off by default), every
  movie and series matched on TMDB gets a vector from its name, genres, keywords and premise,
  in the background, on half the server's cores by default and never while a video is
  transcoded; a changed premise or a new model makes it again. `GET /api/v1/admin/local-ai`
  shows each model's files and how many titles have a vector. Search, titles like one and
  picks use them next. Nothing leaves the server.
- Subtitles the local AI made from a video's speech are listed with the video's other
  subtitles (`GET /api/v1/files/{id}/subtitles` and a watch party guest's list), titled
  "Machine-made" and marked `machine_made: true`, and served as WebVTT under the stream link
  like the others, so players, the web player among them, can offer them and show they're
  machine-made. Only those made for the file as it is now are listed.
- Make room's automatic mode, off by default: when a library's disk has less free than the
  level set in Settings → Make room, it acts on that disk's suggestions by itself until what
  it expects to free covers the shortfall, compressing or swapping a title before moving one
  to the trash, at most a few titles a day. It never deletes anything: files wait 30 days in
  the trash, which counts as space on its way back. Each time it acts, an admin alert lists
  what it did, and the Make room page lists it with an Undo for each.
- The Local AI page downloads the models' files: with "Download models from Helicon's
  releases" on, each model that isn't ready has a Download button, and one button downloads
  what the features turned on need, with how many files and how much that is. The page shows
  the file under way with its progress, what waits, and why any failed. A build without the
  local AI says to use the image tagged -ai.
- Download the local AI's models from Helicon's releases (Settings → Features → Local AI, off
  by default): with it on, an admin can download one model's files, or those the features
  turned on need (`POST /api/v1/admin/local-ai/models/{id}/download`,
  `POST /api/v1/admin/local-ai/download`), and `GET /api/v1/admin/local-ai` shows how the
  downloads stand. Files come from the one Helicon release this version names, one at a time,
  resumed after an interruption, and are used only once their size and SHA-256 are the listed
  ones; one that isn't is deleted. Nothing downloads until an admin asks. GitHub sees the
  server's address and which files it asks for; it can go through the proxy. Files placed by
  hand still work, on or off.
- Search memory (Settings → AI features, on by default): after a search by description, what
  each person opens and watches moves up a few places the next time they search the same
  words, and a title they gave up on within three minutes moves down. It's each person's own,
  kept on the server for a year (a search nothing was opened from, for a day) and never sent
  anywhere; anyone can clear theirs on their Account page, and turning it off forgets it all.
  Searches by description return a `search` id, and apps say which result was opened with
  `POST /api/v1/ai/search/{id}/opened`; plays are read from the progress apps already report.
- Admin health warns under System when the download server's SSH server agreed on a key exchange that
  isn't post-quantum (`seedbox_not_post_quantum`), as an OpenSSH older than 9.9 does: downloads
  keep working, but copies recorded on the way could be decrypted later by a quantum computer.
  The warning and the log name the key exchange only, never the download server.
- Styled subtitles for anime episodes that have none (Settings → Outside services, "Styled
  subtitles feed", off until an admin enters an address): on a series' Manage page, "Find styled
  subtitles" per episode or for the whole series fetches only the styled (ASS) subtitles and
  their fonts from an AnimeTosho-style feed, never the video. Nothing runs on a schedule. A track
  is kept only when its release and file are named for the episode and its timing fits the
  video: checked against the episode's own plain subtitles, else the speech the local AI hears,
  moved to fit (up to three pieces for a different intro or cut) and refused when it doesn't fit
  clearly, or no better than chance would. Kept in Melete's data folder, never in the library, listed with the file's subtitles
  as fetched (where from, which release) with its fonts, and removable. Only the series' title
  and the episode's number are searched for. Not yet checked against a live feed.
- Subtitles translated on the server when someone asks (Features → Local AI, off by
  default): anyone who may play a video can ask for one of its text subtitles in another
  language (`POST /api/v1/files/{id}/subtitles/translate`), French, German, Italian, Japanese
  or Spanish into English, and English, German, Italian, Japanese or Spanish into French. It's
  translated line by line in the background with Helicon's OPUS-MT models, one subtitle at a
  time and never while a video is transcoded, kept in the data folder (`subtitles/machine/`),
  never in the library, and listed with the video's subtitles as machine-made, titled
  "Machine-translated". Nothing is translated unless someone asks, and nothing leaves the
  server.
- Each outside service and feature that runs in a container beside Melete (Soulseek, the VPN,
  FlareSolverr, LibreTranslate, trailers, Auto DJ's stem separator, Let's Encrypt certificates)
  says on its settings page how to start it: what to set in `.env`, which compose files to add
  to `COMPOSE_FILE`, and the command to run. The services API gives the same as `turn_on`.

### Changed

- Crates brought up to date: anyhow 1.0.105, bytes 1.12.2, hyper 1.13.0, russh 0.65.4,
  sha2 0.11.3, qrcode 0.15.0 and rqrr 0.11.0 (tests only).
- Torrents in Deluge carrying Melete's label that it no longer follows (a download taken off the
  list but left in Deluge, say) are now removed with their data once seeded: as their indexer
  asks when Melete knows which it came from and its seeding is set, as chosen for trackers of
  unknown type when it knows the indexer but not whether it is public or private, otherwise to
  a share ratio of 1 or two weeks seeding, or the general wait where that asks more. Never one without the
  label, and never within an hour of Deluge adding it or Melete finding it. Torrents in error
  that Melete didn't add are still only listed.
- The seedbox is called the download server wherever it's read: the web UI, settings, messages,
  the API's descriptions and the docs. Setting names (`MELETE_SEEDBOX_*`), the
  `melete seedbox host-key` command, and every API path, field and code (`/api/v1/seedbox/test`,
  `seedbox_not_post_quantum`) stay as they were, so existing setups and apps keep working.
- The last messages that still said "seedbox" say "download server": the service check for SFTP
  (not set up, and a failed test), trying again a download whose files are gone, and the title
  history line for a torrent removed from Deluge with its data kept. History lines and download
  messages stored before say it too.
- An indexer that answers "too many requests" (HTTP 429) is left alone by RSS syncs and
  searches for as long as it asks (`Retry-After`), or 10 minutes, instead of being asked again
  at once. The admin page shows it as a note, and as a problem only when it happens in 3 RSS
  syncs running.
- lindera 7.3, which reads Japanese for romanised lyrics and readings over kanji. Each stretch
  between spaces is now read on its own, as lindera 7 no longer counts a space as a break: in
  "I love you 君が好き", 君 would otherwise read as the name suffix "kun" rather than "kimi".
- serde 1.0.230, as 1.0.229 was yanked.
- Make room weighs who watched a title: several people still using Melete, or one who watched
  it again, keep it longer, and a title only people who've stopped using Melete (nothing
  played and no sign-in for 180 days) watched counts as unwatched, with the reason "Its
  viewers stopped using Melete".
- With the local AI on, Make room never suggests deleting a title that fits the taste of
  someone still using Melete (one the local AI would pick for them); a large copy of it can
  still be swapped or compressed.
- Make room weighs the world's interest in a title: one popular on TMDB now or with many
  votes there, a film of a series someone still using Melete follows, or a series still
  airing is suggested less. TMDB's popularity is kept with each title's details from now on.
- A watch party link that can't let anyone in any more (used up, past its day, taken back, or
  its party over) no longer opens a page saying so: the server answers it with nothing at all.
  Links now name their invite in the address by a lookup that lets no one in
  (`/g/{lookup}#/guest/{secret}`), the secret still only after `#`. Links made before this show
  a blank page once they can't let anyone in.

### Fixed

- An anime episode is searched for by its number from the first episode ("One Piece 1050"), as
  fansub releases name it, by indexers searched by words such as Nyaa, and by every indexer
  under an order with one season of every episode. Nyaa was asked for the series' name alone,
  which only gave its newest releases, so older episodes of a long series were never found.
- A torrent Deluge is still moving to its finished folder is no longer taken as finished, so
  its copy home starts from where its files end up rather than where they were.
- A failed download no longer stays a failure once another download brings in what it was
  for: the same wanted movie, album or song, or every episode of the season it was for,
  finished after the failed one was grabbed, whichever was grabbed first. Downloads marks it
  "Another try got it" with no Search again or Try again, a title's page and the progress list
  leave it out, and admin health doesn't count it. Downloads give the id of the one that
  brought it in (`superseded_by`). A failed upgrade of something already in the library is
  still a failure.
- Search by description reads "nothing over", "not over" and "no longer than" a running time
  as at most, not at least.
- An imported track the tag reader can't open, such as FLAC in an Ogg container under a
  `.flac` name, is still measured: ffprobe gives its length and ffmpeg its loudness, so the
  album's ReplayGain is worked out from every track instead of being left off. When such a
  track can't be tagged, the download's note says what the file really is ("couldn't tag
  16. Song.flac (it's Ogg FLAC, not FLAC)").
- A season split into parts ("Season 3 Part 1", "Season 3 pt2.", "S03 Pt. 2", "S3 Pt2",
  "Season 3 Cour 2") is read as that part of the season, not the whole season. A search for the
  season takes it, and after grabbing a part, the same sync grabs the best release of each other
  part it found. It never grabs the same part twice, or a part beside a pack of the whole
  season: when a pack of the whole season ranks first, it's taken alone. "Parts 1-2", "Part
  1+2" and "Part 1 & 2" are the whole season. A part word that can't be read ("Season 3 Part
  Five") leaves the season unread, so it's never taken for the whole season.
- A part of a season is grabbed for its own episodes: as new when nothing of the season is here
  or only its other parts are on their way, and for the season's missing episodes when files
  of it are on disk, replacing none of them. The same part brought in before is upgraded only
  for the episodes that download brought.
- A part after the first whose files are numbered from 01 (or from no higher than how many
  files it holds) stays behind with a message saying why: those numbers may be the part's own,
  so which of the season's episodes they are can't be told. Files numbered past the season's
  start, or counted from the series' first episode into the season, come home as before.
- A pack named for several seasons with a plus ("S01+02", "S01+S02", "S1+S2+S3", "Season
  1+2") is read as all of them, not as its first season alone. Taken for one season, it brought
  every file into that season's folder, and failed when two seasons each had an episode 01.
- In a pack, a season's folder ("Season 2", "Show S02", "[Group] Show S2 [BD]") says which
  season its files are. "Season 2/Show - 01.mkv" was read as the series' first episode, so
  season 2's episode could come home as season 1's. Each season's folder is read by exact fit:
  numbered from the season's own first episode, or from the series' first, whichever its
  numbers fit; when they fit both as different episodes, or neither, the folder stays behind
  and the download says why. When nothing tells two seasons numbered alike apart, neither
  comes home.
- Uindex searches work again: its search page changed layout in December 2026, and every search
  failed with "no results table". Both its new and old layouts are read. An indexer reply that
  can't be read now says so in its own terms instead of calling it "not Torznab", and a Uindex
  page without results says Cloudflare's check wasn't passed or the site changed its page.

### Security

- lettre 0.11.26, for RUSTSEC-2026-0665 to RUSTSEC-2026-0669 (reading emails outside a
  `FileTransport` folder, quadratic line-ending conversion, predictable MIME boundaries on wasm,
  and header and SMTP command injection through line breaks), and p521 0.14.1 (through russh),
  for RUSTSEC-2026-0662 (private keys could leak through its digest signing). Melete sends
  alerts by SMTP only, with headers of its own, and makes Ed25519 keys only.
- serde_json 1.0.157, for RUSTSEC-2026-0649 (deserializing a `RawValue` from a map skipped JSON
  validation) and RUSTSEC-2026-0650 (parsing a `Value` from untrusted input could overflow the
  stack).

## [0.14.0] - 2026-12-04

### Added

- A household device's WireGuard config, when Melete makes its key pair, comes with a QR code
  to scan from the WireGuard app and a Download config button, as a guest's invite does.
- `GET /api/v1/tunnel/devices` gives `server`, where Melete answers through its own tunnel, so
  an app can turn there when Melete's usual address doesn't answer.

### Changed

- Aoide's sync records name a track `trackId` (and a playlist's source `sourcePlaylistId`).
  Records already stored are renamed once when Melete starts, and records from apps that
  still use the older names are renamed as they arrive. Update the Aoide apps to a version
  that reads `trackId` before updating Melete: older ones don't understand records after
  this.
- A series whose files use seasons TMDB's own order doesn't have now follows, by itself, the
  episode group holding every one of its files' episodes with the fewest seasons and episodes
  beyond them, so a season still airing no longer stops it. When two groups hold them with as
  few, it's still only suggested, and an admin's choice still stands.
- Episode files named in another numbering than the order a series follows ("S02E01" when the
  order has one season of every episode) count as the episodes they are instead of showing as
  "not in this episode order": recognised by the episode title in the name, or by the one
  other numbering all such files fit. Nothing on disk is renamed or moved, and a file that
  can't be told stays as it was.

## [0.13.1] - 2026-12-03

### Changed

- A season pack where a few episodes don't run as long as TMDB says is no longer thrown out
  whole: those episodes (and their subtitles) are set aside, the rest go in the library, and the
  download says which were left out and why. When more than a quarter of its videos don't fit,
  the whole download is held back and blocklisted as before.

### Fixed

- Skip intro and Skip recap in a watch party take everyone there, also when pressed on a new
  episode while it is still loading or counting down, or while a slow conversion is still
  seeking. The party no longer pulls the viewer back to where it was, and the Skip buttons
  show once the player can act on them.
- A video's length is how long its video runs, not its longest track. A subtitle line timed
  minutes past the end no longer makes an episode seem too long for its title, so a good
  download isn't held back and blocklisted for it.

## [0.13.0] - 2026-12-02

### Added

- Try again on a failed torrent download in Downloads (Manage's queues and the downloads page),
  and `POST /api/v1/downloads/{id}/retry`: a torrent that finished on the seedbox and then
  failed to come home is copied home again from there, without downloading it again. A
  download that failed before this release can be tried again too, such as a batch that
  stopped on "two of its files are named …". One whose release is blocklisted (judged not the
  title, or unsuitable) isn't, nor one never finished, or whose files Deluge deleted or no
  longer has.
- A 1 Mbps quality for watch party guests, in their own quality menu and as Auto's lowest step
  for them.
- "Skip filler" on the page of a series with filler marks: each viewer's own switch for that
  series, off until they turn it on. While it's on, Next Up, Play and the player's next episode
  and its countdown go to the next episode that isn't filler. Filler episodes stay listed and
  playable, and a season's episodes are tagged "Filler" or "Mixed" whether the switch is on or
  not, with the filler data's credit beside the switch. The switch is read and set with
  `GET` and `PUT /api/v1/me/skip-filler/series/{id}`.
- "Skip filler" for a watch party: its own switch, off until whoever made the party turns it
  on, shown to everyone in it. While it's on, the party's up next and the next episode its
  host's player offers pass over filler; members' own switches play no part in a party. Set
  with `PUT /api/v1/parties/{id}/skip-filler`; a party's answers carry `skip_filler`.
- Recaps found by listening: while intro detection is on, the stretch before each episode's
  intro and a short one after it (the first few minutes when it has none) are compared with
  the two episodes before it, and clips of them close together are its recap. A chapter
  named as a recap ("Recap", "Previously", "Summary", "Recap - Episode 3" and the like) still
  comes first, and nothing is listened for in that file. Apps get the recap where they get the
  intro and credits, with `source: "audio"` or `"chapter"`; it never overlaps the intro.
- "Recaps" in Your account's playback settings: Off, Manual (a Skip recap button while one
  plays) or Automatic (skipped by itself, once a play), each viewer's own. New users start on
  Manual.
  A recap that runs straight into the intro is one skip: "Skip recap and intro", or, with
  intros skipped by themselves too, one jump to the intro's end, stopping at the intro's start
  when that opening is new to the viewer. Read and set with `GET` and
  `PUT /api/v1/me/playback/recaps`.

### Changed

- A way in that opens only `party` (`MELETE_WAYS_IN`), for watch party guests, serves the
  guests' own page at its address and only the files that page loads; the household's page,
  its scripts and every other route answer a bare 404 there, without naming the way. Anyone
  there without an invite that still works, or a party they're in, sees only "This link
  doesn't work. Ask for a new one." The household's ways are unchanged.
- Through such a way, a watch party guest's page loads only its own scripts rather than the
  household's whole page: none of the music player or of the household's own watch party and
  invite code.
- A guest's invite link that has been used, has run out, or whose party has ended shows only
  "This link doesn't work. Ask for a new one.": the page asks first, with
  `POST /api/v1/party/invite-check`, which answers only whether the link can let someone in.
  A guest already in the party who opens their link again goes back to it.
- Skipping parts by themselves (`auto_skip`) now covers intros and previews; recaps follow the
  new Recaps setting. Existing users keep what they had: whoever had it on has Recaps set to
  Automatic, everyone else Manual.

### Fixed

- A series batch numbered from the first episode across seasons ("Show (0001-1071+Movies+
  Specials)"), taken for one season, brings home that season's episodes alone, as a pack named
  "S01-S05" does, rather than every file into that season's folder. Its films, and anything in
  a specials folder, stay behind; its other monitored seasons with missing episodes are
  brought home from the seedbox in turn afterwards.
- A pack taken for its season that carries an episode twice (a BD and a CR copy in folders of
  their own) brings home the larger copy and the subtitles beside it, rather than failing on
  the clash of their names.
- Watch parties keep what each viewer pressed. A play pressed just after someone else's no
  longer pauses the party, two seeks close together no longer stop it, and a pause followed
  quickly by play (or a seek then play) is no longer lost, leaving one viewer playing alone.
  A player left playing while the party is paused, or paused while it plays, is put back in
  step within two seconds.
- Opening a watch party's video where you had left off in it before no longer moves the party
  to that place, and pressing play in a paused party plays from where it paused.
- A watch party's Skip filler holds for every next episode, not only the first.
- A guest whose connection drops for a while loads the video again by itself once it's back,
  and "This video can't play" goes away once the video plays. A direct stream cut off by the
  network says the connection was lost rather than that the browser can't play it.
- A watch party that ends while a viewer is offline is said once they're back: a guest sees
  that it ended, and a household member's Together panel lets it go.
- A viewer whose connection is too slow for their stream now has Auto lower it while the party
  waits for them. Once one viewer's stalls have held the party three times in two minutes, it
  plays on without waiting for them; their picture says their connection is behind and their
  player catches up by jumping to the party, until it has gone two minutes without stalling.
- Changing a guest's quality or audio, or reloading the page, no longer pauses everyone for a
  countdown when the player is ready again within a few seconds.
- A party stopped at the end of the video says "The end" rather than who paused it, and a
  guest's subtitles menu shows the subtitles still on after a quality change.
- Skip intro (or any seek) while a watch party waits for someone, as it does just after moving
  on to the next episode, plays on from there instead of leaving the party paused for good; a
  pause then still pauses it.
- A host going back before the credits takes back the next episode's countdown, so the others'
  cards don't count down to a next episode that isn't coming.
- A video whose seek never finishes (its player left suspended after the tab was frozen in the
  background) asks again, then loads again, instead of loading for good.
- A watch party no longer pauses for everyone when one viewer's browser pauses their video by
  itself: a muted video in a background tab, or a tab the browser froze.
- A guest's player taken off the page (another invite link opened in the same tab) no longer
  pauses the party as it goes.
- A player loading its video again (after a decode error, a stuck seek, another quality) no
  longer sends the pause a new source makes to the party.
- A page that couldn't load because the connection dropped (the next episode's player, as a
  watch party moved on, say) loads by itself once the connection is back, instead of staying
  on the error; a party's host stuck there had left everyone at the end of the episode.
- Someone seeking to the very end while the next episode counts down no longer stops the
  countdown: the host's player, stopped at the end, counts on and the party moves on.
- Someone pressing Skip credits (or seeking) just as the host's player moves the party on to the
  next episode no longer takes the host back to the episode before, leaving everyone at its end.
- A seek or pause made on an episode just as the party moved on to the next one is no longer
  applied to the next one (which a guest's seek to the end had sent to its end).
- A watch party whose film or episode is replaced by an upgrade, or renamed, while it plays
  goes on with the new file, and what it counts down to next follows too; before, nobody in it
  could pause, and guests' streams stopped. A lasting party keeps its place and what it has
  watched across such a change, as each member's own progress does.
- A household member in a watch party isn't told the title the host's player counts down to
  next when their account can't see it; `up_next` is null for them.
- Opening a lasting party you aren't in answers as for a party that doesn't exist, whatever
  its session plays.
- A position past a week (`position_ms` over 604800000), from a household device or a guest,
  is refused, and a countdown time (`starts_at`) before 0 or past the end of the year 9999 too;
  before, either could leave a party failing every read, and its devices' event streams with
  it.
- A party's or guest's name made only of invisible characters (zero-width spaces, direction
  marks and the like) is refused, as an empty one is.
- A member's play, pause or seek made just as the host moved the party to another file can no
  longer put the old file back: it's refused as made against an old version.

### Security

- Melete's own TLS (its HTTPS and its connections out, to TMDB, indexers, the proxy and the
  certificate authority) offers the hybrid post-quantum key exchange X25519MLKEM768 first
  rather than plain X25519, so traffic recorded now can't be read later by breaking X25519
  alone. Browsers already offered it first, and Melete's HTTPS took their choice; this makes it
  Melete's own first choice too. Certificates are unchanged: post-quantum ones aren't issued
  publicly yet, and a signature only matters while connecting.

## [0.12.0] - 2026-11-30

### Added

- Auto quality, the new default in the player and for watch party guests: the video's quality
  fits how fast it actually arrives. The player measures the start of the file for a moment
  before playing, and each converted segment as it comes, and plays the file as it is when it
  fits with room to spare, else holds it to the highest quality that does. A stall lowers it at
  once to what the connection keeps up with, and says so; it goes back up at the next video.
  The speed is measured rather than guessed from the kind of connection, which most browsers
  don't say. In a watch party each device's quality is its own, so a slow phone lowers its own
  stream rather than holding everyone. A quality chosen by hand stays as chosen, and Original
  is still there. A lower quality is a conversion on the server, so several slow devices on
  Auto use more of its conversions than playing the file as it is.
- Collections that admins put together. A collection made in Melete has a name and holds films
  and series, for a group TMDB doesn't make. A series can join TMDB's collection of films, so a
  series and the films made from it share one collection. Collections list films and series
  together in release order, a series by its first air date. A title's credits list every
  collection it's in (`collections`), so a series' page can link to its collection as a film's
  does. Taking a title out, or deleting a collection, never removes it from the library. The
  API is `/api/v1/collections/made` and `/api/v1/collections/{id}/titles`, for admins; the
  pages and the controls in Manage follow.
- Manage's title page has Collections… for a film or series in the library that's matched. It
  lists the collections the title is in, each with Remove, and adds it to one, or to a new one
  made by name. A film joins collections made in Melete; a series can also join TMDB's
  collection of its films. A collection made in Melete has Rename and Delete… on its page for
  admins; deleting it keeps its films and series in the library.
- A Collections page under Watch, after My List. It shows each collection the library has a film
  from, by name, as a poster card with how many of its films are in the library. The poster is
  the collection's own, else its earliest film's. A card opens the collection's page, as a
  film's "Part of …" link does. Only collections with a film you may see are listed, and the
  count is of those films. `GET /api/v1/collections` lists them; nothing is asked of TMDB.
- Collections' pages show series beside films, in release order, and Collections counts them
  ("3 films and a series"). A collection made in Melete has its own page. A series' page links
  to each collection it's in with "Part of …", as a film's does, and a title in several links
  to each. On a collection's page an admin can remove what was added by hand: anything in one
  made in Melete, and a series in TMDB's. The title stays in the library.
- Filler marks for long anime, from FillerLists' open dataset shipped with Melete: a season's
  episodes say whether each is filler, mixed, anime canon or canon, and a series says where
  the marks come from with their credit. 19 shows so far, among them One Piece, Naruto,
  Bleach and Dragon Ball Z. Nothing is fetched while Melete runs; a newer copy comes with a
  release. A mark is used only when its air date agrees with TMDB's, so a series TMDB numbers
  differently gets none.
- The tunnel page shows, for each peer, how many of the packets Melete sent it had to be sent
  again because they were lost on the way, and any of its own Melete dropped for being behind.
  A few in a hundred sent again means a link, mostly the device's own Wi-Fi or mobile, that
  slows everything through the tunnel down. The tunnel's peer list in the API has them too.

### Changed

- A watch party's page shows what it watched as pictures. Up next and Watched together are rows
  of landscape tiles like Home's: the episode's still, else the backdrop or poster, with the
  episode's code and how far in the party got, and "Next" or "Watched" under each. A tile opens
  the title's page, and "Watch this" stays under it for whoever made the party. The Watch
  parties list shows the poster of where each party picks up beside its name. Up next now shows
  whenever there's something to pick up, not only when there's more than one.

### Fixed

- HTTPS set up before Certificates is on (`MELETE_TLS_BIND` with no certificate files, as
  `compose.tls-acme.yaml` sets it) no longer stops Melete starting. HTTPS starts with a
  stand-in certificate no browser trusts, says so in the log, and takes up the one
  Certificates gets with no restart. That's the order the TLS-ALPN challenge needs, as it
  can't be saved until HTTPS is set. One certificate file without the other is still refused.
- Files named from the first episode now follow the episode order a series follows, so a long
  series switched to a one-season episode group no longer shows most of its files outside that
  season. That covers names that also give a season and episode in another order ("Show -
  S06E05 - 120 - Title"), and names whose episode is numbered from the first in seasons split
  another way ("Show - S21E481"): one that's no episode of the order, in a season whose names
  carry on from the earlier seasons', is counted by its episode number, under TMDB's own order
  too. The episode order picker's "holds N of the files' episodes" counts those files as a
  switch would number them. On Manage, a season the chosen order doesn't have says its files
  are on disk but not in this episode order, rather than looking complete.
- Searches for upgrades search a season first when two or more of its episodes are below their
  profile's cutoff, so a season pack can upgrade them in one download. Each copy in the pack is
  judged against the file it would replace, as packs already are in searches for what's missing:
  a file as good is kept, and what's missing from the season comes too. The episodes the pack
  doesn't take are then searched for one by one, as before.
- A batch of episodes numbered from the first with no brackets and no spaces around its dash,
  as in "[Group] Show 001-574 [1080p]", is read as that range of episodes rather than as part of
  the show's name.
- Melete's own tunnel is much faster over Wi-Fi and mobile data. It sent each answer as fast
  as it could, all at once, and a link that dropped part of it held that answer for a second or
  more each time until it was sent again. It now slows down when packets are lost, as the
  devices' own TCP does.
- A device opening several connections at once through Melete's own tunnel, as an app's page
  of covers does, no longer has some of them refused. Melete kept four ready for new
  connections and made more only once it had read every packet waiting, so the fifth and later
  of a burst were turned away and their requests failed.
- Melete's own tunnel no longer drops its own packets when it sends faster than WireGuard
  encrypts them, as several downloads at once can. It dropped what didn't fit in the queue,
  and each connection that lost a packet that way waited a second or more to send it again;
  it now holds them until there's room.

## [0.11.2] - 2026-11-29

### Fixed

- Full screen keeps a 4:3 picture whole, with black bars at the sides, rather than drawing it
  taller than a 16:9 screen and cutting off its top and bottom.
- The player keeps its volume and mute from one video to the next, on each device, so the next
  episode plays as loud as the last. It's kept in the browser only and never shared, so in a
  watch party everyone's sound stays their own.
- Pressing play in a paused watch party no longer pauses it again a second later. The player
  now follows the server's answer to its own change, counting down "Starting in 3" with
  everyone, and the pause that waits for the start isn't sent as the viewer's own. This
  happened on the household's player and could on a guest's.

### Security

- curve25519-dalek, used by the SSH library for SFTP, is upgraded to 5.1.0 for RUSTSEC-2026-0620
  (an arithmetic bug in its AVX-512 backend). Melete's builds didn't use that backend. The
  older copy the WireGuard library uses has no fixed release and isn't affected as Melete
  builds it, so the audit ignores the advisory for it until that library moves on.

## [0.11.1] - 2026-11-29

### Added

- Watch parties that last, in the API: `GET` and `POST /api/v1/parties`, and `GET`, `PATCH` and
  `DELETE /api/v1/parties/{id}`. A party has a name, who made it, who's been in it, and its own
  history and "next up", kept apart from each member's. Only who made it renames or deletes it.
- A watch party's invite link can let in up to five people: `people` when making it
  (`POST /api/v1/watch-parties/{id}/invites`). The party lists its links, and each guest says
  which link they came in by.
- Opening a lasting watch party starts a session where its own history picks up:
  `POST /api/v1/parties/{id}/session` (only who made it), `POST .../session/join` for those in
  it, and `DELETE .../session` to close it. What its members watch in the session moves the
  party's history on as well as their own; watching alone moves only their own. A party's
  answer says whether it's open, and a watch party says which party it's a session of.

### Changed

- The player's Together panel opens one of your watch parties on what plays, and links to the
  party's page; starting a party and joining by code are on Watch parties. Guest links can let
  in up to five people, and the panel shows who came in by which link.
- A guest joining a watch party is offered the name they gave last time in that browser.
- Watch together under Watch is now Watch parties: the parties you're in, each with where it
  picks up and whether it's open, making a party, and joining a watch party by its code. Each
  party has a page of its own with its "next up" and what it watched together, and buttons to
  open, join, close, rename or delete it.

### Fixed

- A batch whose brackets list extras after its episodes ("Show Complete (001-220 + Movies)",
  "[01~26 + OVA]") is read as that batch, and a "Complete" or "Batch" ending a pack's title is
  left out of the title, so such a pack is judged as the show's rather than turned down as
  another title.

## [0.11.0] - 2026-11-28

### Added

- Certificates under Outside services: Melete gets the certificate for its own HTTPS from
  Let's Encrypt and renews it, off by default. The DNS challenge through deSEC gets a wildcard
  (`*.example.org` with the bare name), so Certificate Transparency logs list no other name.
  The staging server is used until switched off; the account's key is kept sealed, and its URI
  is shown with CAA records that let only it have certificates issued. Renewing follows Let's
  Encrypt's renewal information, else two-thirds through the certificate's life, with retries;
  a renewal that fails alerts admins, saying when the certificate runs out. Getting one now is
  refused for a while after each request, so the CA's limits stay clear.
  `compose.tls-acme.yaml` serves it (docs/REMOTE-ACCESS.md, section 8).
- Certificates can prove the name by the TLS-ALPN challenge instead of DNS: Melete's own HTTPS
  answers Let's Encrypt's `acme-tls/1` connection through the passthrough (after its PROXY
  header), with a certificate made for the check and only while an order waits. No DNS token
  on the server; the certificate is then for the exact name, which CT logs list.
- `melete import aoide --jellyfin <address>` fetches each playlist's chosen Jellyfin artwork
  from the old server while it still runs, and keeps it as the playlist's own image. The API key
  is read from `--jellyfin-key-file <path>` or `MELETE_IMPORT_JELLYFIN_KEY`, never the command
  line. Artwork that can't be had stays cleared, counted in the report by reason. Without
  `--jellyfin`, nothing is fetched and the artwork is cleared as before.
- Conversions can be asked for as AV1 (`video_codec` `av1`): av1_nvenc on the GPU, SVT-AV1 on
  the CPU, in fragmented MP4 segments, keeping HDR10 and HLG in 10 bits with their colours and
  mastering data, as HEVC conversions do.
- A video conversion that runs slower than 1.3 times real time once it has worked for 30
  seconds steps down to the next smaller picture and its bit rate, from its next segment, for
  the rest of the session, and the log says so. Only H.264 conversions step down; others are
  only logged.
- FlareSolverr can be marked as already behind the VPN (Outside services → FlareSolverr →
  Already behind the VPN, `MELETE_FLARESOLVERR_BEHIND_VPN`, off by default), as one sharing
  the VPN container's network is: an indexer set to go through the proxy can then use it, and
  it's handed no proxy.
- Each of Melete's images checks at start which compose service it runs as (`MELETE_SERVICE`,
  set by each compose file), and an image put on another service's variable stops at once with
  a message naming the variable to check, such as "this is the trailer downloader's image, but
  it's running as Melete: check MELETE_IMAGE", instead of crash-looping on an error that
  doesn't point at the cause.
- Replace the whole series: a pack a season's search found that holds every season (the
  complete series, or a batch numbering every episode) can replace every episode file of the
  series' monitored seasons, whatever the profile says. Search and choose shows what it would
  bring home and replace, with the pack's size and the room left, and nothing is grabbed until
  it's confirmed. Files holding several episodes, or outside the series' own folder, stay.
- Watch party guests get what a household player has for the seek bar: the party's file now
  comes with its intro, credits, recap and preview, its chapters, and whether it has seek-bar
  previews (`GET /api/v1/party/file`), and the previews themselves come from
  `GET /api/v1/party/trickplay`, with each sheet from the guest's own stream link. Nothing is
  ever new to a guest, so no player skips an intro for them by itself.
- A watch party says what last changed and who did it (`last_change`: play, pause, a jump or
  the next file, by whom and when), and each wait says when it began, when the party stops
  waiting, and whether it's for you (`waits`), so the player can say "Paused by …" or
  "Waiting for … to catch up". A guest is told a household member by first name.
- A watch party can say what it plays next and when: the host's player sets it as it counts
  down to the next episode (`PUT /api/v1/watch-parties/{id}/up-next`), and everyone's player,
  guests' too, sees the same `up_next`. Only the host sets it; it's cleared when the party
  moves on.
- A guest's event stream says why it ends before it does: a `watch_party_over` event with the
  reason (`ended`, `sent_away` or `left`), then `null` as before.
- Admin health notes under System, and Melete warns at startup, when a way in that takes in a
  trusted proxy's address opens any of video, music, requests or admin
  (`proxy_way_opens_household`): everyone the proxy passes on, from anywhere, comes in by that
  way. The remote-access guide says so, and how to confine the tunnel from the VPS with
  firewall rules on the media server, and why an outside ACME client may need a longer wait for
  a DNS challenge.
- A Features page under System, beside Outside services, for Melete's own features that send
  nothing outside the server: library scans, Make room, intros and credits, seek-bar previews,
  offline copies and Auto DJ. It's laid out like Outside services, and the palette opens it.
- The palette opens each outside service's and feature's own page by its name.
- A tunnel invite's WireGuard config can be shown as a QR code (Show QR code, under the config),
  for a phone's WireGuard app to scan. The server draws it as SVG, so nothing is sent anywhere
  to make it; it holds the guest's key like the config, and is shown only when asked.
- Invite through the tunnel, in the player's Together panel while Melete's own tunnel is on:
  one guest outside the household gets a WireGuard config of their own (to download or copy)
  and the link to open once it's on, with the three steps to send them. It stays shown while
  the panel follows the party, until Done.
- `compose.tls.yaml`, for HTTPS served by Melete itself with a certificate from a folder of
  your own (`MELETE_TLS_PORT`, `MELETE_TLS_CERT_DIR`, `MELETE_TLS_PROXY_PROTOCOL`): before,
  HTTPS needed a compose file of your own. The remote access guide has a new section on a VPS
  passing HTTPS through to Melete, unread, with the PROXY protocol saying who each client is.
- Search finds My devices and Alerts, and the Tunnel page's empty state leads to My devices.
- On a phone, the side's main sections are in a bar at the foot of the screen, within thumb
  reach, with More for the rest; over a title's art, the header floats on it.

### Changed

- A season search also asks every indexer for "Title complete", and for an anime "Title
  batch", as packs are named without the season's number. The results are joined with the
  season search's own, each judged once.
- A season search keeps a complete-series pack and a batch numbered from the first episode
  across seasons ("Title 001-220") when it holds the season searched for: the complete series
  is every season TMDB lists, and a batch is each season it numbers whole. Grabbed, it's
  brought home one season at a time, as a pack of several seasons is.
- Bringing a series pack home leaves its films behind ("Complete Series + Movies"), whatever
  numbers their names carry, unless the series' own name has "movie" or "film" in it.
- A conversion held to a bitrate (a way in's limit, a watch party's cap for guests, a guest's or
  a player's chosen quality) is made smaller to suit it: up to 4 Mbit/s 720p, up to 10 Mbit/s
  1080p, up to 20 Mbit/s 1440p. Above that H.264 stays at 1440p and HEVC keeps the source's
  size. A 4K source held to an 8 Mbit/s way now comes as 1080p rather than 4K at a bitrate too
  low for it.
- HDR is tone mapped after the picture is scaled down, on the GPU and the CPU alike, so tone
  mapping works on the smaller picture.
- While a conversion runs for someone watching, seek-bar previews, intro and credits detection
  and trailers' sound levelling wait before starting their next file, as Make room's
  compressing already did.
- Each video conversion says in the log when it starts (why, from what to what, on the GPU or
  the CPU) and when it stops (how quickly it went against real time, and why it stopped).
- When Melete starts, it looks at each library's title folders' times (not a full scan) once
  the first library check is in, and scans the folders changed while it was down: on their
  own, or the library whole when a title folder is new at the top or a music library changed.
  A library that isn't responding, or was never scanned, is left alone, and nothing is marked
  missing by the look itself.
- Writes to the database wait their turn for up to 5 seconds instead of failing at once with
  "database is locked" when another write is under way. A scan whose record still finds the
  database busy is tried again twice before giving up.
- An indexer that needs FlareSolverr but can't use it through the proxy (a proxy with a
  login, an HTTPS proxy, an older FlareSolverr) now says what to do: turn the proxy off for
  it, or mark FlareSolverr as behind the VPN.
- A season pack is taken when it holds copies better than the files on disk, even with no
  episode missing, and a pack of several seasons is taken so for every season it holds: each
  monitored season's missing episodes and better copies come home from the one download. Each
  replaced file goes to the trash only once the whole pack is in and its successor is in place.
- Search on a title's page takes a season's search as a sync does: a season's own pack before
  one of several as good, for what's missing or better in it.
- The viewers of one watch party whose conversions come out the same (the file, its audio, the
  picture's size and bitrate) share one conversion, each through their own link, so a party of
  two on a 4K HDR file runs one encode instead of two. It ends once the last of them stops
  asking for it. A guest held to a lower cap still gets a conversion of their own.
- Watch party guests see household members by first name: who is in the party, and "Paused
  by Alex" or "Waiting for Alex to catch up" where they were told "someone from the
  household". A first name is the username's first word, capitalised; guests still never see
  a whole username.
- A paused or held watch party that plays again counts down "Starting in 3" on everyone's
  picture and starts together 3 seconds later, so nobody misses the first moments. Moving on
  to another file or jumping while it plays still starts at once.
- Watch parties keep players in step by speed rather than by seeking: drift under 0.1 s is
  left, up to 4 s a player plays slightly faster or slower until it's back, and only past 4 s
  does it seek, at most once in 10 s, never while it's buffering, and forward by what its last
  such seek took to play again. A player plays faster only with a few seconds buffered ahead.
- A play or pause in a party is sent at the party's place, not the player's own, so someone
  behind pausing no longer pulls everyone back; a seek the viewer made is still sent as theirs.
- The household player's playback report notes each change in how it keeps in step: drift,
  what it did (none, speed or seek), the party's place and whether it was buffering.
- The server log says when a watch party starts, ends, and is joined or left, and when a guest
  joins, leaves or is sent away, by id alone.
- The web player, and a watch party's guests, ask for an HEVC or AV1 conversion where it gains
  something and the browser decodes it in hardware: an HDR10 or HLG file on an HDR display
  keeps its HDR in 10 bits, and a picture above 1440 lines keeps its size under a bitrate limit.
  AV1 comes before HEVC; everything else stays H.264. A conversion that fails to play in HEVC or
  AV1 is asked for again in H.264, once. The playback report says which codec was asked for and
  why. Playing a file as it is, or with its video copied, is decided as before.
- Watch party guests get the household's player: Melete's own controls instead of the
  browser's, the same Subtitles and audio, Settings and Watch together menus, the same
  messages on the picture, and the seek bar's chapters, credits and previews. A guest is told
  why the party ended for them: it ended, they were sent away, or they left.
- In a watch party, the picture says who paused it, who jumped or moved it on to the next
  episode, and counts down how long the party waits for someone (or for you) before playing
  on.
- The Watch together menu lists each person as a row with what they are (host, you, guest,
  catching up).
- The next episode's card shows its still, with Play now and Watch credits. In a watch party
  only the host starts the next episode, for everyone; the others see the host's countdown
  and no longer go on alone.
- The video player fills the screen: Back, the title and the episode sit on the picture, and
  all the controls fade together after 3 seconds. The control bar has Next episode, one
  Subtitles and audio menu, Settings (with the keyboard's shortcuts) and Watch together;
  menus open as a panel down the picture's right side, or as a sheet on a phone, where the
  menus' buttons sit under the picture with their names. The status line, the Previous and
  Next links and the shortcuts list under the player are gone.
- The video player says on the picture why it's black or still: the video being got ready, a
  slow connection (with a way to a lower quality), a video that can't play (with Try again),
  the browser waiting for a press of Play, a watch party waiting for someone (or for you), and
  the party ending.
- In a watch party, Skip intro (and recap, credits and preview) reads "for everyone", and
  nothing is skipped without a press. Guests get the same Skip buttons.
- Release notes give every image (Melete, the stem separator, the trailer downloader) as a line
  ready to paste into `.env`, with its full digest under the variable its compose file reads:
  `MELETE_IMAGE=ghcr.io/…:<version>@sha256:…`, `MELETE_STEMS_IMAGE=…`, `MELETE_TRAILERS_IMAGE=…`.
- Outside services opens on a short list: how many are on, then each service's name, what
  it's for and its state (On, Off, Locked by .env, or what it needs, such as an address),
  grouped by what they're for: Metadata, Lyrics, Downloading, Sign-in, Alerts, Watch parties
  and AI. Each opens a page of its own with its settings, Save and Test, the features that
  use it, and what leaves the server folded under its name. Links about one service, such as
  System status' TMDB findings and the Indexers page's proxy note, open its page.
- The services API answer gives each service's group, the page it's set up on and a few words
  on what it's for, and comes group by group.
- The background work that asks MusicBrainz waits a few minutes after the server starts, each
  task its own time (music matching 2 minutes in, playlist imports 3, followed artists 4,
  library artists' portraits 6), and a portraits run spreads its lookups 15 seconds apart,
  rather than everything asking at once while the server came up and being told to wait.
- Empty the trash now runs in the background: the trash page shows how many files are deleted,
  how many were left and how much space is freed while it runs, and stays usable meanwhile.
  `POST /api/v1/trash/empty` starts it and `GET /api/v1/trash/emptying` says how far it has got;
  `DELETE /api/v1/trash` still empties it and answers when done.
- Each file deleted from the trash, now or after its 30 days, is logged with its path in its
  library, its size, how long the delete took and how it went.
- Buttons in the web UI come in levels: the one main action is filled with the accent,
  secondary actions have a tonal fill instead of an outline, and tertiary actions are words with
  an icon in front. All buttons are pill-shaped.
- A title's page: Play is always the accent colour (the title's own colour stays in the page's
  fade), with the time left or the length after its verb in lighter type. From the start is a
  secondary button; Mark watched, My List, Play trailer, Extras, Cast and crew and the
  collection are tertiary.
- A series' episodes: the season is chosen from a select, with how many episodes it has and how
  many are watched beside it. Each episode shows how far through it is as a bar on its still,
  its number before its name, and Mark watched as a round toggle at the end of its row; the
  episode partway through sits on a fill.
- Forms in the web UI are drawn in Melete's own style: fields are 44 px with rounded corners,
  selects look like secondary buttons with a chevron, switches are larger, and the theme under
  Your account is a segmented pill. Uploading a picture or a playlist file is a button with an
  upload icon instead of the browser's "Choose File / No file chosen".
- Headings and the wordmark in the web UI are set in Bricolage Grotesque (OFL-1.1), one
  variable font file served by Melete itself, so nothing is fetched from anywhere else; its
  licence is on the Licences page. Body text stays in the system's font.
- Manage's Needs attention is a card per finding, a failure on a red tint with its button
  filled red. A finding about many titles (movies at a made-up frame rate, anime without
  styled subtitles) is one card with a count, and the titles under it by name, six at most,
  rather than one line per title.
- Lists and tables across Manage and the settings pages are rows on a sunk surface, a little
  apart, instead of rows divided by lines.
- One header for Watch, Listen and Manage: the side switch with the current side filled in the
  text's colour, the side's sections as plain links, and Search and the account as round
  buttons. Manage's services show their problems or what's waiting as a count.
- Listen's sidebar lists only what's under its sections (Yours, Pinned, Collections and
  Playlists), no longer the sections the header already lists.
- The web UI tells its surfaces apart by their fill instead of 1 px lines: cards, chips, badges,
  the header, the side switch, menus, the sidebar and the music bar have no outlines. Inputs
  keep theirs, as do the lines that mean something (under tabs, between groups in a menu).
- A chosen chip, tab or view (Posters or Table) is filled with the text's colour, as the side
  switch's current side will be.
- Watch's tiles let the art carry them: one line under each (the title, then the time left or
  its badge), the episode's code and how far through drawn on the art, and Go to series over
  the art's corner on hover, keyboard focus or a long press instead of a link under every
  tile. Tiles no longer lift on hover; the focus ring goes round the art.
- A series partway through shows once on Watch's home: in Continue watching, not again in Next
  up with another episode.
- Album cards show their name and artist only, and their Play, heart and More over the cover
  on hover, keyboard focus or a long press, rather than on every card at once; a liked album's
  heart stays.
- Titles, albums, playlists and pins without a picture get art drawn from their name (its
  initials on a colour of its own) instead of a blank square.
- Type in the web UI has steps with jobs: a title's name over its art at 52 px, page headings
  at 40 px, sections at 20 px, card headings at 18 px, with metadata at 13 to 14 px. The
  wordmark is a drawn mark, two arches in the accent, beside the name, in the header and on
  the sign-in page.

### Fixed

- AI features with a model that can't turn its thinking off: the second try leaves more room
  for the answer and keeps the thinking out of it, and every answer logs which model
  OpenRouter used and why it stopped, so empty picks can be traced.
- `melete import aoide` finds more tracks: a track credited to several artists is found by any
  of them (the parts of its artist tags, the artists Melete credits it to, and each artist a
  record's key names), and a record whose album fits none of the artist's tracks of that title
  is matched to one on another album, a tie broken by the album's name and then by the exact
  length. What's still tied is listed, as before.
- A watch party guest plays a file within the party's cap as it is, or with only its container
  and audio converted, as a household player does, instead of always having it converted.
- A guest's copied video in a party with a cap no longer loses its playlist link at once.
- A copied stream started partway through a file (after a seek, or joining a watch party late)
  no longer starts its first segment with a fraction of a second of picture and no sound, which
  players stalled at.
- Swapping arrived songs into playlists read every library track once for each song request
  still pending in a playlist; it now looks up each request's downloads directly. On a
  test database with tens of thousands of tracks and a few hundred pending requests, that
  went from seconds to milliseconds.
- The first scan after a start waits for the first library check, so a library is known to
  answer before anything scans it.
- `melete --help` (or `-h`, or `help`) prints the usage plainly and exits 0, instead of after
  `Error:` with a failure; it opens nothing, not even the database.
- In a watch party, the player's Speed setting is held at Normal and can't be changed, with a
  note saying why. The party keeps everyone in step by nudging the speed itself, so any other
  speed was undone within a second without a word. Leaving the party gives the setting back.
- A seek a player made to keep in step that took longer than a moment to finish was sent to
  the party as the viewer's own, moving everyone to that player's place, or leaving a party
  that waited for someone paused for good. A player stepping over a gap in its stream no
  longer moves the party either.
- A party no longer pauses for a player whose stall comes from its own catch-up seek.
- The player a party waited for is no longer moved on to the party's place when it's ready,
  which made it load afresh and the party wait for it again; it plays on from where it is and
  catches up by speed.
- A guest who leaves no longer has their player's pause sent as they go, which could replace
  "You left the watch party" with the party-ended message.
- `MELETE_PARTY_URL` set in `.env` now reaches Melete: `compose.yaml` passes it on, as it does
  the other settings, instead of it needing a local override.
- The next episode's countdown in a watch party stops while the party is paused and goes on
  as it plays again, for everyone, where the others' count ran on to nothing.
- The Movies, Shows and Anime pages show one heading when they have no hero, not the page's
  name and "All movies" one above the other.
- The Tasks page no longer says library scans are off before their first run since the server
  started: they show "Scheduled, next run in …" (or that they haven't run yet, when no library
  was ever scanned and they wait to be asked), as do other tasks waiting for a first run.
- A movie or series TMDB no longer has is asked about once a day, not at every run, so "TMDB no
  longer has this series" is logged once a day rather than every hour. Its cached details are
  still shown, and it's listed under Needs a match (status `gone` in
  `GET /api/v1/metadata/unmatched`, and in the titles-to-match note on the health page) until
  TMDB has it again or it's matched to another entry.
- The player's Together button, where a watch party is started, shows its icon (two people);
  it was an empty square.
- A delete from the trash, a move into it (an upgrade's old file, a wrong file, a removed
  title, a compressed file's original) or a move back out that doesn't finish within its time
  limit no longer holds up the page, the next file or the background work after it. Its
  library counts as not responding, the files after it in that library are left at once, and
  what was done is recorded once the share answers.
- Probing and measuring a file, and reading a compressed copy's size, no longer wait without
  end on a library that stopped answering.
- The Tunnel page no longer says a device that connected "Never connected" once it goes quiet.
  WireGuard forgets a quiet peer's session after a few minutes, and with it its last
  handshake; Melete now remembers the last one it saw (or the peer's last request, which came
  over one), and says "Never connected" only for a peer that has exchanged nothing at all.
- Text boxes (a device's WireGuard config) look like the other fields, on dark backgrounds too.
- With the library folders watched, a file edited in place (tags written over by an editor
  that keeps the file open, an edit over a network share whose server doesn't close the file
  at once, or only its times changed) asks for a scan as a new file does, rather than waiting
  for the next scheduled scan. A file still being copied in waits for its copy to finish, as
  before.
- The web UI's header stays on one row at laptop widths: Search shows as its magnifier and the
  account as its picture below 1440 px, each with its name as a tooltip. When a side's entries
  still don't fit, they all move to a row of their own under the header, which scrolls sideways
  on a phone instead of breaking onto two rows.
- The hero's step controls on Watch's home stay on one row on a phone: the dots narrow to fit
  instead of pushing Previous, Next and Pause onto rows of their own.

### Security

- A household device on Melete's own tunnel reaches no more than the way in it was added
  through opens. Before, someone signed in through a way that opens only watch parties (a VPS
  for guests, say) could add a device reaching the library, then reach it through the tunnel.
- A request the ways in refuse is logged without the secret in its path: a stream link's `mls_`
  token (and any other of Melete's tokens) shows as `[redacted]`, as in diagnostics reports.
- A way in that opens only watch parties (`party` in `MELETE_WAYS_IN`) no longer opens
  signing in, one's own account, live updates or the health check: guests never sign in, so
  through such a way strangers see only the web page and a join that needs a valid invite.
  Ways that open any of video, music, requests or admin still open signing in, as before.

## [0.10.0] - 2026-11-27

### Added

- A watch party guest chooses their own quality (as good as the party allows, 8, 4 or 2 Mbps),
  so one friend on a slow connection doesn't decide it for everyone; it's kept in their browser
  for next time, and held under the party's cap.
- Open as a guest, in the player's Together panel: an invite of its own opened in a new tab,
  to see the party as a guest does.
- HTTPS served by Melete itself, beside plain HTTP: `MELETE_TLS_BIND` (e.g. `0.0.0.0:8443`),
  with a certificate chain and key from PEM files (`MELETE_TLS_CERT`, `MELETE_TLS_KEY`), read
  again within 10 minutes of being renewed, no restart needed. A proxy in front (a VPS) can pass
  connections through as they are, unable to read them, and say who each client is with the
  PROXY protocol (`MELETE_TLS_PROXY_PROTOCOL=on`), believed only from `MELETE_TRUSTED_PROXIES`.
  For example, nginx on the VPS:
      stream {
          server {
              listen 443;
              proxy_pass 10.20.0.2:8443;   # Melete over the tunnel home
              proxy_protocol on;
          }
      }
- Alerts for admins when a library stops responding and when it answers again, by webhook,
  by email, or both, set up under Outside services ("Alerts by webhook", "Alerts by email",
  each with a Test that sends a test alert). The webhook takes an ntfy topic as plain text
  with a title, or JSON for Gotify, Discord or Home Assistant (`MELETE_ALERT_WEBHOOK_URL`,
  `MELETE_ALERT_WEBHOOK_FORMAT`). Email goes through a mail server of your choosing, always
  encrypted (`MELETE_SMTP_HOST`, `MELETE_SMTP_PORT`, `MELETE_SMTP_SECURITY`,
  `MELETE_SMTP_USERNAME`, `MELETE_SMTP_PASSWORD`, `MELETE_ALERT_EMAIL_FROM`,
  `MELETE_ALERT_EMAIL_TO`). Both are off until set.
- Each library's folder is read every minute, on a thread of its own and with a 15-second
  limit. A library whose folder doesn't answer in time, can't be read or is empty (an
  unmounted share looks empty) is marked as not responding until it answers again: System
  shows it as a problem (`library_unreachable`), scans leave it alone, and playing one of its
  files says "the movies library isn't responding" (503) instead of waiting. A restart keeps
  what was known until the next read.
- A quality profile can need subtitles in a language (Needs subtitles in, `subtitles_language`):
  unless a download's audio is in that language, each video must have subtitles in it, inside
  the file or beside it. A raw (no subtitles), or one with subtitles in other languages only, or
  only signs and songs, is set aside at import, blocklisted and searched again. Anime profiles
  start with English, existing ones included; others ask nothing.
- New openings and endings play the first time. Each intro and credits found by listening is
  recognised as one of the series' openings or endings, in any season, so a new season's new
  opening, or one that changes partway through a season, is told apart from one heard before.
  With automatic skipping on, the player leaves an opening you haven't heard yet alone, with
  its Skip button, and skips it by itself from the next time once it has played through.
  Segments carry `new`, and `PUT /api/v1/files/{id}/segments/seen` says one played through.
- Guests' web page: an invite link opens it with no sign-in. The guest gives a name (the link's
  secret leaves the address bar at once), and a small player follows the party, with their own
  audio and subtitle choices; the party waits for them while they load. They see who's in and
  can leave. The file plays as it is when there's no guest cap and its own audio is chosen;
  otherwise as a conversion, held to the cap.
- In the player's Together panel: Invite a guest, which makes a link to copy and send, and the
  party's guests, each with Send away.
- Outside services, Watch party guests: the address guests reach Melete at
  (`MELETE_PARTY_URL`), which invite links begin with; without it a link begins with the page's
  own address.
- Watch party guests with no account: anyone in a party makes an invite link
  (`POST /api/v1/watch-parties/{id}/invites`) that lets one guest in once, within a day. The
  guest gives a name and gets a pass for that party alone (`/api/v1/party`): they follow it,
  play, pause and seek, get their own stream or conversion of what plays with its subtitles,
  and leave; they see the title, the other guests and how many from the household are
  watching, never an account's name. Their pass and links end with the party, when they leave,
  or when anyone in it sends them away. A party's guest cap holds their streams. A way in may
  open `party` alone (`MELETE_WAYS_IN`), so guests reach their party through it and nothing of
  the household.
- A watch party waits for everyone: a player loading or buffering says so, and a playing party
  pauses where it is for everyone ("Waiting for Sam…"), playing on together once everyone's
  ready. A wait that lasts 30 seconds is let go, so one slow connection can't hold the room;
  that player catches up when it can. Playing or pausing by hand ends any waiting. Guests are
  told only that someone from the household is loading, never who.
- Scan and search, for each movie or series library under Settings, Libraries: the library is
  scanned (its new files matched and probed), then, as ticked, its missing films or episodes
  are searched for, then upgrades of its files below their profile's cutoff, then the
  subtitles its files lack are fetched in the languages set for imports. Each search step is a
  Search all missing run for that library's titles alone, paced and followed the same way
  (`POST`/`GET /api/v1/libraries/{name}/scan-and-search`; a missing search's `library_id`
  says which library it was for).
- Household devices on Melete's own WireGuard tunnel: each user adds their own (`POST
  /api/v1/tunnel/devices`, at most 10), lists them (`GET`) and removes them (`DELETE
  /api/v1/tunnel/devices/{id}`, an admin anyone's), and a "My devices" section on the account
  page does the same. A device is kept across restarts with the same address, and reaches
  signing in, its user's own account and the web page, plus the parts it's given (video,
  music, requests, admin), as its own user alone. An app sends only its public key; without
  one, Melete makes the pair and shows the config once. The preshared key is Melete's, kept
  sealed and shown once. Removing a device, or deleting its user, cuts it off at once. See
  docs/REMOTE-ACCESS.md.
- A Tunnel page for admins under Manage → System: every peer on Melete's own WireGuard tunnel
  now, household devices and watch party guests, with whose it is, whether it's connected, its
  last handshake, data in and out, open connections, what it's doing (watching, listening, in
  a party, downloading or browsing) and, only while it's connected, the outside address it
  connects from. It updates every few seconds while open, and Remove cuts a peer off at once.
  The same is in the API (`GET /api/v1/tunnel/peers`, `DELETE /api/v1/tunnel/peers/{address}`,
  admins only).
- Melete's own WireGuard tunnel, off unless `MELETE_TUNNEL_PORT` is set: Melete answers
  WireGuard itself, in userspace, on one UDP port, with no TUN device or extra container
  privileges, and serves only its own API through it. A device in a watch party can make an
  invite that comes with a one-off WireGuard config for the guest (`POST
  /api/v1/watch-parties/{id}/tunnel-invites`, five unused at most per person and party);
  through it the guest reaches their party's routes and the web page, nothing else, through
  their own invite and pass alone, and the peer ends with the invite unused, or with the
  guest's pass. A tunnel connection on which nothing moves for a minute is closed, as is one
  not made within 10 seconds or not closed within a minute of being answered, and one peer
  holds at most 8 connections however far each has got. `MELETE_TUNNEL_ENDPOINT` says where
  guests reach the port, and `MELETE_TUNNEL_NET` the range inside the tunnel (`10.73.0.0/24`
  by default). See docs/REMOTE-ACCESS.md.
- Watch together: a watch party plays one film or episode in step on every device in it. Start
  one from the player's Together button; others join with its six-letter code (under Watch
  together, or the same button). Anyone in it plays, pauses and seeks, and every player follows
  within moments; the host alone moves it to another file, so opening the next episode takes
  everyone there. Each device plays its own stream with its own audio and subtitles, so one can
  watch dubbed and another subtitled. A party plays only what each account may watch, and
  whoever starts it may hold guests' quality to a cap (`/api/v1/watch-parties`, the event
  stream's `watch_party`).

### Changed

- A copy home into a library that isn't responding isn't started: the download waits, says
  "waiting: the movies library isn't responding", and is looked at again each minute without
  using up its tries. A copy already running stops and waits the same way once its library
  stops responding, or once a write into it takes over a minute.
- A copy that copies nothing for 10 minutes is marked as stalled ("stalled: nothing was
  copied for 10 minutes") and starts again on its own, from where it stopped.
- Copies home from the seedbox keep up to 32 MiB in flight instead of 2 MiB: one copy moves
  about ten times as much per round trip, so a far seedbox that held copies to a few MB/s
  no longer does.
- Watch parties keep in step more closely. Each player sets its clock by the server's,
  NTP-style (the answer with the shortest round trip among the latest few), checks itself
  every second rather than only when the party changes, and closes a small drift by playing a
  little faster or slower (0.95× to 1.05×) instead of jumping; past 1.5 seconds (2.5 for a
  conversion, whose seeks are coarser) it still seeks. A party set playing starts 0.4 seconds
  ahead, so everyone starts at the same moment rather than as the news reaches each. A player
  the browser won't start by itself says "Press play to join in", and pressing play catches up
  with the party.

### Fixed

- A copy's file steps (checking the library is mounted, making folders, opening and measuring
  part files, putting files in place) run off the async threads with a time limit, so a
  frozen share can't hold up every other transfer queued behind it.
- A frozen library share no longer ties up Melete: streams, artwork from library folders,
  the System page's disk space and admin health read library folders off the async threads
  with a time limit, and a scan that was walking a library gives up once it stops answering,
  so other libraries are still scanned.
- A watch party's play, pause and seek reach every device and guest at once, rather than at
  their event stream's next look up to two seconds later, so a play set to start a moment
  ahead now starts everyone together.
- A player that hears of a play after its start (it was slow to load, say) starts where the
  party is, instead of from where it was paused and catching up slowly for half a minute.
- When a party pauses, every player stops where it paused, so it plays on together.
- An intro no longer starts under the last lines of the scene before it, and credits no longer
  reach into a scene after them: a segment now starts and ends only where both episodes' audio
  is close frame by frame. Episodes looked at before are looked at again in the background,
  after any new ones, and what was found before is still served until then.

### Security

- The URL library (`url`, which Melete uses only through other libraries) is updated to 2.5.9
  for RUSTSEC-2026-0592, a stack overflow in `Url::origin()` on nested `blob:` URLs.

## [0.9.5] - 2026-11-13

### Added

- A torrent no one is sharing is found dead and said so: when Deluge has seen no seeder of a
  download (none connected, none counted by its trackers, no whole copy among its peers) and
  it has made no progress for 24 hours, and another search finds nothing else to grab, it's
  removed from Deluge with what it had on the seedbox, its release is blocklisted, and its
  download says no one is sharing it. A title's progress and each season's carry `dead`, so
  the Requests page and the apps tell whoever asked that nothing will come of what was found;
  a title still looked for stays searching, in case another release appears.

### Fixed

- Search on a title's page takes a season found only as single episodes: when no pack of it is
  accepted, its single episodes are grabbed for the season's missing episodes, as an approved
  request or Search all missing already did (`POST /api/v1/searches/{id}/take`). Before, it
  said nothing was accepted and grabbed nothing, though its results said they'd be taken.

## [0.9.4] - 2026-11-10

### Fixed

- The wanted songs page loads again (it stopped at "filteredList is not defined").
- A wanted song with no Soulseek search on record (its first search couldn't start, or its
  searches were cleared after 30 days) is searched for, up to 60 a run; before, nothing looked
  for it again, and its playlist items said "On its way" for good.
- A song the library already has (by its recording, or one track with its title and artist,
  under another of MusicBrainz's listings or none) is swapped into the playlists waiting for
  it, and isn't fetched again from Soulseek or YouTube.
- A playlist's pending song whose request was approved but that wasn't found anywhere says
  "Not found yet" (state `not_found`, with why) instead of "On its way".
- Songs and albums given up on before this release are tried again: their Soulseek tries
  start over, and songs YouTube had nothing fitting for, or failed to fetch, are tried there
  again with today's matching (migration 0164).

## [0.9.3] - 2026-11-10

### Added

- An admin can choose the YouTube video for a wanted song by hand (Manage → Music → wanted
  songs → Use a YouTube video, or `POST /api/v1/wanted/songs/{id}/youtube` with its link): for a
  song YouTube's matching couldn't find, it's fetched as the song without matching it or
  checking its length. Only while songs from YouTube are on.

### Changed

- Songs from YouTube match more often: an artist's leading "The" (or another article) may be
  left out of a video's title or channel, and Cyrillic and Latin spellings of a name or title
  match ("Волна" is "Volna").
- A song YouTube had nothing fitting for says which result came closest and why it wasn't
  taken ("the closest, … on …, it runs 4:20, the song 3:20").
- A video YouTube refuses to download (as with "HTTP Error 403") gives way to the next one
  that fits at once, rather than the song waiting a day; the trailer downloader's yt-dlp is
  2026.10.26.

### Fixed

- A season that indexers have only as single episodes is fetched: when a season's search finds
  no pack it can take, the single episodes it found are taken for the season's missing
  episodes, the best of each, each as that episode's download, without searching again. The
  title page's results say so for such a release instead of "Can't be grabbed".
- A song fetched from YouTube takes its place in the playlists waiting for it, as one from
  Soulseek or a torrent does, instead of showing as on its way for good; those waiting already
  are swapped at the next scan.

## [0.9.2] - 2026-11-10

### Added

- For You: songs for each listener from their own plays, some in the library to play and some
  not, to request, each saying which of their songs or artists it came from
  (`GET /api/v1/music/for-you`). Made in the background from ListenBrainz, which is sent only
  MusicBrainz ids; off by default (Settings → Outside services → MusicBrainz → For You from
  ListenBrainz, with MusicBrainz on). ListenBrainz can go through the proxy.
- Songs from YouTube as a last resort (`MELETE_SONG_YOUTUBE`, off by default, with the trailer
  downloader): a song someone asked for that Soulseek found nothing for, or whose Soulseek
  downloads all failed, is looked for on YouTube and fetched when a video's title, artist and
  length all fit, never a cover, remix or sped-up version. Songs already wanted are tried too,
  the newest first. Their audio is YouTube's, lossy, as it comes.
- Soulseek is searched again, a day on, for a wanted song it had nothing for or whose Soulseek
  downloads all failed, and for a monitored album whose Soulseek downloads all failed: three
  times at most, passing over the users it already failed with.
- Downloaded trailers play at the same loudness: each one's sound is levelled once, to about
  where films are mixed (−24 LUFS, peaks under −2 dBTP), its picture untouched, so a trailer is
  no louder than the film after it whatever its age or studio. Trailers downloaded before are
  levelled too, a few at a time while nothing is converted for someone watching.

### Changed

- The Watch home's hero puts what's for you (your AI picks, else highly rated titles you
  haven't started) and the newest titles first, turn about, and what you're partway through
  after them, instead of the other way round; it holds up to 12 picks, not 8.
- A playlist track MusicBrainz has no recording for, or turns down, is asked for by its title and
  artist instead of being left out, so Soulseek (and YouTube, when that's on) can still find it.
  Tracks earlier imports left out are handled again when Melete starts, and their playlist items
  wait on their new requests.
- A trailer YouTube won't give from here (removed, or blocked in the VPN's country or to VPNs)
  moves on to the title's next video on TMDB, and a song's chosen video that's blocked, or
  isn't the song's length, gives way to the next one that fits. Trailers that already failed
  for being blocked are moved on too.
- A song Soulseek was searched for without a fit says so, instead of "waiting for a search".
- A failed Soulseek download now gets up to five downloads per search (the first included),
  each from another user, instead of three.
- Of releases as good as each other, a season's own pack is grabbed before a pack of several.

### Fixed

- A trailer blocked in the VPN's country, or on a channel that refuses VPNs, counts as not on
  YouTube instead of failing three times: the downloader kept yt-dlp's last line, a hint
  printed after the error, so the reason was lost and the block went unrecognised.
- A pack of several seasons ("S01-S07") grabbed for one season brings home every monitored
  season it holds missing episodes of, one season after another, each into its own folder and
  checked against its own episodes, instead of only the season it was grabbed for. While it
  downloads those seasons count as on their way, so their searches don't grab another pack.
  Packs brought home for one season before, whose files are still on the seedbox, are opened
  again for the seasons still missing.

## [0.9.1] - 2026-11-09

### Added

- Make room lists every action a title can take beside the suggested one, so a title
  suggested for deleting can be swapped or compressed instead, with what each frees (`options`
  on each suggestion).
- Make room acts on several titles at once: tick them (or Choose all), then move them to the
  trash, swap them, compress them, or do what's suggested for each, from a bar that stays in
  sight. Its columns sort, by title, suggested action, size or what it frees.

### Fixed

- Importing a playlist without making one no longer asks for songs the library has already:
  every import looks in the library first, as one that makes a playlist did, so those songs
  aren't downloaded a second time.
- Playlist tracks with an ISRC are matched again: MusicBrainz refused the lookup Melete sent
  for them, so each was retried for two minutes and then listed as "MusicBrainz didn't
  answer". A request MusicBrainz turns down is now listed at once instead of retried.
- Exportify's artists joined with semicolons are read as separate artists.
- Acting on a title on the Make room page no longer sends the page back to the top: the list
  is drawn again where it is, keeping its order and what's ticked.
- Artists' portraits keep to about one request a second to Wikidata and Commons, all of them
  together, and hold back for as long as Wikimedia asks when it answers 429 or 503, instead of
  asking in bursts. A portrait Wikimedia asked a pause for is asked for again later rather than
  believed missing for a day.

## [0.9.0] - 2026-11-09

### Added

- Portraits for the library's artists. Music artist items gain `portrait`, served from the new
  `GET /music/artists/{id}/portrait` (at the album covers' sizes), and `portrait_credit`. An
  artist whose albums all sit in one folder holding artist.jpg, artist.png, folder.jpg or
  folder.png has that picture, whatever the settings, after the next scan. Otherwise, with
  artists' portraits on (`MELETE_ARTIST_PORTRAITS`), artists with a MusicBrainz id are looked up
  on Wikimedia Commons in the background, 20 an hour (the new `artist-portraits` task), and
  their portraits are kept while they're in the library.
- A proxy for chosen services, under Settings → Outside services → Proxy: SOCKS5 (names
  looked up by the proxy), HTTP or HTTPS, with an optional login whose password is only ever
  said to be set. Each service (TMDB, MusicBrainz, the Cover Art Archive, Wikimedia, LRCLIB,
  OpenSubtitles, OpenRouter, IMDb and Rotten Tomatoes, LibreTranslate, the identity provider,
  Deluge, the seedbox's SFTP, Sonarr, Radarr, Lidarr, Prowlarr, slskd and FlareSolverr) goes
  direct until it's switched on there. One switched on never falls back to going direct: while
  the proxy is down its requests fail, naming the proxy, and System's status says so
  (`proxy_down`). Test
  shows the address the outside world sees, asked of api.ipify.org through the proxy. Changes
  apply without a restart. Each indexer has its own switch in the indexer list, and the
  torrents its results link to are fetched the same way; Uindex's pages go through FlareSolverr,
  which (from version 3.2.0) is handed the proxy's address, never a password, or isn't asked
  at all. The seedbox's SFTP goes through a SOCKS5 proxy (which looks the name up) or an
  HTTP or HTTPS one that lets it CONNECT to the SSH port, and `melete seedbox host-key`
  follows the same switch. A copy from the seedbox already running when the switch changes
  finishes the way it started; the next one follows it.
- A VPN beside Melete, `compose.vpn.yaml`: Gluetun with its HTTP proxy on, shared by Soulseek,
  the trailer downloader and the services sent through the proxy. Settings → Outside services →
  VPN shows whether it's running, the address the outside world sees and the forwarded port,
  starts, stops and restarts it. Which provider and servers it uses stays in Gluetun's own
  settings file (`SERVER_COUNTRIES` and the rest), which Melete never reads or changes. Melete
  reaches its control server with a key of its own, stored sealed and never shown, and refuses
  one that answers a request without a key. The VPN's own keys stay with Gluetun, and its
  proxy adds no header naming Melete's address.

### Changed

- When Search all missing finds no pack to grab for a season, it searches for each of the
  season's missing episodes on its own, at the run's pace, and says so in its notes.
- A season pack is grabbed for a season that's partly on disk or on its way, for the episodes
  that are missing and those it's a real upgrade of, judged file by file. Its other episodes are
  left out, so better files on disk stay where they are, and only the chosen episodes' files are
  brought home. Search all missing says what it took ("took episodes 6, 7 from a pack; kept 1–5
  on disk").
- Gluetun moved from `compose.soulseek.yaml` to `compose.vpn.yaml`, with a roles file giving
  slskd and Melete a control-server key each (`gluetun-roles.example.toml`). To upgrade, add
  `compose.vpn.yaml` to `COMPOSE_FILE` before `compose.soulseek.yaml` or
  `compose.trailers.yaml`, and set `MELETE_GLUETUN_PROXY_PASSWORD` and
  `MELETE_GLUETUN_ROLES_FILE` in `.env`, with slskd's role keyed by `MELETE_GLUETUN_CONTROL_KEY`.
  The example roles file has empty keys, and Gluetun won't start until each role has one.
  Gluetun's proxy logs a login it turns down, password included, so when changing
  `MELETE_GLUETUN_PROXY_PASSWORD`, change it in Melete's Proxy settings first.

### Fixed

- A missing episode numbered from the first episode ("Some Anime - 31") is grabbed when other
  episodes of its season are on disk or on their way. Before, the grab took it for a pack of the
  whole season and passed it over without saying why. One that can't be matched to an episode
  isn't grabbed.
- An upgrade numbered from the first episode replaces only its own episode's file, which goes to
  the trash once the upgrade is in, as other upgrades' files do.
- Search all missing and cutoff runs say why a result was passed over for what's on disk or on
  its way ("Title, season 2 episode 6: not grabbed: it's on disk already, and this release
  wouldn't replace exactly the files there").
- Artists' portraits in music request searches appear again: Commons now gives resized
  pictures on thumb.wikimedia.org, which Melete took for no picture at all, keeping every
  artist as having none for a week. Those are forgotten on upgrade and looked up again.
- A pack of several seasons ("Show.S01-S03") grabbed for one season brings home that season's
  files, checked against its episodes, instead of being held back as another title for its other
  seasons' files. The other seasons' files stay on the seedbox, and those seasons are searched on
  their own.
- The running-time check judges a file named with numbers from the first episode
  ("Some Anime - 29") against its own episode, instead of holding back a pack of such files or
  not checking a lone one.
- Series due for a TMDB refresh are fetched again every hour between scans: a new episode TMDB
  hasn't named yet (every 6 hours), a wanted series still airing (daily) or a stale entry. A
  scan schedule of once a day no longer holds a new episode's title back until the next scan.
  Nothing is scanned or matched in between, and only the series' TMDB ids are sent.

### Security

- Pictures of things not in the library are served only to the people a search or discovery
  answer listed them for: posters of titles not in the library, covers of music not in the
  library, and artists' portraits. Before, anyone signed in could ask for one and tell from the
  answer whether someone else in the household had searched for it lately. Pictures listed
  before the upgrade show again once searched for. Another's request's poster is no longer served
  to someone who didn't ask for it either, and search results no longer change with what others
  looked at.
- The cap of 2000 such pictures of each kind is kept as soon as a search goes past it, instead of
  at the next housekeeping, so a burst of searches can't make Melete fetch and keep more.

## [0.8.0] - 2026-11-08

### Added

- Play next and Play last for a whole album on its page, and a More button on album cards
  with the album's actions: Play, Shuffle, Play next, Play last, Start radio and Add to
  playlist.
- Artists' portraits from Wikimedia Commons in searches for music to request, behind
  `MELETE_ARTIST_PORTRAITS` (Settings → Outside services → MusicBrainz; off by default, needs
  MusicBrainz on). An artist's `poster` in `GET /requests/search` is its Wikidata item's image,
  found through its MusicBrainz url relations, with its author, licence and Commons page in the
  new `poster_credit`; served from `GET /music/artist-portraits/{id}` (at the album covers'
  sizes) on discovery posters' terms. A search looks up at most three artists it doesn't know
  yet and keeps what it found, or that there's none, so later searches ask nothing. The web's
  search results show the credit under the picture.
- Ask for something's movie and series results show each title's summary under its name,
  clipped to three lines, and so do the search page's titles not in the library. `GET
  /requests/search` carries it as `overview`, from the same TMDB search answer that found the
  title, so nothing more is asked of TMDB.
- Sound extras on the web, under Your account → Listening and kept by the browser: a ten-band
  equaliser with the Aoide desktop app's presets or your own curve, a compressor, and the output
  device where the browser lets a page choose one. Pauses fade out and resumes fade in. A
  visualizer moves beside Now playing in the queue panel, never when your device asks for less
  motion.
- Collections on Listen: narrow the Songs page to several genres, a span of years and only the
  songs you like, save that as a collection, and open it again from the sidebar. Each
  listener's collections are their own (`/music/collections`).
- `/music/tracks` and `/music/albums` take `genres` (several, separated by semicolons),
  `year_from`, `year_to` and `liked`.
- Series can follow one of TMDB's episode groups instead of TMDB's own order, for shows TMDB
  lists as one long season while the files are split into seasons. When a series' files use
  seasons TMDB's own order doesn't have and exactly one group has exactly their seasons and
  episodes, Melete follows it by itself and says so on the series' page and in its history;
  otherwise the closest group is suggested, with Use this order for admins. Admins choose any
  group, or TMDB's own order, under Episode order on the series' Manage page
  (`GET /api/v1/series/{id}/orders`, `PUT /api/v1/series/{id}/order`); a choice by hand is never
  changed automatically. Series details carry `episode_order`.
- Full-screen Now Playing in the web UI: the panel fills the window with the cover large, the
  controls under it and the queue or lyrics beside it (under it on a phone), in the colours of
  the album's cover. Escape leaves full screen.
- Motion covers in the web UI: an album's looping video plays muted over its cover on the
  album's page and in Now Playing, never with sound and never when the device asks for less
  motion.
- Furigana: with `pronounce`, each lyrics line with kanji in Japanese lyrics comes with `ruby`,
  pieces of the line with the kanji's readings in hiragana, worked out on the server with the
  dictionary the pronunciation uses. The web UI's Lyrics tab offers Furigana beside
  Pronunciation for Japanese lyrics and draws the readings over the kanji.
- Gapless playback on the web: the next song waits on a second deck and starts the moment one
  ends, so live albums and classical no longer break at every track.
- Crossfade and Keep albums whole on the web, under Your account → Listening and kept by the
  browser, with the Aoide apps' rules and defaults: Crossfade off; when on, an 8-second blend
  when two songs' tempos match and 4 seconds otherwise, never more than a quarter of a short
  song; Keep albums whole on, so an album played in order still runs on without a fade.
- A spotlight beside the All shows, All anime, All movies and My List grids on wide screens: a
  panel that stays in view as the grid scrolls and shows the card pointed at or focused, with its
  backdrop, logo or title, facts and summary. Each title is looked up once, after the hero's
  follow delay and one at a time, so sweeping across the grid or scrolling asks for nothing. On
  narrower screens there's no room beside the grid, so there's no panel.
- Listen's Home has Favourites (albums you like, or with songs you like), Recently released and
  Albums to try (at random) shelves, and its genres are a random dozen.
- Jump back in lists the playlists and stations (radio from a song) you started as well as
  albums, and each card has Remove (`/music/recent`).
- Playlist imports on the web show what the library has of a file before it's imported, matched
  as Aoide's apps match, with the tracks found and those missing listed.
- "Also make a playlist" on a playlist import, which makes a playlist of it on the web and the
  Aoide devices, and a link to that playlist from the import.
- Infinity in the web player's bar and queue panel, as in the Aoide apps: when it's on and fewer
  than three songs are left, Melete chooses what follows the song playing and adds it to the end
  of the queue, each song marked as Infinity's with why it was chosen. Off unless switched on,
  kept by the browser; it rests while the queue repeats and during Listen Together.
- Start radio on a genre's page (from one of its songs) and on a playlist (from its first song).
- Level volume and Trim silence on the web, under Your account → Listening and kept by the
  browser, both on by default as in the Aoide apps: a loud song is turned down to −18 LUFS by
  Melete's measurement (never turned up), and the silence Melete measured at a song's start
  and end is skipped. A song not measured yet plays as it is.
- Shuffle my library on Listen's Home, and Play and Shuffle on the Songs page for the songs it
  lists. Songs marked Not interested stay out of a shuffle.
- A random order for `/music/tracks` and `/music/albums` (`sort=random`), paged through with the
  `seed` the first page answers.
- Melete's version under Your account → About, and a Licences page in Settings for everyone:
  each library the web UI serves (hls.js, jassub and what's bundled with it, the subtitle font)
  with its licence, where it came from and the full licence text that ships with it.
- Light, Dark or System under Your account → Appearance, kept by each browser and set before the
  page is drawn, so it never flashes the other one. System follows the device as it changes.
- Recent searches in the command palette while its box is empty, kept by each browser, with
  Clear recent searches.
- The playing song in the tab's title ("Title – Artist") while music plays; the page's own title
  comes back once it's paused or stopped.
- Listen Together in the web UI: a Together tab in the Now playing panel starts a session with
  what's playing or joins one with its code, shows who's in it, and leaves it or, for whoever
  started it or an admin, ends it for everyone. Play, pause, seeks, skips and a new queue go
  to everyone in it, and the web follows their changes from the event stream; a page reloaded
  mid-session picks its session up again.
- Lyrics timing in the web UI's Lyrics tab: synced lyrics nudged earlier or later a quarter
  of a second at a time, for a file that runs ahead of the song or behind it. Kept by the
  browser; the lit line and a line's seek both follow it.
- Ask by description above the Songs list, and "Ask for music like …" in the command palette,
  while AI features are on: the phrase goes to the AI service set up for Melete, as the Aoide
  apps send it, and what comes back (genres the library has, years, liked only, an order) is
  run against the library, with Play, Shuffle, Play next and Play last for the songs found.
- Keyboard shortcuts for music while Listen has the focus (its pages, or the music player):
  Space or K plays or pauses, N and P move to the next or previous track, S shuffles, R
  repeats, L likes or unlikes the track playing, and ? lists them.
- The command palette drives the music player while something is queued (Pause or Play, Next
  track, Previous track, Shuffle, Repeat, Like, Stop) and opens playlists by name.
- An offline copy's link carries its seek-bar previews, so an app can keep them with the
  download: `trickplay` on `POST /offline/{id}/link` gives the preview index and a URL for each
  sheet, served under the link's own token (`/offline/download/{token}/trickplay/{n}.jpg`), as
  its subtitles are. Null when the file has none, or has changed since the copy was made.
- A More menu in the web player's bar (and in the queue panel on a phone), as in the Aoide
  apps: Private listening, which keeps no listen and sends none while it's on and shows a
  Private sign in the bar; what you're doing (gaming, focus, chores or commute), sent with each
  listen; and a sleep timer that pauses at the end of the song or album, or after 15 to 60
  minutes.
- Playlist folders through the API: list, make, rename and delete your folders, and file a
  playlist in one (`folder_id` on `PUT /playlists/{id}`), each written into the sync log as an
  Aoide device writes it. Deleting a folder moves what was in it up a level.
- Adding a song the library doesn't have yet to a playlist, by your own request for it
  (`POST /playlists/{id}/waiting`): it waits there until the song arrives.
- Playlist folders on the web: New folder on the playlists page and in a folder, Rename and
  Delete on a folder's page (what's in a deleted folder moves up), folders inside folders, and
  Folder on your own playlist to file it in one.
- Share on your own playlist: who it's shared with and whether they can edit or only listen,
  sharing it with someone else on the server, changing how, and stopping a share.
- Add to playlist on a song you asked for: it waits in the playlist until it's in the library.
- An artist's page on Listen lists Albums apart from Singles & EPs, Live and Compilations, by
  the release types of the MusicBrainz match. Albums carry `primary_type` and
  `secondary_types` in the music API.
- The web player keeps its queue across a reload: the queue, its place, shuffle, repeat and how
  far into the song, kept by the browser for the signed-in user only and restored paused; it's
  forgotten on Stop and on signing out.
- "Pick up from …" on Listen home, with the queue another of your devices was playing in the
  last day, as the Aoide apps offer it.
- `PUT /music/queue` publishes a session's queue as its device's `queue_state` row, so the Aoide
  apps can pick up from the web; the web player sends it as its queue changes and while it
  plays, never while listening privately.
- Covers of music not in the library in searches for music to request, behind
  `MELETE_SEARCH_COVERS` (Settings → Outside services → MusicBrainz; off by default, needs
  MusicBrainz on). An album's `poster` in `GET /requests/search` is its release group's front
  cover from the Cover Art Archive, and a song's that of its single, else its album; served from
  `GET /music/release-groups/{id}/cover` (at the album covers' sizes) on discovery posters'
  terms: only those a search listed, for 30 days, 2000 at most, fetched once by the server and
  cached. The archive sees only the release group's id.
- A Mixes page on Listen: Rediscover Mix and Heavy Rotation, the Aoide apps' built-in smart
  playlists, worked out from your listens to play or shuffle; and, when an admin has set AI up,
  a mix from a mood, whose songs are shown and can be kept as a smart playlist.
- Smart playlists play on the web: their songs, worked out by the server from the rules and your
  own likes and listens, are listed with Play, Shuffle and each song's actions, and a playlist
  whose rules can't be worked out says why.
- Smart playlists worked out on the server, in the Aoide apps' rule format, from the library and
  the listener's own likes, flags and listens on every device and the web:
  `GET /playlists/{id}/songs` gives a smart playlist's songs, leaving out songs marked Not
  interested.
- A smart playlist rule editor on the web: New smart playlist on the playlists page, and Edit
  rules on your own smart playlist, with every field and comparison the Aoide apps have, all or
  any, an order and a most, and how many songs the rules give shown as you edit them.
- `POST /smart-playlists/songs` (what rules give, kept nowhere), `PUT /playlists/{id}/rules`,
  and `rules` on `POST /playlists` to make a smart playlist.
- Get info in a song's actions on Listen: its file's format, bit rate, sample rate, bit
  depth, channels, spatial audio, length and ISRC.
- Sign in with a code on the web sign-in page, for a browser with no keyboard to speak of (a
  TV's): the page shows a Quick Connect code, someone signed in elsewhere approves it under Your
  account → Quick Connect, and the page is signed in as them. `POST
  /auth/quick-connect/web-poll` is the apps' poll for the web UI: the same code lifetime,
  approval, single use and limits, and once approved it sets the same session cookie as a
  password sign-in, with the user alone in the body.

### Changed

- Someone a smart playlist is shared with to edit can change its rules on the web too (Edit
  rules, `PUT /playlists/{id}/rules`), as their devices may; the change goes into their own sync
  log and reaches the owner's devices. One shared to listen to still can't.
- Someone a playlist is shared with to edit now edits it on the web as on their devices: rename
  it, change its notes and picture, add, move and remove songs, and add a song waiting to
  arrive, from the playlist page and Add to playlist. Only its owner deletes it, files it in a
  folder or shares it; someone it's shared with to listen to changes nothing.

### Fixed

- Episodes of a show TMDB lists as one long season no longer show as Untitled, Missing and
  Monitored when the files are split into seasons, and an episode numbered from the first
  ("Show - 30") that the library has under the group isn't grabbed again.
- A new episode no longer keeps TMDB's placeholder name ("Episode 6") for up to a week. A
  series with an episode aired in the last 14 days, or airing within a day, that has no
  title, the placeholder title or no summary is fetched again every 6 hours until TMDB fills
  it in, whether it's in the library or wanted. A file that comes in for an episode still
  untitled has its series fetched again at once, on the refresh after the scan. Only the
  series' TMDB id is sent, as with every refresh.

## [0.7.0] - 2026-11-07

### Added

- Skip recaps, intros and previews by themselves: a playback preference (`auto_skip` on
  `/me/playback`, off by default) set in Your account → Playback. The web player then passes
  over each once a play; credits are never skipped this way.
- The badge a poster tile wears ("New" for 14 days, or "N unwatched" on a series being watched)
  now shows on the hero, on wide tiles (Continue watching, Next up) and on the cards of the All
  shows, All anime and All movies grids too.
- Cast and crew pictures on a title's Cast and crew page: a small round picture beside each
  name, loaded as it scrolls near, or the person's initials when there's none.
- Ask for it on a collection's page, under each film that isn't in the library and that nobody
  has asked for (while trending and similar titles are on, which lists those films). What
  asking said shows under the film, and its state turns to Requested.
- An album's page says how often you've played its songs and how often you finish what you
  start (from 3 finished-or-skipped listens, as the Aoide apps show it); an artist's page says
  the same for their songs and lists your top five of them.
- `GET /music/replay` takes `album_id` or `artist_id`, and says how many listens finished.
- From the start beside Resume on a title's page, for a movie or an episode partway through.
- The web player shows how far a jump went on the picture: "+10" or "−10" on the side it went,
  adding up over a run of jumps ("+30"), from the buttons and from J, L and the arrow keys.
  Screen readers hear the total once the run settles.
- Languages of their own for movies, shows or anime, per user: under Your account → Languages,
  each kind follows your languages unless you tick it and give it its own (anime with Japanese
  audio and English subtitles, say). Picking tracks uses the file's kind's own languages when it
  has them. `GET`, `PUT` and `DELETE /me/languages/{kind}` read, set and drop them, for the apps
  too.
- Watch's Home, its Shows, Anime and Movies pages (rows and the All titles grid) and My List
  follow the server's live updates: a title that comes in or goes, or a change to My List on
  another device, shows without a reload. They're drawn again in place, keeping the keyboard's
  focus and each row's scroll; the hero stays as it is.
- Send a playback report from the web player: Settings in the player, or Your account for the
  last thing played in that tab. It holds what the player saw (waiting and stalls, errors, how
  it played, conversion errors, seeks, subtitle changes) and goes to the admins' Diagnostics
  only when sent.
- Play the Watch home's previews with sound: a choice in Your account → Playback, kept by the
  browser. Previews start with sound once you've clicked or pressed a key on the page, as
  browsers allow, and muted before that.
- A quality limit in the web player's Settings panel: Original, or up to 40, 20, 10, 6 or
  3 Mbps, kept by the browser. A file over it is converted to stay within it; the player says
  so under the video.
- Replay under Listen: this month, this year or all time in figures (plays, time listened,
  songs, artists, albums, the busiest day), the top songs (which play), artists and albums, and
  every listen of the period, each of which can be deleted, or the whole period at once. Plays
  are counted as the Aoide apps count them, from every device's listens and the web's.
- `GET /music/replay` gives those figures and top lists for any window.
- Listen home's "Most played lately" says how often each song was played.
- Your requests come in stages (On the way, Waiting for approval, In the library, Declined),
  each with its poster or cover, who approved or declined it and when ("Approved by alice 2
  days ago"), and for one on its way where it's coming from and when that last changed ("From
  a torrent, updated 5 minutes ago").
- Ask for something's results show their posters and covers.
- Pick up a few seconds before where you stopped: Your account → Playback offers where you
  stopped, or 5, 10, 15 or 30 seconds earlier, kept by the browser, so the web player doesn't
  start mid-sentence.
- Watch's Home appears at once from a copy of its last answer kept in the browser, then
  refreshes; when the refresh fails the copy stays on screen. The copy is kept per user and
  forgotten on signing out, or whenever the browser finds its session ended.
- When a Soulseek download of a wanted album or song fails once slskd has it (the peer refused
  a file, it timed out, errored or was cancelled, or slskd lost it), the next best accepted
  Soulseek result of the same search is grabbed, from a user the album or song hasn't failed
  with, up to 3 downloads from a search. The failed download says the next source is being
  tried (2 of 3), and the new one says why while it downloads; when the tries are used up or
  no other user's copy is left, the failed one says so.
- A tile whose title the Watch hero shows (after a moment's hover or focus) plays its preview
  there too after a few seconds, by the hero's rules: a muted clip of the title, only on the
  home network, as the viewer's hero trailers setting allows, and never when the device asks
  for less motion.
- A subtitle size in the web player's Subtitles panel: Small, Medium, Large or Extra large,
  kept by the browser, for plain and styled subtitles alike.
- A song's actions on the web have Not interested (kept out of mixes, radio, shuffle and smart
  playlists; set on the song playing, it moves on) and Don't count plays, the same flags the
  Aoide apps keep, so a change on any of them shows on the others.
- Hidden songs under Listen lists the flagged songs, each flag clearable one by one or all at
  once.
- `GET /music/flags` and `PUT /music/tracks/{id}/flags` read and set them, written into the
  listener's sync log as a device of theirs would write them.
- A title's page plays a muted preview behind its header after a few seconds in view, as the
  Watch home's hero does and by the same rules (the viewer's hero trailers setting, clips only
  on the home network, nothing when the device asks for less motion, Unmute and Stop): the
  title's trailer when it's sharp enough (at least 1080 lines, or as tall as the title's own
  file), else a clip of the title. It stops when the header scrolls out of view.
- A search page for movies and shows (Search in the palette, and its last result, See all
  results): the library's matches with their posters, then, while trending and similar titles
  are on, the titles TMDB has that aren't in the library, each with Ask for it.
- `GET /api/v1/discover/status`: whether trending and similar titles are on, asking nothing of
  TMDB, so an app can leave out what they give while they're off.
- Trending this week, movies and shows from TMDB as posters, on Requests → Ask for something
  and on the search page before anything is typed: a title in the library opens its page, any
  other has Ask for it. Shown only while trending and similar titles are on.

### Changed

- The Watch hero's previews play only while the hero can be seen; scrolled away, a pick's
  trailer stops, and starts again when it's back in view.
- A listen from the web UI (or any app that sends listens through the music API) is also
  written into the listener's sync log as an Aoide play event, so it counts on their Aoide
  devices: Replay, finish rates, Top songs and play-count rules. Reading the log doesn't keep it
  a second time. Listens from before this release aren't copied.
- A song flagged "Don't count plays" (on an Aoide device) has no new listens kept from the web,
  as the apps already do; `POST /music/plays` answers 409.

### Fixed

- A playlist import finds a song MusicBrainz lists under a slightly different title, such as
  "The Rare Old Mountain Dew" for "Rare Old Mountain Dew": for a track with an artist, a
  recording by that artist whose title is the same but for a leading "the", "a" or "an" or a
  bracketed part, or shares most of its words, is taken when none has its own title, and its
  words are searched for once more when its title as a phrase finds nothing. A track without
  an artist still needs its exact title.
- A playlist item waiting on a song request fills once the request's download is imported,
  even when the file is tagged with another MusicBrainz recording of the song, or none: the one
  track the download put in the library counts as the song, as the request already showed it
  in the library.
- A subtitle track titled as anime's signs and songs track ("Signs & Songs", "S&S", "Signs"),
  or a subtitle file named `.signs.`, counts as forced, so with English audio and "when the audio
  isn't mine" it's the one picked, as a track flagged forced already was. Before, these tracks
  weren't flagged in most releases, so none was picked.
- The pickers in the web player's panels showed light text on white; they're on the stage's
  grey now. On a phone, a panel no longer runs past the top of the picture: it scrolls.

## [0.6.0] - 2026-11-06

### Added

- A torrent that Deluge says is downloading but that hasn't moved for 4 hours is replaced: its
  title (or album) is searched for again, passing over its release, and when another release
  is grabbed the stalled one is removed from Deluge with its data and its release blocklisted.
  With nothing else to grab it keeps going, says so, and is looked at again 4 hours later.
  Paused and queued torrents aren't stalled.
- On the web Watch home, each Continue watching and Next up tile that plays has a "Go to
  series" (or "Go to movie") link under it, to choose another episode or see the title. The
  row stays one Tab stop: Tab goes from a tile to its link, then on past the row.
- Before an artist's music is searched for, and after following finds new releases, each
  single or EP is compared with the artist's albums on MusicBrainz: one whose every song is on
  an album (the same recording, or the same title but for an edit or version note like "Radio
  Edit") is left out, so its songs don't come in twice. One with a song of its own (a B-side, a
  remix, a live take) is wanted whole. An album or single asked for by itself is never left out.

### Changed

- Asking for an artist (or following one) wants all their music: albums, EPs, singles, and live,
  compilation, remix and soundtrack release groups; only spoken word and broadcasts stay out.
  Before, only studio albums were wanted, so an artist with one album and many singles got one
  album.

### Fixed

- An album whose tracks mostly carry a MusicBrainz release id, with one that doesn't (a bonus
  track the release doesn't list), is one album again rather than two of the same name in the
  same folder. The extra entry goes at the next scan.
- A season pack (or a movie) with extras beside its videos imports: creditless openings and
  endings (NCOP, NCED), PVs, CMs, menus, trailers, and what's in an Extras, NC, Featurettes or
  Bonus folder go in the title's `Extras` folder, and the running-time check passes them over.
  Before, one extra without an episode number held the whole pack back and blocklisted it.

## [0.5.0] - 2026-11-05

### Added

- Melete's own profile pictures: sixteen, the Muses and their companions in neon line art, shown
  first in the gallery.
- Anime episodes without styled subtitles (no ASS/SSA track in the file and no ASS/SSA file
  beside it) are noted in Anime's health, one note per series (`anime_unstyled_subtitles`),
  and marked on the series' Manage page. `GET /api/v1/series/{id}/unstyled-subtitles` lists
  them with the release group of each copy, and a series search takes `avoid_group` to turn
  that group's releases down; Manage's "Find a release with subtitles" searches so and lets an
  admin choose.
- Artwork for large screens: the same file can be asked for at a larger size of its kind
  (posters at w780; backdrops, stills and logos at `original`; people's pictures at h632), so
  a 4K TV gets sharp art. A title's own images from its folder are made at those sizes too,
  up to 3840 wide.
- Continue Watching and Next Up items carry the title's `backdrop` and `backdrop_focus`, so a
  movie has a wide picture for a wide tile and an episode without a still falls back to its
  series'.
- A player can say which subtitle track the viewer chose (`subtitle`) and whether it draws
  ASS/SSA itself (`renders_ass`) when it asks for a conversion. When it can't and the track is
  styled (signs, positioning, karaoke), Melete burns the track into the picture, as
  `burn_subtitle` does, instead of leaving the player its WebVTT version; a request to copy the
  video keeps copying and says so. The answer gives `burned_subtitle` and `burn_reason`. A
  player that doesn't send `renders_ass` gets what it got before.
- **ASS/SSA subtitles as they are, with the video's fonts**, for players that draw ASS
  themselves (positions, signs, fonts, fades and karaoke as authored). The subtitle list marks
  each ASS/SSA track with `ass` and gives its `ass_url` (`subtitles/{track}.ass`, beside the
  stream URL as the WebVTT one is): an embedded track is copied out of the video unchanged once
  and cached, a file beside the video is sent byte for byte. `GET /api/v1/stream/{token}/fonts`
  lists the fonts the video carries (Matroska attachments: name, type, size and URL) and
  `GET /api/v1/stream/{token}/fonts/{font}` serves each, both under the stream link's token.
  The WebVTT version is unchanged.
- Movie releases named as converted to a high frame rate (`48`, `50`, `60` or `120 fps`,
  `interpolated`) are turned down, since their made-up frames can stutter on some players.
  Settings → Outside services → Deluge has a switch to take them anyway, and each movie's Manage
  page one to allow them for that film. Films really made at a high frame rate (the Hobbit
  films, Gemini Man, Billy Lynn's Long Halftime Walk) start allowed; series aren't affected.
- **A cover palette:** an album's `colours` now carry `palette`, the cover's main colours (up
  to five, the most of it first), for what's around a square cover on a screen of another
  shape, such as a full-screen player, rather than stretching it. Colours worked out before
  are worked out again once.
- Album covers at the size an app draws them: `/api/v1/music/albums/{id}/cover?size=160`
  (or 400, 600, 800), a JPEG made once from the cover and kept, never larger than the cover.
  A song row no longer downloads a large folder image.
- Each Watch home hero pick carries a `clip` beside its `trailer`: the file, where to start and
  for how long (40 seconds) to play a clip of the title itself, worked out as the web UI does
  (from where the viewer left it, else an eighth of the way in). An app chooses per screen
  which to play, and no longer works the clip out itself.
- A movie whose copy plays at 48 fps or more is noted on its page. When the film isn't one high
  frame rate releases are wanted for, the note says it's most likely made up from the film's 24
  and may stutter, with a link for admins to search for another release, and Manage's health
  lists it. Apps get it as `high_frame_rate` (`{fps, allowed}`) on `GET /api/v1/movies/{id}`.
- Each movie's Manage page has a switch to allow releases at a high frame rate for that film,
  for films really made so; `GET /api/v1/high-frame-rate-films` and
  `PUT /api/v1/high-frame-rate-films/{tmdb_id}` do the same for apps.
- **Compress** on the Make room page: a title's H.264 (or older) video files, Dolby Vision
  aside, converted to HEVC one at a time while nothing else is converted, on the GPU when it
  works, audio, subtitles and fonts copied and HDR kept. A copy takes its file's place (as
  `.mkv`, keeping watching progress) only if it plays as long with the same tracks and is at
  least a tenth smaller; the old file goes to the trash for 30 days. The page lists
  compressions under way and what they've freed.
- **Make room page** in Manage's Movies, Series and Anime: the service's suggestions, the
  strongest first, with what each would free and why, ticks to choose several and the space
  they'd free together. **Move to trash** removes a title: every file in its folder goes to
  the library's trash for 30 days, where Replaced files can put each back, and a wanted title
  stops being monitored so it isn't downloaded again. Swapping and compressing are listed but
  not available yet.
- **Make room suggestions** (`GET /api/v1/admin/make-room`, admins): movies and series to
  delete, swap for a smaller release, or compress, the strongest first, each with the space it
  would free and why, and the total. Nothing anyone is watching, has on their list or requested
  lately is suggested; a major studio's titles are suggested less (Settings → Make room adds
  studios to the built-in list). Suggestions only: acting on them comes later.
- Titles' companies from TMDB (studios and networks), kept with their details; titles fetched
  before are asked for theirs once.
- **Swap for a smaller release** on the Make room page, for titles on the wanted list: a
  movie, or each episode file of a series, is searched slowly (one search at a time, at least
  15 seconds apart, an indexer at its limit left out for an hour) for a release at most 1080p
  and clearly smaller (at most three quarters of the copy and 4.5 GB an hour). The best is
  grabbed, and the usual check and replace puts the old file in the trash once the new one
  plays as long. The title stops being monitored, so nothing upgrades it back. The page lists
  swaps under way, and says when downloads are off and swaps wait.
- Downloaded trailers play wherever a trailer in a title's folder does: in the Watch home's
  hero (`trailer.source` is `downloaded`) and first in the title's extras, as "Trailer", when
  its folder has none. Each plays through the file routes by its id, held to the same rules as
  an extra: seen by whoever may see its title, converted for a player that can't play it.
- **Trailer downloads** (off by default): each movie's, series' and anime's trailer, picked
  from TMDB's list of its videos (official, in the title's own language, then the metadata
  language, then English), downloaded once from YouTube by a new trailer downloader
  (`compose.trailers.yaml`, the `-trailers` image) that runs behind `compose.soulseek.yaml`'s
  VPN and won't start without it. Converted once on the GPU to HEVC (HDR kept) unless it's
  already H.264 or HEVC, at most the quality set in Settings (4K, 1080p or 720p), and kept in
  the config folder while the title is in the library; a title with a trailer in its folder
  gets none. Progress shows in Tasks. Playing them comes in a later change.
- The web player draws styled ASS/SSA subtitles as they were made, with their signs, placement,
  fonts and karaoke, over the video, instead of their WebVTT version. It uses JASSUB (libass in
  WebAssembly), served by Melete with the fonts the video carries; nothing is fetched from
  anywhere else. Where a browser can't draw them, the WebVTT version shows, as before.

### Changed

- An ASS/SSA file beside the video comes back from its `ass_url` in UTF-8, so players whose
  libass can't convert text encodings can read it. A file in another encoding (Windows-1252,
  Shift_JIS…) is converted once, read the way the WebVTT version reads it, and cached until the
  file changes; a UTF-8 file is still sent byte for byte, less a byte-order mark. Styles and
  override tags are untouched. A file whose encoding can't be told for sure is sent as before.
- A request's download progress moves every few seconds: Deluge is asked every 5 seconds while
  something is downloading (every minute otherwise), and at once when a download starts.
- A title's own poster and backdrop (`poster.*`, `fanart.*` in its folder) are cropped to the
  shape of their kind, 2:3 and 16:9, around the picture's subject, so an image of another shape
  never comes out stretched or letterboxed. They get new artwork URLs at the next scan, so apps
  fetch them again.
- The web player has its own controls over the picture, in full screen too: the seek bar with
  its previews and chapters, play, back and forward 10 seconds, the sound, the time, panels for
  Subtitles, Audio and Settings (speed, chapters), picture in picture and full screen. They fade
  while the video plays and come back on any movement, touch or key. The pickers and the Full
  screen button under the video are gone; a phone shows what fits.
- **Add new says which albums Soulseek's users share.** In Manage → Music → Add new, while
  slskd is set up, the one Soulseek search made when typing stops now serves albums as well as
  songs: each of MusicBrainz's albums that users share as a whole album folder says by how
  many and in which formats, and the Albums list is then ranked by how close each is to the
  words, as Songs is. Only albums MusicBrainz knows are listed, and adding one works as before.
  Only the words go to slskd. For the apps, `POST /api/v1/requests/soulseek/candidates` (admins)
  takes the words and MusicBrainz's albums for them, and answers Soulseek's songs and the albums
  its users share, from one search.
- In a browser that can't draw ASS/SSA itself, choosing an ASS/SSA track converts the video so
  the server can draw a styled one into the picture (`renders_ass: false`), instead of showing
  only its words. Browsers that draw ASS ask for nothing new, so changing subtitles doesn't
  restart their conversion.

### Removed

- **Motion covers made from still covers**, and their renderer (`compose.motion.yaml`, the
  `-motion` image): they rarely looked right and took space. The videos made are deleted from
  the config folder on the first start, and their records with them. Gone from the API:
  `/api/v1/music/motion-covers`, `/api/v1/music/motion-covers/status` and albums'
  `motion_cover_generation`; the Motion covers setting and task. An album's own motion cover,
  from its folder, is still given as `motion_cover`. To tidy up: take `compose.motion.yaml` out
  of `COMPOSE_FILE`, remove the `MELETE_MOTION_*` lines from `.env`, and delete the motion jobs
  and models folders.

### Fixed

- AI picks, search by description and music by description could come back empty with a model
  that thinks before answering: its thinking used up the room left for the answer. Melete now
  asks OpenRouter for no thinking (kept low for a model that can't turn it off), leaves more
  room, and an empty answer is logged with the model OpenRouter used and why it stopped.
- An indexer that answers a web page where its feed should be is now reported with what the page
  says ("the indexer answered a web page, not a feed: Feed disabled") instead of an XML parse
  error. AnimeTosho's feed answers this way since it was turned off.

## [0.4.0] - 2026-11-02

### Added

- Four more rows on the Watch home and in `GET /api/v1/home`: **New episodes** (shows whose
  next episode came in during the last two weeks, after you last watched them; they leave Next
  up while they're new), **Next in the collection** (the next film of a collection you've
  started), **Highly rated, not seen yet** (titles TMDB scores 7.5 or more, in genres you watch)
  and **Watch again** (what you finished more than six months ago). TMDB's score is now kept
  with each title's details; titles fetched before get theirs once, in the background.
- The Movies, Shows and Anime pages have their own "Because you watched" rows, from the titles of
  that kind you finished, and keep "Featured for you" and your rows to that kind. Apps get the
  same with `GET /api/v1/home?kind=movies`, `shows` or `anime`.
- **Profile pictures.** Everyone can upload their own on Your account, or choose one from a
  gallery: Melete's own pictures (`avatars/`), then a folder on the server the household fills
  (`compose.avatars.yaml`, `MELETE_AVATARS_DIR`), which jf-avatars' community collections fit as
  they are. It shows beside your name in the header, and the apps get it as `avatar_url` on
  `/me`, the users list, the user directory, each person in the household's listening and each
  member of a listen-together session.
- **Music by description, with the server's OpenRouter key.** `POST /api/v1/ai/music/search`
  turns a phrase such as "upbeat rock from the nineties" into filters (genres the library has,
  a year range, words to search for, liked only, an order), and `POST /api/v1/ai/music/mix`
  turns a mood into smart-playlist rules in Aoide's own format, with the names it mentioned and
  each rule left out with its reason. The model never picks tracks: the apps run the filters and
  rules against the library themselves, so they no longer need an OpenRouter key of their own.
  What goes to OpenRouter: the words typed and the names of up to 300 of the genres the asker
  may see. Each call counts as one of the user's 30 AI searches an hour.
- Manage → System → Tasks shows making motion covers and splitting tracks into parts for the
  Auto DJ: how far each has got ("making motion covers: 120 of 840") while it works through the
  library, and how the run went once it has caught up.
- `compose.libretranslate.yaml` and `compose.flaresolverr.yaml`: a LibreTranslate for lyrics and
  a FlareSolverr for trackers behind a browser check, each run beside Melete by adding its file
  to `COMPOSE_FILE`, with Melete pointed at it. Neither publishes a port.
- Aoide playlists can hold songs that aren't in the library yet. Such an item is pending: it
  names the song and the request that will bring it, and once the song arrives Melete swaps the
  track in, in the sync log, so every device just syncs it. A playlist import can make the
  playlist too (`make_playlist`): every track goes in, in order, those the library has as they
  are (and they aren't asked for), the rest pending on their requests, or on none with why when
  MusicBrainz had nothing that fits. The import says which playlist (`playlist_id`) and how many
  tracks were in the library already (`in_library`). `GET /api/v1/playlists/{id}` and the web's
  playlist page show a pending song with how its request stands.

### Changed

- **Add new finds songs on Soulseek beside MusicBrainz.** In Manage → Music → Add new, while
  slskd is set up, Soulseek is searched for the same words once typing has stopped (for 1.2
  seconds, and 3 letters or more), not only when MusicBrainz finds nothing. MusicBrainz's
  results show as soon as they come; Soulseek's songs join the Songs list when they arrive and
  the list is ranked by how close each song is to the words, with a MusicBrainz or Soulseek
  badge on each. Only the words go to slskd, as before. For the apps, every search result now
  has a `closeness` (0 to 100), and `GET /api/v1/requests/soulseek/candidates` (admins) gives
  Soulseek's songs as search results with theirs, so the two can be mixed.
- "Because you watched" shows up to three rows even when a title you finished recently has
  nothing like it in the library: it looks further back instead.
- The Watch home's previews play at full quality. A trailer in the title's folder is used only
  when it's at least 1080p (or as sharp as the title itself); otherwise the hero plays a clip of
  the title. The web plays either as the player would (the file as it is, its video copied, or
  converted at its own height) rather than converted to 720p.
- Motion covers are made up to 1440 pixels (was 1080), sharp across a phone when an app shows
  them full width at the top of its player. Existing ones are made again in the background, one
  album at a time.

- **Starting Melete doesn't scan the libraries.** A new install waits for Scan all now (Settings,
  Libraries), so you can check the folders first; after that, scans follow the schedule counted
  from the last one, so a restart scans only when a scheduled scan came due while Melete was
  down.

### Removed

- **Trailers online.** The setting, the trailers fetched from TMDB's video lists and played
  through YouTube's player, and `/api/v1/movies/{id}/trailer` and `/series/{id}/trailer` are
  gone, and the video lists kept for them are deleted. Trailers in a title's folder still play
  on its page and in the hero, and the hero's `trailer` is only ever `folder` now.

### Fixed

- `GET /api/v1/ai` (whether AI is on) answers through every way in, so a music app on a way in
  without video can offer music by description and mood mixes.
- Setting a playlist's picture from a sandboxed browser said "Melete didn't answer": the browser
  lost sight of the file while sending it. The page now reads the picture as soon as it's
  chosen and says plainly when it can't, and sends it as the type its bytes are, so a PNG named
  ".jpg" is taken.
- HEVC from an MP4 that keeps its parameter sets only in the stream (often tagged `hev1` or
  `dvhe`) is no longer copied: the copy's sample entry listed none, which Apple's players may
  refuse. The probe now notes such a stream (`parameter_sets_in_stream_only` on the file's
  video), copy mode refuses it with "ask for hevc or h264", and the web player converts it
  instead. HEVC MP4s probed before are probed again. Matroska files copy as before.

## [0.3.2] - 2026-11-02

### Changed

- **The motion cover renderer and the stem separator are published with each release**, as
  `ghcr.io/virel0/melete:<version>-motion` and `:<version>-stems`, and `compose.motion.yaml` and
  `compose.stems.yaml` run those. Turning motion covers or the Auto DJ on is now adding the file
  and its folders in `.env` and restarting, with no image to build. `MELETE_MOTION_IMAGE` or
  `MELETE_STEMS_IMAGE` names another, such as one built from `motion/` or `stems/`.

### Fixed

- **Soulseek found nothing, for anything.** Every search gave up 10 milliseconds after it started:
  slskd takes its search timeout in milliseconds, though its API docs say seconds, and Melete
  sent 10. Searches now wait 10 seconds after the last answer, as meant.
- Indexers are asked for a compilation by its title alone (without "Various Artists" and the
  bracketed part), so a soundtrack's torrents can be found.
- A feed with no API key that turns Melete away (HTTP 401 or 403), as AnimeTosho's does, is asked
  again through FlareSolverr when one is set up. Feeds with a key never go through it.

## [0.3.1] - 2026-10-31

### Fixed

- Soundtracks and other compilations weren't found on Soulseek: every word of "Various Artists"
  and the album's bracketed part had to be in a folder's name. When Soulseek answers nothing,
  it's now asked again without them, and a compilation's folder may name no artist as long as
  its whole title is there. Songs get the same second try.

## [0.3.0] - 2026-10-31

### Upgrading from 0.2.0

Nothing to do: no database changes, no new settings. Apps that ask for converted video keep
getting what they got before unless they use the new fields below.

### Added

- **Copy mode keeps what the player can take.** A transcode with `video_codec: copy` can list the
  audio codecs the player takes (`audio_codecs`: `aac`, `ac3`, `eac3`, `flac`, `alac`) and whether
  it shows Dolby Vision (`dolby_vision`). Audio it takes is copied unchanged, so E-AC-3 keeps its
  Atmos. Lossless audio it can't take (TrueHD, DTS-HD MA, PCM) becomes FLAC or ALAC instead of AAC,
  and Dolby Vision profile 8 is labelled as Dolby Vision instead of HDR10.
- **Playlist pictures from the web and the API.** A playlist's owner sets or removes its picture on
  the playlist's page (Picture, beside Rename and Delete), or with `PUT` and `DELETE` on
  `/api/v1/playlists/{id}/image`. It reaches the Aoide apps through sync, as a rename does.

### Changed

- **The Watch home's hero plays previews.** A pick plays its trailer when its folder has one (converted
  when the browser can't play it as it is), and otherwise 40 seconds of the title itself, muted,
  from where you left off or a little way in. Conversions are only asked for on the home network,
  and a preview never counts as watching. The hero no longer uses YouTube. The setting is now
  called "Play previews on the Watch home".
- **Going back plays at once.** Up to ten minutes (at most a gigabyte) of converted video stays
  behind where you are, so seeking back doesn't restart the conversion. Copy mode also works
  further ahead, so skipping forward within ten minutes finds its part ready.
- A download whose files are copied and being checked against its title says "Checking it's the
  right title" instead of still showing the copy's progress.

### Fixed

- The hero showed YouTube's player error instead of a trailer: YouTube's player won't play
  without a referrer, which Melete's pages never send.
- Dolby Vision profile 5 copied as it is was labelled as Dolby Vision without the configuration
  record players need, in conversions and offline copies.

## [0.2.0] - 2026-10-31

### Upgrading from 0.1.0

- **Back up `secrets.key`.** On its first start 0.2.0 creates `secrets.key` in the data folder
  and seals every stored secret with it (API keys, passwords, two-factor secrets, links that can
  carry a tracker passkey), including inside the existing backup copies. Backups copy only the
  database, so keep a copy of `secrets.key` somewhere safe apart from them: without it Melete
  won't start, and the way back is putting the key back or clearing and re-entering those
  secrets (`melete secrets clear`).
- **GPU transcoding needs `compose.nvidia.yaml`.** `compose.yaml` no longer reserves a GPU. Add
  `compose.nvidia.yaml` to `COMPOSE_FILE` in `.env`, or Melete transcodes on the CPU.
- **The image comes from `.env`.** `compose.yaml` runs `${MELETE_IMAGE:-ghcr.io/virel0/melete:0.2.0}`;
  building from source is `compose.build.yaml`. Undo any local edit of `compose.yaml` before
  pulling, and set what you need in `.env` or `compose.local.yaml` instead.
- **Settings in `.env.example` are now commented out.** A value in `.env` locks a setting in the
  web UI; remove lines such as `MELETE_MUSICBRAINZ` or `MELETE_LYRICS` from `.env` to manage them
  in Settings.
- `MELETE_USER` runs the container as another uid (for example `1000:1000`, to match an existing
  library's owner).

### Added

- **Two-factor sign-in** with an authenticator app (TOTP), optional for every user, set up from
  Your account with a QR code. Quick Connect, OpenID Connect and API keys are unaffected;
  `melete user reset-password` can remove it.
- **The Watch home:** "Because you watched" rows, AI picks ("Featured for you", off by default,
  through the existing OpenRouter key), and the hero playing a pick's trailer. "More like this"
  on a title's page. Auto-play of the next episode and its countdown as a per-user setting.
- **Never importing a fake:** a download's running time is checked against TMDB before anything
  is placed, a film's releases wait until it can be out in that form (a minimum availability per
  profile), and an admin can set aside a wrong file Melete imported ("Wrong file?", to the trash).
  After three failed checks for a title, its automatic searches stop and health says so.
- **Manage:** Monitor on a title that's only in the library, Select all with bulk monitoring, live
  word-based search in Add new (with songs, and a Soulseek fallback for music), separate quality
  profiles for Series and Anime, TMDB matching as its own task with health findings.
- **Downloads:** copying progress ("Copying home: 1.2 of 4.3 GB"), an option to remove imported
  torrents from Deluge, imported titles matched at once instead of showing up grey, and requests
  given their service's only profile (or a health note asking for one).
- Seek-bar previews at 320, 480 or 640 pixels wide.
- Progress lines for long background jobs, and the files a scan couldn't parse, named once each.
- Albums can be liked. An album's like is a sync record of its own (`album_likes`), so it
  reaches Aoide's apps the way a song's does. The web has Like on an album's page, a heart on
  every album card in Listen, and a Liked albums page. A liked album stays liked when a rescan
  gives it a new id, as on the devices.
- Ctrl+K search finds artists and songs. A song opens its album with the song picked out.
- `q_in=track` on `GET /api/v1/music/tracks` matches a track's own title and artist only.

### Changed

- Watch lists Movies, Shows, Anime, in its sidebar and on the home.
- Settings: what needs TMDB sits under TMDB, a setting locked by `.env` names its variable and the
  way out, and only real outside services offer a Test.
- The default log leaves out the tag reader's per-file warnings, with one summary line a scan.

### Fixed

- Signing in no longer fails with "database is locked" during a large first scan.
- Soulseek works with a ReadWrite key; a Torznab feed without a key is asked without one, and a
  refusal is blamed on the key only when the feed says so; the FlareSolverr check accepts
  compatible solvers such as Byparr.
- A title taken off the list can be asked for again.
- The Aoide import no longer stops at a playlist that was exported to Jellyfin.
- Settings fit a phone's width.
- The web player no longer shows "null" beside Full screen for a movie or an episode without a
  neighbour, nor does the music queue, the AI search or a Soulseek download's Remove.
- Double-clicking the picture takes the player full screen, and the video's own full-screen
  request hands over to the player's stage, so Skip and the next episode come along.
- Manage's library pages show each title's own poster, as Watch does, and an album cover for
  each artist, instead of empty boxes.
- An artist with some albums tagged with MusicBrainz ids and some not is listed once. Their old
  address and pins lead to the artist they joined.
- Matching moved and renamed files after a scan finds them by the movie and episode indexes,
  rather than comparing each new file with every file in its library.
- An album tagged with a MusicBrainz release that has since been merged into another matches
  the surviving release, instead of every lookup failing with "answered 301".

### Security

- Stored secrets are sealed at rest (AES-256-GCM) with a key kept outside the database.
- The SFTP library (russh) is updated to 0.65 for its advisories; none of them was reachable from
  Melete, which only signs in to the pinned seedbox with a password.

## [0.1.0] - 2026-10-29

The first release.

### Added

**Libraries and metadata**
- Movies, series (with an anime or kids category) and music libraries, adopted in place from
  read-only mounts: nothing renamed, moved or deleted. Scans on a schedule, after imports, on
  request, and optionally when a folder changes.
- Strict TMDB matching, matching by hand, metadata in a chosen language, textless backdrops,
  logos, cast, crew and collections, age ratings by a chosen country's system.
- `.nfo` files, local artwork, extras and renamed folders read as they are.
- Music tags read in-process, optional MusicBrainz matching, Cover Art Archive covers, cover
  colours, multiple artists per track, classical music by composer and work, Spatial Audio files.

**Playing**
- Direct streams with byte ranges, and HLS conversion with ffmpeg on the CPU or an NVIDIA GPU,
  with a fallback to the CPU and a limit on conversions running at once.
- Subtitles as WebVTT or burned in, subtitles that aren't UTF-8 converted, optional subtitles
  from OpenSubtitles, and per-user audio and subtitle languages.
- Watch progress, Continue watching, Next up, My List, a calendar, chapters, optional intro and
  credit detection, seek-bar previews, offline copies and trailers.
- Music streaming with conversion for the device, gapless information, play history, likes,
  playlists, pins, a Home view, ambient mixes, listening together, and what the household is
  listening to (each user's choice).
- Lyrics from `.lrc` files or LRCLIB, lyrics search, translation through LibreTranslate, and
  pronunciation in Latin letters.
- Audio analysis in the background (bounds, loudness, tempo, beat grid, key, arrangement), Next
  and Discover for the music app, and an optional Auto DJ using an optional stem separator.
- Optional motion covers made from albums' still covers.

**Getting more**
- Wanted lists for movies, series, artists, albums and songs, imported from Radarr, Sonarr and
  Lidarr or added by hand, with monitoring by season and episode.
- Quality profiles and custom formats, imported and editable, and music quality profiles.
- Indexers imported from Prowlarr, added by hand as Torznab, or built in as presets; searches
  with every decision stored and shown; RSS sync, upgrades, cutoff unmet, Search all missing, a
  blocklist, and import lists from TMDB, IMDb and Rotten Tomatoes.
- Downloads through Deluge on a seedbox, copied home over SFTP with a pinned host key and
  imported into the right folder; replaced files go to a trash for 30 days. Soulseek through
  slskd for albums and songs. Playlist imports as song requests.
- Requests for everyone signed in, with approval, progress of each title, and a history of each
  title.

**Web UI and API**
- A web UI built into the binary, in three sides: Watch, Listen and Manage.
- The `/api/v1` API with its OpenAPI contract, Aoide's `/aoide/*` sync endpoints, and live
  updates as Server-Sent Events.
- Accounts with Argon2id passwords, per-device sessions, scoped API keys, Quick Connect,
  optional OpenID Connect sign-in, per-user libraries and highest age rating.
- Ways in: what each network may reach, by the address connections come from, with a bitrate
  limit per way in.
- Outside services set up and tested from the web UI, each off by default and saying what
  leaves the server.
- Admin status: health of every service, disk space, diagnostics reports from apps, and a speed
  test.

**Operations**
- One Docker image with ffmpeg, a read-only root filesystem and no capabilities; optional
  compose files for slskd behind a VPN, the stem separator and the motion cover renderer.
- Database backups before migrations, daily and by hand, and `melete restore`.

<!--
Compare links. After the first release, the pattern is:
[Unreleased]: https://github.com/Virel0/Melete/compare/vX.Y.Z...HEAD
[X.Y.Z]: https://github.com/Virel0/Melete/compare/vW.V.U...vX.Y.Z
and for the first release:
[0.1.0]: https://github.com/Virel0/Melete/releases/tag/v0.1.0
-->
[Unreleased]: https://github.com/Virel0/Melete/compare/v0.17.0...HEAD
[0.17.0]: https://github.com/Virel0/Melete/compare/v0.16.1...v0.17.0
[0.16.1]: https://github.com/Virel0/Melete/compare/v0.16.0...v0.16.1
[0.16.0]: https://github.com/Virel0/Melete/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/Virel0/Melete/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/Virel0/Melete/compare/v0.13.1...v0.14.0
[0.13.1]: https://github.com/Virel0/Melete/compare/v0.13.0...v0.13.1
[0.13.0]: https://github.com/Virel0/Melete/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/Virel0/Melete/compare/v0.11.2...v0.12.0
[0.11.2]: https://github.com/Virel0/Melete/compare/v0.11.1...v0.11.2
[0.11.1]: https://github.com/Virel0/Melete/compare/v0.11.0...v0.11.1
[0.11.0]: https://github.com/Virel0/Melete/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/Virel0/Melete/compare/v0.9.5...v0.10.0
[0.9.5]: https://github.com/Virel0/Melete/compare/v0.9.4...v0.9.5
[0.9.4]: https://github.com/Virel0/Melete/compare/v0.9.3...v0.9.4
[0.9.3]: https://github.com/Virel0/Melete/compare/v0.9.2...v0.9.3
[0.9.2]: https://github.com/Virel0/Melete/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/Virel0/Melete/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/Virel0/Melete/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/Virel0/Melete/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/Virel0/Melete/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/Virel0/Melete/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/Virel0/Melete/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/Virel0/Melete/compare/v0.3.2...v0.4.0
[0.3.2]: https://github.com/Virel0/Melete/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/Virel0/Melete/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/Virel0/Melete/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Virel0/Melete/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Virel0/Melete/releases/tag/v0.1.0
