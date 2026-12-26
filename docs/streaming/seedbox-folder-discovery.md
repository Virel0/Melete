# Finding the download folder over SFTP

A seedbox can give Deluge and SFTP different views of the same directory.
Melete can suggest a folder mapping without fetching a torrent or listing files.
Matching directory names cannot prove the directories contain the same data.
The administrator reviews the suggestion and decides whether to save it.

## Setup

1. Under **System → Downloading**, enable and save Deluge. Ensure Deluge Web
   is already connected to its daemon. Discovery leaves that connection alone.
2. In **Download server (SFTP)**, enter the host, port, user, password and
   provider-verified SHA256 host key. If you already saved this login, leave
   the password blank. If you change the host, port, user or host key, re-enter
   the password before discovery, connection tests or saving. Use HTTPS for
   remote administration.
3. To check whether watch-only files could be removed automatically, select
   **Check watch-only cleanup too**. Choose **Find download folders**. Check the suggested Deluge and SFTP
   paths against your provider's setup. For example,
   `/home/user/Downloads/Completed=/Completed` means SFTP exposes just
   `/Completed` for that directory.
4. Choose **Use completed folder** or **Use download folder** to fill in
   **Folders**. If an active folder contains the completed folder in both
   views, **Use active folder** can cover both. Check the whole folder is
   dedicated to downloads before using it. A setting locked by the
   environment stays read-only.
5. Review the other settings before saving the download server. Saving can
   enable copying finished downloads home. Discovery itself copies nothing.

A completed-only mapping cannot reach downloads outside it. If active and
completed folders are siblings, Melete leaves their parent out of suggestions.
For both stages, use a dedicated folder or manually verify a shared downloads
folder. Never map the account root. A configured **Melete's folder** takes
precedence for new managed downloads. Only use a dedicated directory there.
Existing cleanup rules can remove files no Deluge torrent holds after seven
days without changes.

## Watch-only cleanup

The optional check compares the proposed folders with existing Deluge save
paths. If another torrent saves to a folder or one of its parents, Melete
leaves watch-only files in Deluge. A subfolder of that shared location
will have the same problem. Ask the provider for a separate destination or
manage the files in Deluge. Streaming can still work.

A clear result only describes the current destinations. Each stream gets
a fresh random subfolder. Cleanup still requires explicit permission and
the usual ownership, isolation and seeding checks. A missing or ambiguous
mapping, uncertain daemon identity or failed query gives no assurance.
Discovery never grants permission to delete anything.

## What the check can see

The admin-only `POST /api/v1/settings/seedbox-folders` checks one request
at a time and stops after 30 seconds. It uses the saved Deluge address and a
temporary web session. By default it requests only `download_location`, `move_completed`
and `move_completed_path`. With `check_cleanup: true`, Melete also checks for a
single daemon and asks for only `save_path` for each torrent. Deluge keys
these results by torrent ID. Melete neither stores those IDs and paths nor
returns them in the assessment. The optional `cleanup` object reports
`shared`, `no_overlap` or `unknown` for each of `completed` and `active`.
Discovery never enables plugins, reconnects the daemon, changes priorities
or issues shell commands.

The SFTP server sees candidate directory paths, including prefixes from
Deluge. Melete checks the pinned host key before sending login credentials.
It queries directory metadata and canonical paths only. It checks a small
set of direct paths and recognizable download folder names, accounting for
restricted SFTP roots. It skips links, hidden directories and account roots.
If several paths match, it withholds the suggestions. If no path matches,
ask the provider for the equivalent absolute paths and enter them manually.

The response is private and marked no-store. Errors omit paths and service
replies. Edits clear the displayed results and invalidate pending checks.

## RapidSeedbox and similar providers

In the provider's service list, use the **Deluge** and **SFTP** rows.
Avoid dashboard and file-browser links, which can include an embedded
login. Melete does not need the provider's account password.

1. In **Deluge**, enter the plain Deluge Web URL and its Web password.
   Use HTTPS for a remote server. Remove any login, query or fragment
   before copying the address. Save Deluge first.
2. Under **Download server (SFTP)**, paste the SFTP address into **Host**.
   For example, enter `box.example:2222` or `[2001:db8::7]:2222` and
   choose **Split host and port**. This replaces both fields in the
   browser. Check the result before continuing. With a bare IPv6 address
   enter the port separately. If the environment sets either field, edit
   that setting in the environment instead.
3. Use the provider's SFTP username and password. Verify the SHA256 SSH
   fingerprint with your provider before trusting a key. The command
   `melete seedbox host-key box.example 2222` can display the presented
   key. A key from that same connection alone cannot confirm its owner.
4. Choose **Find download folders** and review the mapping before saving.
   Where the SFTP home is a shared Deluge destination, plan to manage
   watch-only files manually. Making a child folder there leaves the
   shared parent in place.

This setup works without a shell or a custom agent. RapidSeedbox
[documents the shell limits for Lean plans](https://help.rapidseedbox.com/en/articles/903924-how-to-connect-to-your-seedbox-using-ssh).
If both servers already use a private network such as Tailscale, enter
the SFTP address reachable from Melete's process or container. Review
the SFTP proxy setting before testing. A proxy can receive the destination
address and must have a route to it. Keep the host key pinned on private
networks too. Client access to Melete and server access to SFTP are
separate connections.

If a sign-in link was saved in an older version, replace it with a clean
address and rotate any exposed password with the provider. Hiding a
previous value from the form does not erase it from existing backups.
