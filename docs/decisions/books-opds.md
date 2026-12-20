Decision: OPDS 2.0 catalogues are served at `/api/v1/books/opds/v2/` (`catalog.json`, `publications.json`) with each edition's file and cover at `/api/v1/books/opds/editions/{id}/download` and `/cover.jpg`, behind the reading-key sign-in. A catalogue lists only editions that download as one file a reader opens (a book's EPUB or PDF, a comic's CBZ or PDF) among those the person may see; folders of images wait for OPDS-PSE, and audiobooks aren't listed. Feeds are 50 to a page, links are relative to the feed, "Newest" is by when an edition was first listed, and a search matches its words as they are in titles, series and authors' names.

Why: an e-reader downloads a file and opens it itself, so only files it can open belong in its catalogue. Relative links keep a catalogue working under whatever address or path the server is reached at. Taking a search's `%` and `_` literally means a title with them is found, and a search can't be made to match everything.

Date: 2026-12-19
