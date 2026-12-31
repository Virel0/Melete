Decision: Expose short-lived piece deadlines through an optional Deluge
daemon plugin. Keep the plugin separate from the Melete server build.

Why: Deluge's standard Web API offers file and torrent options. Scheduling
specific pieces needs access to the torrent handle inside the daemon.
Restrict the RPC to administrators, verify the folder and file, and expire
each request so an interrupted client cannot hold a window indefinitely.

Date: 2026-12-22
