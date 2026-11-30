# FillerLists anime filler data

`shows.json` and `all.csv` here are [FillerLists](https://fillerlists.com/data)' anime filler
data, exactly as downloaded from `https://fillerlists.com/data/shows.json` and
`https://fillerlists.com/data/all.csv`. They are never edited by hand.

**Licence:** [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/), not Melete's
GPL-3.0-or-later. The credit FillerLists asks for:

> Anime filler data from FillerLists (https://fillerlists.com/data) and its sources, under CC BY-SA 4.0.

FillerLists takes its labels from TVmaze, each show's Fandom wiki and Wikipedia. When this copy
was taken is `updated` in `shows.json`.

## How Melete uses it

Melete compiles both files in (`src/filler.rs`) and reads them at start-up. It never fetches
them while it runs. A show is matched by its TMDB id from `shows.json`. Its episodes, numbered
from the first in `all.csv`, are matched to TMDB's episodes counted the same way, and an
episode's mark is kept only when the two air dates agree.

## Refreshing it

The `FillerLists data` workflow (`.github/workflows/fillerlists.yml`) downloads both files every
week. When `all.csv` changed, it checks that Melete still reads them, then opens or updates a
pull request from the `data/fillerlists` branch. A pull request opened by a workflow doesn't
start CI by itself: close and reopen it to run CI before merging.

To refresh by hand, run the workflow from the Actions tab, or download both files over these
ones and run `cargo test filler::`.
