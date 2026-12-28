Decision: Keep SFTP as the default. Only an operator who approves one
specific server, account, download folder and helper digest can enable
automatic SSH deployment. [Setup and rollback](../../seedbox-agent/README.md).

Why: A remote check can avoid transferring an entire gap over a slow link.
An SFTP password alone says nothing about permission to run programs. A
saved server must match the operator's separate approval. Preview must be
enabled. Tests of proposed settings stay read-only. A live pipeline starts
one bounded task at startup or successful service reload, cancelled on
replacement. A remote commit already sent can still finish.

Upload only the approved binary to a private directory outside the
download tree. Serialize changes on the account home. Bind the first
installation to the folder. Refuse a different folder. Publish the initial
directory or an updated executable by one rename after validation. A crash
before that leaves the old executable in place. Reapply the old approval
to roll back. Never remove anything from the media tree.

A playback request must still open its authorized SFTP file. Use one
additional channel on that SSH connection for whole public pieces up to
8 MiB inside the selected file. Keep the original manifest check at home.
A bad or missing piece takes the usual recovery path. Errors opening the
helper or exchanging frames fall back to SFTP. Private torrents, shared
pieces and ordinary completed-file reads keep their usual path.

The provider can see paths, length, offsets, timing and public piece
hashes. No catalog, tracker, login session or Deluge credentials are sent
to the helper. No listener, polling task, seeding change or cleanup
permission is added. The provider and account owner can alter server
files, so the helper is never an authority on what data is correct.

Date: 2026-12-28
