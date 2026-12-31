Decision: What reads input from strangers is fuzzed: each reader is a function in `src/fuzz.rs`,
fed a few thousand fixed, changed inputs by the tests on every change, and by libFuzzer for longer
once a week. The fuzzer is Melete's own binary built with `--features fuzzing`, not a second crate.

Why: Files and answers from strangers are the likeliest way in, and nobody thinks of every way one
can be broken. A separate crate would need Melete's readers to be a library or copied. Fixed inputs
keep the checks on a change fast and the same each time; new ones are looked for where nobody waits.

Date: 2026-12-31
