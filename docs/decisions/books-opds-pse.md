Decision: the OPDS 1.2 catalogues offer each comic whose pages all have their size as an OPDS-PSE stream (`/api/v1/books/opds/editions/{id}/pages/{pageNumber}?width={maxWidth}`, pages from 0), drawn and cached as the reader app's pages are, with `pse:lastRead` (from 1) and `pse:lastReadDate` taken from the person's place in the reader app. Folders of images, which have no one file to download, are listed in the 1.2 catalogues with their stream only; the 2.0 catalogues, which have no page streaming, don't list them.

Why: page streaming lets an e-reader read a comic without downloading the whole archive, and is the only way to read a folder of images over OPDS. The page is the same as the reader app's, so a place moves between them, and an entry with nothing to open isn't listed.

Date: 2026-12-19
