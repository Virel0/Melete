Decision: Completed download previews are off by default and require an uncapped
administrator connection. A preview belongs to the requesting login and expires after
30 minutes without a request. Melete checks the download and Deluge file on every
request and reads ranges over the configured SFTP connection.

Why: A player can seek in a completed video before import without gaining a way to
browse the seedbox. Keeping a small list of selections in memory limits retention.
An open response checks the login periodically so signing out also stops a long read.

Date: 2026-12-23
