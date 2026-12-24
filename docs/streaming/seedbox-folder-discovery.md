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
3. Choose **Find download folders**. Check the suggested Deluge and SFTP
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

## What the check can see

The admin-only `POST /api/v1/settings/seedbox-folders` checks one request
at a time and stops after 30 seconds. It uses the saved Deluge address and a
temporary web session. It requests only `download_location`, `move_completed`
and `move_completed_path`. It does not list torrents, enable plugins, reconnect
the daemon, change priorities or issue shell commands.

The SFTP server sees candidate directory paths, including prefixes from
Deluge. Melete checks the pinned host key before sending login credentials.
It queries directory metadata and canonical paths only. It checks a small
set of direct paths and recognizable download folder names, accounting for
restricted SFTP roots. It skips links, hidden directories and account roots.
If several paths match, it withholds the suggestions. If no path matches,
ask the provider for the equivalent absolute paths and enter them manually.

The response is private and marked no-store. Errors omit paths and service
replies. Edits clear the displayed results and invalidate pending checks.
