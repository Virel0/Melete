# Release names from Sonarr, Radarr and Lidarr

Sonarr, Radarr and Lidarr have spent years collecting release names their readers got wrong.
These are the names in their tests, and what Melete reads in each (`src/release/arr_names.rs`
checks them).

- `same.tsv`: names Melete reads the way they do.
- `differs.tsv`: names it reads another way on purpose: their reading, then the reason.

Each row is a name, then the title, year and episodes Melete reads. `S1 E1-2` is episodes of a
season, `S1-3` whole seasons, `S1 part 2` part of a season, `#5` an episode counted through the
whole show, and `-` nothing.

- `tags_same.tsv` and `tags_differs.tsv`: the same for a name's quality, the languages heard and
  the group. Each row is a name, which of the three it's about and what Melete reads.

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

And for the tags:

| Reason | Why |
|---|---|
| `noresolution` | No resolution in the name: Melete doesn't guess one for a stream or a file's extension, and a Blu-ray counts as 1080p |
| `sd` | A broadcast with no resolution is standard definition |
| `broadcast` | Melete has no separate quality for an untouched broadcast |
| `noepisode` | With no episode or year, what comes before the first clear tag is the title |
| `disc` | A disc's own video with no encoder named is a whole disc |
| `sdtv` | 540p with no source is standard definition television |
| `words` | No tag is clear enough to end the title, or the word isn't one Melete knows |
| `subs` | Those languages, or the fansub group that wrote in them, are its subtitles, not its sound |
| `short` | "Lat", "Tel" and "Geo" may be other words |
| `cat` | "Subs" after the last language makes only that one a subtitle: the others may be dubs |
| `lone` | Which word is the group isn't clear, so none is read |
| `spaces` | A group's name with spaces in it isn't read whole |
| `any` | Any encoder signed there is read, not only known ones |
| `site` | After the tags in brackets, "[YTS.MX]" may be the site |

## Music

`music_same.tsv` and `music_differs.tsv` hold Lidarr's names (`src/music_release/arr_names.rs`
checks them). Each row is a name, what it's checked for and what Melete reads; for `album`,
whether the name is that artist's album, which its last two columns give.

| Reason | Why |
|---|---|
| `words` | What follows the album's title isn't a word Melete knows, so it may be another album's |
| `site` | A site's name right after the title is taken for more of it |
| `noformat` | A name that states neither a format nor a bitrate is "Unknown", not guessed |
| `signs` | "+" after an artist may mean "and": a title that is only signs counts right after a dash |
| `future` | Any year from 1900 to 2099 is read |

## Credit

The names and the readings expected of them come from the tests of
[Sonarr](https://github.com/Sonarr/Sonarr) at `47a64489a6ae17e73057a2b7b5fb7970b8b16323`,
[Radarr](https://github.com/Radarr/Radarr) at `ed3c9a2f99dd2aa2f022df502be1a8bacaa77bc9` and
[Lidarr](https://github.com/Lidarr/Lidarr) at `426e03f08d33ca43d1f8c80e08cc02a4f1fada4c`
(`src/NzbDrone.Core.Test/ParserTests`), © their contributors, under the GNU General Public
License, version 3.
