Decision: Set TCP_NODELAY on the socket Melete opens for SSH, whether
it connects to the seedbox directly or reaches it through a proxy.

Why: Asking for SFTP and starting its protocol can produce two small
writes close together. Holding the second until the first is acknowledged
can delay the first bytes of a preview on each new connection. Sending
small writes promptly can cost extra packets. Keep a fresh authenticated
connection per request and all existing proxy and host key checks.

Date: 2026-12-28
