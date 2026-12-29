Decision: After the usual 32 seconds, let a direct preview keep loading its opening
metadata while the browser reports progress within the last four seconds. Check
again every four seconds, up to 96 seconds from the start of the wait. Keep the
normal retry budget. Do not extend the wait for a seek or a later playback stall.

Why: A long MP4 can have several megabytes of metadata before the first frame.
Restarting a healthy transfer at the same point each time can keep that frame
out of reach indefinitely. The browser can report progress before it knows the
duration or has playable frames. This signal stays in the page. The time limit
bounds the wait even if progress never leads to a frame.

Date: 2026-12-28
