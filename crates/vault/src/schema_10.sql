-- Takes schema version 9 to 10: the workflow is data that an administrator can change. It starts
-- as the four states and six moves there were.

CREATE TABLE states (
    -- Never reused, and states are retired, not removed.
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    -- What files store.
    key      TEXT NOT NULL UNIQUE,
    name     TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    kind     TEXT NOT NULL,
    position INTEGER NOT NULL,
    retired  INTEGER NOT NULL DEFAULT 0 CHECK (retired IN (0, 1))
) STRICT;

CREATE TABLE transitions (
    -- Never reused, and transitions are retired, not removed.
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    key        TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    from_state INTEGER NOT NULL REFERENCES states (id),
    to_state   INTEGER NOT NULL REFERENCES states (id),
    effect     TEXT NOT NULL,
    position   INTEGER NOT NULL,
    retired    INTEGER NOT NULL DEFAULT 0 CHECK (retired IN (0, 1))
) STRICT;

-- Who may use a transition. None means everyone who may edit.
CREATE TABLE transition_groups (
    transition_id INTEGER NOT NULL REFERENCES transitions (id),
    group_id      INTEGER NOT NULL REFERENCES groups (id),
    PRIMARY KEY (transition_id, group_id)
) STRICT, WITHOUT ROWID;

-- One row, counting the changes to the workflow.
CREATE TABLE workflow (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    changed INTEGER NOT NULL
) STRICT;
INSERT INTO workflow VALUES (1, 1);

INSERT INTO states (id, key, name, name_key, kind, position) VALUES
    (1, 'in_work', 'In Work', 'in work', 'editable', 1),
    (2, 'released', 'Released', 'released', 'released', 2),
    (3, 'minor_edit', 'Minor Edit', 'minor edit', 'editable', 3),
    (4, 'obsolete', 'Obsolete', 'obsolete', 'obsolete', 4);
INSERT INTO transitions (id, key, name, from_state, to_state, effect, position) VALUES
    (1, 'release', 'Release', 1, 2, 'release', 1),
    (2, 'new-revision', 'New Revision', 2, 1, 'none', 2),
    (3, 'minor-edit', 'Minor Edit', 2, 3, 'none', 3),
    (4, 'finish-minor-edit', 'Finish Minor Edit', 3, 2, 'keep_revision', 4),
    (5, 'retire', 'Retire', 2, 4, 'none', 5),
    (6, 'reinstate', 'Reinstate', 4, 2, 'none', 6);

-- The state column loses its list of four states. SQLite can only do that by replacing it.
ALTER TABLE files ADD COLUMN new_state TEXT NOT NULL DEFAULT 'in_work';
UPDATE files SET new_state = state;
ALTER TABLE files DROP COLUMN state;
ALTER TABLE files RENAME COLUMN new_state TO state;

-- What a change of state was called, and said, when it was made.
ALTER TABLE log ADD COLUMN transition TEXT;
ALTER TABLE log ADD COLUMN from_state TEXT;
ALTER TABLE log ADD COLUMN to_state TEXT;
ALTER TABLE log ADD COLUMN comment TEXT;
