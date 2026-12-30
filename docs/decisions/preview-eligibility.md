Decision: Return 422 for a preview conversion when a successful probe
with the expected schema shows that the file is unsupported. Return
504 on a probe or conversion deadline. Keep 502 for other failures,
including an unreadable report or schema mismatch. Recheck the login
before reporting the result. Where the browser exposes the status,
explain 422 and 504 using fixed text and leave direct playback up to
the viewer. Do not have hls.js repeat a playlist request after 504.
A segment that times out is still retried.

Why: The helper copies the audio of a remote preview. A surround track
or an audio tail beyond the supported limit cannot be fixed by retrying.
A failed probe cannot establish that the file is unsupported. Retrying
a timed-out playlist can read the same metadata twice. One slow segment
in the middle of a video says nothing about the rest, and ending there
would lose the viewer's place. The response needs no track details, file
name or helper output.

Date: 2026-12-29
