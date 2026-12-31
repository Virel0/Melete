Decision: The release names in Lidarr's own tests are part of Melete's tests, beside Sonarr's
and Radarr's. A bitrate stated with no format named ("320 kbps") is read as an MP3's. A name
that states neither a format nor a bitrate stays "Unknown" and is never taken.

Why: Those names are years of reported misreadings. Names that give only a bitrate are MP3s
nearly always, and reading them so can't take a lossy album for a lossless one.

Date: 2026-12-30
