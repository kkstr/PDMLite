-- Takes schema version 7 to 8: folders exist by themselves, also when empty. db.rs records the
-- folders that files are already in.

CREATE TABLE folders (
    -- The lower-case path, such as parts/brackets. Windows ignores case, so folders do too.
    name_key TEXT PRIMARY KEY,
    path     TEXT NOT NULL
) STRICT, WITHOUT ROWID;
