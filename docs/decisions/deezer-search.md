Decision: Music to request can be found on Deezer (`MELETE_DEEZER_SEARCH`, off
by default), on a route of its own, `GET /api/v1/requests/search/music`, which
says which service answered. Deezer's order is kept. MusicBrainz is searched
when it's off or Deezer doesn't answer, and always by
`GET /api/v1/requests/search`, as before. Deezer goes through the proxy when
it's switched on there, and then never directly.

What Deezer found is asked for by its `deezer_id` and wanted by MusicBrainz's
id: an album by its title, artist and type when MusicBrainz has just one such,
else by its barcode; an artist only as the one of the name who made at least
two of their albums and a third of those compared, and more than twice as many
as anyone else of the name (an album called only what they are doesn't count); a
song by its recording code when the title and artist fit too, else by title and
artist. An artist or album that can't be told for sure is refused, and nothing
is asked for.

Why: MusicBrainz often answers that it's busy, and doesn't know what's well
known: one of 227 songs called the same is as good as another to it. Deezer
answers in under half a second, the best known first, with no account. Names
alone don't tell two artists called the same apart, and asking for the wrong
one would fetch all their music, so names are never enough by themselves.

Only the words typed and Deezer's ids go to Deezer. Its answers have pictures
too, which are left out: they'd be fetched from its image servers, and nothing
is loaded from outside by a browser.

Date: 2026-12-28
