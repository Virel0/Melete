Decision: Measure only the buffered range containing the playhead in
a completed download preview. Use a short refill after playback runs
out. Release it after six seconds even when progress stops. Let the
viewer stay paused or resume sooner.

For transport failures and prolonged stalls, check the original
authenticated URL before reloading. Use HEAD except when a browser
reports an unsupported source at startup, when a one-byte GET can
distinguish an unavailable source. Refuse redirects. Give up after
three checks at startup or six during established playback. Stop on
loss of access, pause, navigation or a new seek. Reset the budget only
after ten seconds of steady playback or an explicit retry.

Why: A short outage can interrupt playback long after the user chose
a file. Preserve the requested position in this player without sending
position reports, storing it or asking for another selection. Recovery
cannot make an unsupported format playable.

Date: 2026-12-23
