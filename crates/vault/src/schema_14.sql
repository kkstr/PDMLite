-- Takes schema version 13 to 14: a transition can have actions, such as saving a PDF. Each use
-- leaves jobs that a computer with SOLIDWORKS does, and what they make is kept.

-- The actions of a transition, as JSON.
ALTER TABLE transitions ADD COLUMN actions TEXT NOT NULL DEFAULT '[]';

-- Gives each action a number that is never used again.
CREATE TABLE action_ids (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE TABLE jobs (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    file_id     INTEGER NOT NULL REFERENCES files (id),
    version_id  INTEGER NOT NULL REFERENCES versions (id),
    revision    INTEGER,
    -- The action as it was when the job was made.
    action      TEXT NOT NULL,
    state       TEXT NOT NULL DEFAULT 'waiting'
                CHECK (state IN ('waiting', 'running', 'done', 'skipped', 'failed')),
    attempts    INTEGER NOT NULL DEFAULT 0,
    message     TEXT NOT NULL DEFAULT '',
    -- Who used the transition.
    user        TEXT NOT NULL,
    at          TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    -- Who has it now, and until when.
    taken_by    TEXT,
    computer    TEXT,
    lease_until TEXT
) STRICT;

-- What the jobs made. History: doing a job again adds another and replaces nothing.
CREATE TABLE exports (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id   INTEGER NOT NULL REFERENCES jobs (id),
    name     TEXT NOT NULL,
    checksum TEXT NOT NULL,
    size     INTEGER NOT NULL,
    user     TEXT NOT NULL,
    computer TEXT NOT NULL,
    at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE TRIGGER exports_no_update BEFORE UPDATE ON exports
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
CREATE TRIGGER exports_no_delete BEFORE DELETE ON exports
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
