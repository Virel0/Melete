Decision: Split an SFTP host and port locally on request. Refuse sign-in
links in the visible SFTP address and Deluge Web fields before testing
or saving. Hide invalid legacy addresses in the settings response.

Why: A seedbox control panel can put an address next to a link that
contains a username and password. The address fields are visible to
admins. Splitting them should never submit a login, guess another
service address or replace a locked destination.

Date: 2026-12-25
