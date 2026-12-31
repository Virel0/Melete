### Fixed

- A foreign dub is recognised in many more names ("2019.Danish.1080p", "Kapitel.Eins.German",
  "DUB-PL"), so it's no longer taken for the original language, and "German Dubbed" is no
  longer read as an English dub.
- Cinema recordings named "HDCAMRip", "TSRip", "TCRip" or "PreDVDRip" are no longer taken for
  a television copy, nor a "COMPLETE" season of Blu-ray encodes for a whole disc.
- More ways of writing a quality are read ("BD1080p", "UHDBDRip", "HD-DVD", "AmazonHD"), and a
  "BDRip" with no resolution counts as standard definition.
- The release group is read when an encoder signs inside the brackets, and past what reposters
  add after it.
