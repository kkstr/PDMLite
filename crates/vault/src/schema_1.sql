-- Takes an empty database to schema version 1. Never edit this: add a new file and list it in db.rs.

CREATE TABLE files (
    id          INTEGER PRIMARY KEY,
    -- Permanent ID, separate from the file name and any part number.
    uid         TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    -- Lower-case name. Windows ignores case, so the no-duplicates rule must too.
    name_key    TEXT NOT NULL UNIQUE,
    -- Spare field for an outside system's ID, such as an ERP.
    external_id TEXT
) STRICT;

CREATE TABLE versions (
    id         INTEGER PRIMARY KEY,
    file_id    INTEGER NOT NULL REFERENCES files (id),
    number     INTEGER NOT NULL CHECK (number >= 1),
    checksum   TEXT NOT NULL CHECK (length(checksum) = 64),
    size       INTEGER NOT NULL CHECK (size >= 0),
    comment    TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    user       TEXT NOT NULL,
    computer   TEXT NOT NULL,
    UNIQUE (file_id, number)
) STRICT;

-- Which exact versions an assembly or drawing version was built from.
CREATE TABLE version_references (
    parent_id INTEGER NOT NULL REFERENCES versions (id),
    child_id  INTEGER NOT NULL REFERENCES versions (id),
    quantity  INTEGER NOT NULL CHECK (quantity >= 1),
    PRIMARY KEY (parent_id, child_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX version_references_child ON version_references (child_id);

-- The primary key is the lock: a file can only be checked out once.
CREATE TABLE checkouts (
    file_id  INTEGER PRIMARY KEY REFERENCES files (id),
    at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    user     TEXT NOT NULL,
    computer TEXT NOT NULL
) STRICT;

-- Ordered change log. AUTOINCREMENT means a sequence number is never reused.
CREATE TABLE log (
    seq        INTEGER PRIMARY KEY AUTOINCREMENT,
    at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    user       TEXT NOT NULL,
    computer   TEXT NOT NULL,
    action     TEXT NOT NULL,
    file_id    INTEGER NOT NULL REFERENCES files (id),
    version_id INTEGER REFERENCES versions (id)
) STRICT;

-- History is append-only, whatever a future bug in the program tries to do.
CREATE TRIGGER versions_no_update BEFORE UPDATE ON versions
    BEGIN SELECT RAISE(ABORT, 'versions are never changed'); END;
CREATE TRIGGER versions_no_delete BEFORE DELETE ON versions
    BEGIN SELECT RAISE(ABORT, 'versions are never changed'); END;
CREATE TRIGGER references_no_update BEFORE UPDATE ON version_references
    BEGIN SELECT RAISE(ABORT, 'references are never changed'); END;
CREATE TRIGGER references_no_delete BEFORE DELETE ON version_references
    BEGIN SELECT RAISE(ABORT, 'references are never changed'); END;
CREATE TRIGGER log_no_update BEFORE UPDATE ON log
    BEGIN SELECT RAISE(ABORT, 'the log is never changed'); END;
CREATE TRIGGER log_no_delete BEFORE DELETE ON log
    BEGIN SELECT RAISE(ABORT, 'the log is never changed'); END;
