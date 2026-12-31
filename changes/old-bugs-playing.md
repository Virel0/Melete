### Fixed

- Seek-bar previews, intros and credits of files on a drive that drops out are looked for once it's
  back, instead of being marked as failed for good.
- An offline copy of a damaged file no longer stops halfway for good, and one being made when the
  server restarts is made again.
- Two devices asking for the same converted track at once each get it whole.
- A video with an odd width or height, as some old files have, converts on the processor too.
- Changing the quality while watching no longer counts one viewing as several plays.

### Security

- Failed sign-ins count together for a whole IPv6 network (/64), which one client has to itself;
  on a private network each device still counts apart.
- The web UI's session cookie stays limited to https when it's renewed.
- A Quick Connect code approved but not collected yet no longer signs a device in after the session
  that approved it has ended, as by a new password.
