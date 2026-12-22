-- Takes schema version 4 to 5: files can be renamed, and history keeps the names it was made with.

-- Names that files had before. They are never given to another file, so that old assemblies and
-- old local copies can't be mistaken for something else.
CREATE TABLE former_names (
    name_key TEXT PRIMARY KEY,
    name     TEXT NOT NULL,
    file_id  INTEGER NOT NULL REFERENCES files (id)
) STRICT, WITHOUT ROWID;
CREATE INDEX former_names_file ON former_names (file_id);

-- The name that the parent's content uses for the child.
ALTER TABLE version_references ADD COLUMN child_name TEXT NOT NULL DEFAULT '';
-- Nothing could be renamed before now, so the present names are the right ones.
DROP TRIGGER references_no_update;
UPDATE version_references SET child_name = (
    SELECT f.name FROM versions v JOIN files f ON f.id = v.file_id
    WHERE v.id = version_references.child_id
);
CREATE TRIGGER references_no_update BEFORE UPDATE ON version_references
    BEGIN SELECT RAISE(ABORT, 'references are never changed'); END;

-- The name before a rename, or the folder before a move.
ALTER TABLE log ADD COLUMN was TEXT;

CREATE TRIGGER former_names_no_update BEFORE UPDATE ON former_names
    BEGIN SELECT RAISE(ABORT, 'former names are never changed'); END;
CREATE TRIGGER former_names_no_delete BEFORE DELETE ON former_names
    BEGIN SELECT RAISE(ABORT, 'former names are never changed'); END;
