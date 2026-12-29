Decision: After the viewer selects Choose video on a watch-only stream,
check again after two, four and eight seconds if the server returned an
empty file list. Stop at the first nonempty response or error. Closing
the panel, changing the selection or leaving the page cancels the timer
and any pending lookup. Keep the existing file choice and pause controls.

Why: Deluge may still be preparing the file list when a stream opens.
An authorized empty result can be temporary. Never repeat a submission
or a managed preview request. Only the existing private listing is read.
Deluge can see the extra status checks. As with manual refresh, each
lookup may refresh the stream's idle time. An empty result after the last
check leaves retrying to the viewer. No background polling continues.

Date: 2026-12-28
