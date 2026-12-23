Decision: Let the existing opt-in library remux path request a
normalized IDR index and independent MPEG-TS cuts for short M2TS
clips. Require H.264 followed by copied AAC, a matching stored probe
and a source no larger than 12 MiB aligned to 192 bytes. Use the same
authorized reader, deadline, session checks and output bounds.

Why: The ordinary transport index can start well after zero, and a
random access flag alone cannot guarantee a decodable first picture.
Request the helper's explicit `--m2ts-avc` mode for both operations.
An older helper, incompatible audio or failed preflight refuses the
copy request. A client may still request re-encoding. The helper
rereads the clip for each requested cut, so keep larger sources
outside this route.

Check: Generate a short M2TS with B pictures, request its cuts in
reverse order, decode video and audio, then revoke access. Repeat
without the helper to confirm that no copy link is issued.

Date: 2026-12-23
