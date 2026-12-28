Decision: Music found on Deezer that isn't in the library gets Deezer's cover or
artist's picture only with `MELETE_DEEZER_PICTURES` on (off by default, and only
with the search on Deezer on). Each is fetched once by the server and kept,
under Deezer's own hash of it, and is served only to a user a search listed it
for in the last 30 days, 2000 pictures at most. Deezer's image server goes
through the proxy with the rest of Deezer.

Why: Pictures tell two albums or artists of a name apart at a glance. A browser
loading them from Deezer would give it each person's address and what they look
at, so the server asks instead, and an address it gives for a hash can't be
made to fetch anything else.

Date: 2026-12-28
