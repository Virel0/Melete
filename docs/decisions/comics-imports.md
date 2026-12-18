Decision: A downloaded comic or manga comes home one volume at a time into `Series/Volume NN.ext` in its comics library. If the library already has some of the series, its folder there is used. Only files that are a wanted volume no comics library has are fetched, each in the best-ranked format the release holds it in. A file's volume is read from its name, as release names are ("v03", "Vol. 3") or as the library reads names ("Series/Volume 03.cbz"). A file whose volume can't be told is taken only when it's the release's one comic file and the release's name said one volume. An omnibus of several volumes in one file isn't taken. Each volume is copied under its part name and checked on its own before it's put in place:
- A CBZ's ComicInfo.xml, when it names its series, must name the wanted series (colour words left out on both sides).
- Its Number or its Volume must be the volume, since a manga's Number is often its chapter's.
- Its language must be the one asked for.
- A manga wanted in colour mustn't say it's black and white, nor one wanted in black and white say it's in colour.
- Without a ComicInfo that names the series (a CBR or a PDF, which aren't opened, or a CBZ without one), the file's own name and folder must name the series.

The volumes that fit are put in place. If one doesn't fit, its part file goes and the download is held for an admin, with each such volume and why. "Import anyway" brings the rest home unchecked, and "Wrong book" blocklists the release and searches for the series again.

Why: A pack often mixes editions, colour and black-and-white scans, or other series. Checking each volume keeps a wrong one out without losing the right ones beside it. Comic scans often lack ComicInfo, so their names have to count, and the release's name was already checked before the grab.

Date: 2026-12-18
