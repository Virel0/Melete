Decision: One search finds everything: the header's bar and the Search page look among films and
shows, people, collections, music, playlists, books and comics, Melete's pages and, for admins,
every setting by its name, and order what's found by how closely its name fits what's typed, not by
its kind. What isn't in the library is looked for on the Search page after what is: films and shows
on TMDB, music on Deezer or MusicBrainz, books on Open Library and manga on MangaUpdates, each only
while an admin has that service on. It happens by itself, once typing pauses, only while discovery
(`MELETE_DISCOVERY`, off by default) is on; otherwise a button does it. The bar asks TMDB alone,
and only while discovery is on. Settings and pages are matched in the browser. What leaves the
server: the words typed, to those services, which see the server's address.

Why: Someone looking for something shouldn't have to know which list it's in, or whether it's here.
Sending what's typed outside stays tied to the one setting that already allows it, so a search of
the library still sends nothing out unless an admin chose that or someone presses a button.

Date: 2026-12-31
