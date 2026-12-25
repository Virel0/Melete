Decision: For library HLS, let a player explicitly accept copied AVC
with [7.1 AAC](pieria-host-seven-one.md) in fragmented MP4. Set
`avc_fmp4` to true in the transcode request alongside `video_codec`
set to `copy` and `audio_channels` set to 8. The player must still
accept the usual MPEG-TS fallback. The flag has no offline effect.

Why: The MPEG-TS path cannot signal AAC channel configuration 12.
Use the extra format only for an existing eight-channel AAC conversion
with plain 7.1 audio and configured SDR Matroska video. Check the avc1
description and the audio configuration in the initialization map.
Keep the existing reader, access checks, timeout and ordinary plan.
A cue in an open group of pictures can still fail to decode on its own.
The helper rejects such cuts. A failure before native playback leaves
the ordinary playlist available. A failure after playback begins needs
a new playlist.

Check: Run the linked 7.1 fixture test with and without the helper.
Exercise both settings on AVC, seek in reverse order, decode both
tracks and verify playback access is revoked at sign-out.

Date: 2026-12-23
