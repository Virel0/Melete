Decision: The Downloads list offers playback only for eligible movie and series
downloads. It checks eligibility locally. The server looks up the video choices on
request, and the player opens only after the administrator picks a file.

Why: Refreshing the list every ten seconds should neither poll the download server
for filenames nor interrupt a video. Leaving the page or losing eligibility releases
the player. Keeping playback separate from the import queue leaves scheduled work alone.

Date: 2026-12-23
