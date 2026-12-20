Decision: OPDS 1.2 (Atom) catalogues are served at `/api/v1/books/opds/v1.2/` (`catalog.xml`, `publications.xml`, and `search.xml`, an OpenSearch description), listing exactly what the 2.0 catalogues list, in the same order and pages, from the same query. Search is offered both as the OpenSearch description and as an Atom link with a `{searchTerms}` template. An entry's id is `urn:isbn:…` when its ISBN is known, else one made from the edition's number.

Why: many e-readers still read only 1.2, and two catalogues that list different things would confuse anyone with both. Readers differ in which form of search they follow, so both are given.

Date: 2026-12-19
