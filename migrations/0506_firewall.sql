-- Melete's own firewall: while it's on, only what's listed in firewall_allowed is contacted.
CREATE TABLE firewall (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1))
) STRICT;
INSERT INTO firewall (id) VALUES (1);

-- An address one purpose may contact. host is a name, an IP address, or *.name for every name
-- under it; for the alerts' webhook, whose host alone can tell, its SHA-256.
CREATE TABLE firewall_allowed (
    purpose TEXT NOT NULL,
    host TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY (purpose, host)
) STRICT, WITHOUT ROWID;
