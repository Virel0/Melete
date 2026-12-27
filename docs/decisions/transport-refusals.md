Decision: Count consecutive HTTP 422 or 502 refusals of the same
numbered fragment within one hls.js load. On the third, try a fresh
H.264 playlist for the current MPEG-TS copy. Keep the earlier paths
for fatal refusals and stuck seeks. Clear the count on a successful
part, a different HTTP error or a reload. Keep only the load number,
fragment number and count.

Why: Melete stops trying a native session after three consecutive
failures. A browser can keep retrying well beyond that point and run
out of playable video. One slow read can still recover. A permission
failure must not count toward a conversion or leave an old refusal
pending. The new playlist request checks access and bitrate again.

Date: 2026-12-26
