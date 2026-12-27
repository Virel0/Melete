Decision: On an explicit library copy request, use Pieria for eligible
HEVC M2TS files above 12 MiB through 64 GiB with stereo AAC. Require
a matching fresh probe, a bounded schedule and an hvc1 map with headers
and matching BT.709 SDR, BT.2020 PQ or BT.2020 HLG colour. Keep every
closed group as a separate fragment, including a short final group.

Why: The HEVC player needs a stable initialization map and independently
decodable cuts. Preflight distant cuts under the same deadline as the
first. Keep authorization and source reads in Melete. Older helpers,
Dolby Vision, unknown colour, damaged input and unsupported clocks can
refuse copy. Never retry through an unchecked muxer. A later damaged
group or bitrate spike can still interrupt playback.

Check: Generate a long HDR10 transport. Fetch its map, final, opening and
middle parts and decode each with that map. Check both tracks, revoke
the token and request the map and media again. With no helper, verify
that copy is unavailable.

Date: 2026-12-25
