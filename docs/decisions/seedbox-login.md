Decision: Require an explicit SFTP login on connection tests and saves that
change the host, port, user or SSH host key. Recheck the identity under the
settings write lock. A user or host key set in `.env` stays as it is, since it
can't be given here; a password set there is never sent to another connection.

Why: A different server key or account changes who receives a stored password,
even when the network address stays the same. Editing just the folder mapping
should keep the current login.

Date: 2026-12-22
