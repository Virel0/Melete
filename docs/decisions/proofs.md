Decision: Small decisions that safety rests on are written as functions in files of their own and
proved with the Kani model checker in `proofs/`, on every change: which addresses are private,
which addresses a way in covers, whether a path stays in its folder, and reading bencoded values.
The proofs compile Melete's own files, never copies. One rule for paths (`src/paths.rs`) replaces
the checks written out in each place that takes a path from outside.

Why: Tests try the cases someone thought of; a proof covers those nobody did, and doesn't depend on
who wrote the code or the tests. Only small functions without a database, a network or much text
can be proved in reasonable time, so the rest stays with tests.

Date: 2026-12-31
