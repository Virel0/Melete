Decision: For completed previews over 256 KiB, request a 64 KiB SFTP
payload plus 13 bytes of DATA framing. Use up to 24 reads in flight
after the initial probe. Keep the existing SFTP settings for short
ranges, sources requiring piece checks and normal imports.

Why: The SFTP client waits for the entire reply before handing bytes
to the HTTP reader. The HTTP opening block is 64 KiB, but the default
SFTP probe can fetch almost 256 KiB before a player gets any data.
Matching these sizes lets a slow connection deliver the opening sooner.
A 1.5 MiB queue keeps more data in motion on longer links than a 1 MiB
trial while staying below the previous roughly 2 MiB in flight. More
requests can cost CPU. Very fast distant servers may still see a lower
transfer rate. The server may negotiate a smaller packet.

Use the existing range parser to choose the setting. Keep the pinned
handshake, authorization checks and per-request lifetime. No connection
sharing, persistent cache or new background task.

Date: 2026-12-26
