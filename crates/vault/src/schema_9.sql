-- Takes schema version 8 to 9: the fields of a data card are variables that an administrator
-- manages. The ten fields there were become built-in ones. Values already stored are not touched.

CREATE TABLE variables (
    -- Never reused.
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL,
    -- Shown after a number, such as kg.
    unit       TEXT NOT NULL DEFAULT '',
    -- A JSON array of the texts a list allows.
    choices    TEXT NOT NULL DEFAULT '[]',
    applies_to TEXT NOT NULL DEFAULT 'part,assembly,drawing,other',
    required   INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0, 1)),
    -- The SOLIDWORKS custom property the value comes from.
    property   TEXT NOT NULL,
    source     TEXT NOT NULL DEFAULT 'property',
    built_in   INTEGER NOT NULL DEFAULT 0 CHECK (built_in IN (0, 1)),
    retired    INTEGER NOT NULL DEFAULT 0 CHECK (retired IN (0, 1)),
    position   INTEGER NOT NULL,
    changed    INTEGER NOT NULL DEFAULT 1
) STRICT;

-- Every name a variable has or had, in lower case. Stored values keep the name they were stored
-- under, and this leads from it to the variable, so a name is never given to another one.
CREATE TABLE variable_names (
    name_key    TEXT PRIMARY KEY,
    variable_id INTEGER NOT NULL REFERENCES variables (id)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER variable_names_no_update BEFORE UPDATE ON variable_names
    BEGIN SELECT RAISE(ABORT, 'variable names are never changed'); END;
CREATE TRIGGER variable_names_no_delete BEFORE DELETE ON variable_names
    BEGIN SELECT RAISE(ABORT, 'variable names are never changed'); END;

INSERT INTO variables (id, name, kind, property, built_in, position) VALUES
    (1, 'Document Number', 'text', 'Document Number', 1, 1),
    (2, 'CAD Number', 'text', 'CAD Number', 1, 2),
    (3, 'Part Name', 'text', 'Part Name', 1, 3),
    (4, 'Description', 'text', 'Description', 1, 4),
    (5, 'Drawn By', 'text', 'Drawn By', 1, 5),
    (6, 'Project Name', 'text', 'Project Name', 1, 6),
    (7, 'Project Number', 'text', 'Project Number', 1, 7),
    (8, 'Material', 'text', 'Material', 1, 8),
    (9, 'Heat Treatment', 'text', 'Heat Treatment', 1, 9),
    (10, 'Surface Treatment', 'text', 'Surface Treatment', 1, 10);
INSERT INTO variable_names (name_key, variable_id) VALUES
    ('document number', 1),
    ('cad number', 2),
    ('part name', 3),
    ('description', 4),
    ('drawn by', 5),
    ('project name', 6),
    ('project number', 7),
    ('material', 8),
    ('heat treatment', 9),
    ('surface treatment', 10);
