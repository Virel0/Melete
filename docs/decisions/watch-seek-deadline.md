Decision: Only the latest direct GET on a watch selector may ask for an optional Deluge
playhead deadline. Require the primary and any eligible backup to have failed to supply
the requested whole piece. Check the request generation again after validation.

Why: A browser may continue polling an older response after seeking. Prioritizing that
response can waste the ticket's next hint on the wrong position. A backup may also be
tried first on stale advice. Never schedule from that advice alone. Keep the one-second
hint budget within the repair time allowance, and reserve the two-second ticket limit
before validation even if it fails or is cancelled. Existing deadlines can still run
to expiry. No extra positions, paths or identifiers are retained.

Date: 2026-12-31
