-- Takes schema version 2 to 3: keys for computers that use the vault over the network.

CREATE TABLE keys (
    id         INTEGER PRIMARY KEY,
    -- SHA-256 of the key. The key itself is shown once and never stored.
    key_hash   TEXT NOT NULL UNIQUE,
    user       TEXT NOT NULL,
    computer   TEXT NOT NULL,
    can_write  INTEGER NOT NULL CHECK (can_write IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    revoked_at TEXT
) STRICT;

-- A check-out belongs to a computer, so no two working keys may claim to be the same one.
CREATE UNIQUE INDEX keys_computer ON keys (computer) WHERE revoked_at IS NULL;
