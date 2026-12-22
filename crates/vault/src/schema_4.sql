-- Takes schema version 3 to 4: workflow, revisions, data cards, part numbers and folders.

ALTER TABLE files ADD COLUMN state TEXT NOT NULL DEFAULT 'in_work'
    CHECK (state IN ('in_work', 'released', 'minor_edit', 'obsolete'));
-- For browsing only. Empty means the top level, and '/' separates folders.
ALTER TABLE files ADD COLUMN folder TEXT NOT NULL DEFAULT '';
-- Shown as P-00001. Files are never destroyed, so a number is never used again.
ALTER TABLE files ADD COLUMN part_number INTEGER;
CREATE UNIQUE INDEX files_part_number ON files (part_number);

-- Parts and assemblies added before now get numbers in the order they were added.
UPDATE files SET part_number = numbered.number
FROM (
    SELECT id, row_number() OVER (ORDER BY id) AS number FROM files
    WHERE name_key LIKE '%.sldprt' OR name_key LIKE '%.sldasm'
) AS numbered
WHERE files.id = numbered.id;

-- One row per release. A finished minor edit adds a row with the same revision.
CREATE TABLE revisions (
    id         INTEGER PRIMARY KEY,
    file_id    INTEGER NOT NULL REFERENCES files (id),
    revision   INTEGER NOT NULL CHECK (revision >= 0),
    version_id INTEGER NOT NULL REFERENCES versions (id),
    at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    user       TEXT NOT NULL,
    computer   TEXT NOT NULL
) STRICT;
CREATE INDEX revisions_file ON revisions (file_id);
CREATE INDEX revisions_version ON revisions (version_id);

-- The typed-in part of a data card, kept with the version it belongs to.
CREATE TABLE card_values (
    version_id INTEGER NOT NULL REFERENCES versions (id),
    field      TEXT NOT NULL,
    value      TEXT NOT NULL CHECK (value <> ''),
    PRIMARY KEY (version_id, field)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER revisions_no_update BEFORE UPDATE ON revisions
    BEGIN SELECT RAISE(ABORT, 'revisions are never changed'); END;
CREATE TRIGGER revisions_no_delete BEFORE DELETE ON revisions
    BEGIN SELECT RAISE(ABORT, 'revisions are never changed'); END;
CREATE TRIGGER card_values_no_update BEFORE UPDATE ON card_values
    BEGIN SELECT RAISE(ABORT, 'card values are never changed'); END;
CREATE TRIGGER card_values_no_delete BEFORE DELETE ON card_values
    BEGIN SELECT RAISE(ABORT, 'card values are never changed'); END;
