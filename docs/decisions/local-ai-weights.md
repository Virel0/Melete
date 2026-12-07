Decision: Models Melete runs or ships (docs/LOCAL-AI.md) use weights under a permissive licence only (Apache-2.0, MIT, BSD, CC-BY, CC0), checked like a dependency before use, and a model the project trains is trained on data under such licences. Weights that forbid commercial use or add use restrictions aren't used, however good. Every model a server uses is published by the project itself, from the same place as Melete, with its checksum, its licence and its attribution; a server never downloads a model from anyone else. OpenRouter stays as it is, an option an admin turns on.

Why: Melete is open source and runs on servers its users own; a model under a non-commercial or use-restricted licence would put terms on them that the rest of Melete doesn't, and the same rule already holds for its libraries. Publishing the models from the project means a server trusts no one new for them, and the files it runs are the ones the project tested.

Date: 2026-12-07
