-- Takes schema version 11 to 12: files are checked and approved before they are released, a
-- change of state can ask for values, and the fields of a card follow k's own.

-- Several properties can feed one variable, tried in order.
UPDATE variables SET property = json_array(property);
-- For a value the vault works out and never stores: state or folder.
ALTER TABLE variables ADD COLUMN worked_out TEXT NOT NULL DEFAULT '';
-- For a value that only a change of state sets: checked or approved, after the step it belongs
-- to. Empty for every other variable.
ALTER TABLE variables ADD COLUMN round TEXT NOT NULL DEFAULT '';

ALTER TABLE users ADD COLUMN initials TEXT NOT NULL DEFAULT '';

-- What a transition asks for, as JSON.
ALTER TABLE transitions ADD COLUMN asks TEXT NOT NULL DEFAULT '[]';
ALTER TABLE transitions ADD COLUMN comment_required INTEGER NOT NULL DEFAULT 0
    CHECK (comment_required IN (0, 1));
ALTER TABLE transitions ADD COLUMN not_by_checker INTEGER NOT NULL DEFAULT 0
    CHECK (not_by_checker IN (0, 1));

-- What a change of state set, or cleared with an empty value. History, like the log it belongs to.
CREATE TABLE log_values (
    log_seq     INTEGER NOT NULL REFERENCES log (seq),
    variable_id INTEGER NOT NULL REFERENCES variables (id),
    value       TEXT NOT NULL,
    PRIMARY KEY (log_seq, variable_id)
) STRICT, WITHOUT ROWID;

-- The values of the round a file is in now.
CREATE TABLE file_values (
    file_id     INTEGER NOT NULL REFERENCES files (id),
    variable_id INTEGER NOT NULL REFERENCES variables (id),
    value       TEXT NOT NULL CHECK (value <> ''),
    PRIMARY KEY (file_id, variable_id)
) STRICT, WITHOUT ROWID;

-- What they were at each release.
CREATE TABLE revision_values (
    revision_id INTEGER NOT NULL REFERENCES revisions (id),
    variable_id INTEGER NOT NULL REFERENCES variables (id),
    value       TEXT NOT NULL CHECK (value <> ''),
    PRIMARY KEY (revision_id, variable_id)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER log_values_no_update BEFORE UPDATE ON log_values
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
CREATE TRIGGER log_values_no_delete BEFORE DELETE ON log_values
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
CREATE TRIGGER revision_values_no_update BEFORE UPDATE ON revision_values
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
CREATE TRIGGER revision_values_no_delete BEFORE DELETE ON revision_values
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
