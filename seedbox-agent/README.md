# Optional seedbox preview helper

When a piece of an active download is missing, a local check on the
download server can spare the trip home with a block of unusable bytes.
The cost is extra remote CPU and a request per piece. Direct SFTP can be
faster on some links. Leave `MELETE_SEEDBOX_AGENT` unset to use SFTP alone.

## Before enabling

Confirm that the provider allows shell commands and custom programs.
Use a dedicated unprivileged account with a verified SSH host key and
both SFTP and shell access. The remote system needs Linux x86-64 or
ARM64, an executable home, procfs, a compatible C runtime, POSIX sh,
GNU coreutils and flock. The SSH server must allow a second channel.

Choose a dedicated existing folder under the account's real home. Use
the same absolute path in Deluge, SFTP and the shell. The SFTP session
must start at the home folder. Home and download folder must be owned
by this user with mode 700, 750 or 755. Avoid links and hidden top-level
folders. A chroot exposing only / or an account without shell access
should keep SFTP alone. The directory .melete-preview-v3 under the home
folder is reserved for the agent. Never use the home itself for downloads.

## Approve a build and server

Build the standalone crate in this folder for the **remote** Linux
platform. Use a trusted matching build machine or a suitable cross build.

```sh
cargo build --locked --release
sha256sum target/release/melete-seedbox-agent
```

Make this file available on the Melete host at an absolute, trusted,
read-only path outside the media and download folders. In Docker, mount
it read-only. Use a regular file up to 16 MiB, without group or other
write access. Keep the checksum from the trusted build. Stock Melete
images do not bundle a helper or fetch one.

Set `MELETE_SEEDBOX_AGENT` in the Melete server environment to one JSON
object, replacing the example fields. Use the actual host key verified
with the provider and the 64 lowercase hexadecimal digits from the build.
Do not put a password in this value. Keep it private since it identifies
the account and folder. Restart Melete after changing the environment.

```json
{
  "host": "example.test",
  "port": 22,
  "user": "alice",
  "host_key": "SHA256:replace-with-verified-host-key",
  "folder": "/home/alice/Completed",
  "binary": "/opt/melete/melete-seedbox-agent",
  "sha256": "replace-with-approved-build-digest"
}
```

In Settings → Outside services, save the matching Download server and
Deluge settings and enable Preview video downloads. Melete uses the
normal pinned SSH and proxy configuration. Test never installs software.
Only the active configuration starts the installer on startup or a
successful service reload. The server log says whether the agent is
ready. Until ready, previews continue over SFTP.

## Data and limits

The provider sees installation, the approved folder, and a single chosen
file path, its size, offsets and public piece hashes when used. This can
reveal playback position. The helper stores the digest of the approved
folder in the owner marker. This digest can confirm guesses. The helper
reads by file descriptor, refuses links and accepts up to 8 MiB per
request. Its one process per active selection exits after an idle timeout.
It does not run a network listener or receive a list of files. SFTP still
opens the file first. Melete checks every piece again before use.

An SSH account with shell access has broader powers than this helper.
Use only a trusted account and machine. A path restriction in the helper
cannot limit what the underlying account can do.

## Updates, rollback and removal

Supply a new approved file and digest, then restart. A matching remote
copy needs no new upload. The installer validates a replacement before
publishing it by rename. To roll back, restore the approved previous
file and digest and restart. A connection loss during commit can leave
either version installed. The next successful setup checks the digest.

To disable, unset the variable and restart. The binary remains dormant.
To remove it, after disabling, inspect .melete-preview-v3 in the remote
home and verify it belongs to this setup. Remove only its agent and
owner files, then the empty directory. A different folder requires this
explicit removal and new approval. A forced system stop can leave a
private .melete-upload.* staging directory. Inspect any such directory
before removal. No automatic remote deletion is performed.
