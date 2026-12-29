Decision: Show brief piece updates during direct watch-only playback.
On first Play, follow one private event stream for the selected video.
Show a waiting message only when a requested piece is still unavailable
after the normal checks. Report recovery only when the replacement bytes
pass the original piece digest. These are recent outcomes for the video.
A read ahead of the playhead can also find a gap.

Why: Buffer depth describes what the browser can play. It cannot tell
whether Melete had trouble verifying bytes. Distinguish a retry after a
missing server reply from waiting for media. Do not infer peer health
or availability from either signal. Playback and its retry budget do
not depend on the observer. If the observer disconnects, close it and
continue with the browser's own buffer and connection messages.

Only the original uncapped admin login can observe a watch-only choice.
Recheck the login, selection and ticket before sending a label. Coalesce
nearby outcomes, send no initial value and never replay an earlier
session. The two labels carry no names, paths, hashes, positions or
source details. As with playback itself, the server and any proxy can
see the opaque selector and request timing. Keep the response private
and uncached. Do not write a viewing history.

There are four observer slots, separate from playback, with one per
selection. Recheck the login locally every 15 seconds while quiet so a
revoked login releases its slot even if no further piece arrives.
Nothing contacts the seedbox or keeps an idle stream alive
for an observer. Close it when the viewer leaves or ends the preview.

Date: 2026-12-28
