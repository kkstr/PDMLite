-- Takes schema version 12 to 13: a release can write the approval into a file, which makes a new
-- version of it.

-- A version made by writing the approval into another one. What uses the other one counts as
-- using what was released. History, like the versions themselves.
CREATE TABLE written_from (
    version_id      INTEGER PRIMARY KEY REFERENCES versions (id),
    from_version_id INTEGER NOT NULL REFERENCES versions (id)
) STRICT;

CREATE INDEX written_from_source ON written_from (from_version_id);

CREATE TRIGGER written_from_no_update BEFORE UPDATE ON written_from
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
CREATE TRIGGER written_from_no_delete BEFORE DELETE ON written_from
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
