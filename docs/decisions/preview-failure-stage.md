Decision: A direct download preview can emit one debug event on the
melete::preview target when its source fails with HTTP 502. Use a fixed
stage name and no parent span. Keep the existing response, status and
retry behavior. The default filter hides the event. For a short local
test, append melete::preview=debug to RUST_LOG, for example
RUST_LOG=info,lofty=error,melete::preview=debug. Restore the normal
filter afterwards. Even a stage and timestamp can reveal activity.

Lookup covers selection and torrent status. Handshake covers the secure
connection before login. Session covers authentication and SFTP setup.
Open covers checking and opening the file. OpenTimeout covers the overall
opening deadline, including concurrent checks. FirstRead, ReadTimeout
and ShortRead distinguish the first block failing, timing out or ending
early. A missing piece with a pending response, a denial, an error after
headers and a conversion request do not trigger these diagnostics.

Why: Several failures appear identical to the player. Knowing where to
investigate helps without recording filenames, request identifiers,
positions, credentials or upstream errors. No data leaves the server.

Date: 2026-12-29
