Decision: Ask Deluge for piece states while rechecking a public
watch-only download for recovery. Limit the request to manifests
with at most 32,768 pieces. Discard the advice after 30 seconds.

Why: A paused primary can have a long run of holes. After a successful
recovery, try an authorized supporting stream first on the next adjacent
hole. Keep the map on this response only. File listings, ordinary reads
and supporting torrent checks need no map. The browser sees no states.

Start every request and seek with the original source. Ignore incomplete
or unrecognized maps, growing downloads and completed files. Check the
supporting ticket and both manifests as usual. If the other stream fails
or closes, try the original bytes again. No background polling.

Date: 2026-12-25
