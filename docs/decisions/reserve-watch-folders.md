Decision: Reserve a path component named melete-watch- followed by
exactly 32 hex digits for streaming. Keep ordinary imports, Downloads
previews and general leftover cleanup out of these folders even after
a restart or when previews are disabled.

Why: Deluge can keep a torrent after Melete forgets a viewing session.
A normal grab can encounter it as a duplicate. Check the destination
of the exact hash Deluge reports before following a duplicate, and
check the requested hash before submitting when previews are enabled.
An absent, malformed or unrelated reply cannot authorize adoption.
Recheck saved destinations and relative file paths before copying.

A reserved name alone grants no access or deletion rights. This rule
introduces no watch-only submission, ticket, cleanup or write endpoint.

Date: 2026-12-23
