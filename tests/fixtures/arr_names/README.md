# Release names from Sonarr and Radarr

Sonarr and Radarr have spent years collecting release names their readers got wrong. These are
the names in their tests of episodes, seasons, titles and years, and what Melete reads in each
(`src/release/arr_names.rs` checks them).

- `same.tsv`: names Melete reads the way they do.
- `differs.tsv`: names it reads another way on purpose: their reading, then the reason.

Each row is a name, then the title, year and episodes Melete reads. `S1 E1-2` is episodes of a
season, `S1-3` whole seasons, `S1 part 2` part of a season, `#5` an episode counted through the
whole show, and `-` nothing.

| Reason | Why |
|---|---|
| `date` | Dates are read year first; daily shows aren't matched to episodes yet |
| `bare` | A number with no marker may be the title's ("Room 104", "Mob Psycho 100") |
| `part` | "Part 2" and "5of9" may be a film's; nothing says it's an episode |
| `season` | The season in the name numbers the episode, so it's read rather than left in the title; a full number is read before the count through the whole show |
| `slash` | Names on both sides of a "/" stay together; only "|" separates names |
| `script` | A name in another script, and the marks around it, stay part of the title |
| `lang` | A marker in a language Melete doesn't read |
| `list` | Seasons or episodes named one by one are only the ones named |
| `dailyno` | Read by its episode's number |
| `one` | A single digit counts only between dashes |
| `noyear` | A film with no year in its name is never taken, so its title isn't cleaned further |
| `glued` | Nothing separates the title from the season |
| `unclear` | Which episodes it holds isn't clear, so none are claimed |
| `code` | A broadcast date before the title stays part of it |
| `year` | A year after the tags, or before 1900, isn't read |
| `mark` | Openings, endings and part-numbered specials aren't episodes; their word stays in the title |
| `group` | A second group or a site before the title stays part of it |
| `number` | The same episode in another numbering, or both numbers kept |
| `before` | A language before the year stays in the title ("The Good German 2006") |

## Credit

The names and the readings expected of them come from the tests of
[Sonarr](https://github.com/Sonarr/Sonarr) at `47a64489a6ae17e73057a2b7b5fb7970b8b16323` and
[Radarr](https://github.com/Radarr/Radarr) at `ed3c9a2f99dd2aa2f022df502be1a8bacaa77bc9`
(`src/NzbDrone.Core.Test/ParserTests`), © their contributors, under the GNU General Public
License, version 3.
