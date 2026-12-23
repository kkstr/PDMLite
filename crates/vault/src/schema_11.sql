-- Takes schema version 10 to 11: each version can record what its configurations hold, and an
-- assembly can use the same part in more than one configuration.

CREATE TABLE version_configurations (
    version_id INTEGER NOT NULL REFERENCES versions (id),
    name       TEXT NOT NULL,
    active     INTEGER NOT NULL CHECK (active IN (0, 1)),
    PRIMARY KEY (version_id, name)
) STRICT, WITHOUT ROWID;

CREATE TABLE configuration_values (
    version_id    INTEGER NOT NULL,
    configuration TEXT NOT NULL,
    field         TEXT NOT NULL,
    value         TEXT NOT NULL CHECK (value <> ''),
    PRIMARY KEY (version_id, configuration, field),
    FOREIGN KEY (version_id, configuration) REFERENCES version_configurations (version_id, name)
) STRICT, WITHOUT ROWID;

CREATE TRIGGER version_configurations_no_update BEFORE UPDATE ON version_configurations
    BEGIN SELECT RAISE(ABORT, 'configurations are never changed'); END;
CREATE TRIGGER version_configurations_no_delete BEFORE DELETE ON version_configurations
    BEGIN SELECT RAISE(ABORT, 'configurations are never changed'); END;
CREATE TRIGGER configuration_values_no_update BEFORE UPDATE ON configuration_values
    BEGIN SELECT RAISE(ABORT, 'configurations are never changed'); END;
CREATE TRIGGER configuration_values_no_delete BEFORE DELETE ON configuration_values
    BEGIN SELECT RAISE(ABORT, 'configurations are never changed'); END;

-- One row per parent and child version could not hold a part used in two configurations. The
-- table is replaced by one that can, with every row copied. Dropping a table runs no triggers.
CREATE TABLE new_references (
    parent_id     INTEGER NOT NULL REFERENCES versions (id),
    child_id      INTEGER NOT NULL REFERENCES versions (id),
    quantity      INTEGER NOT NULL CHECK (quantity >= 1),
    -- The name that the parent's content uses for the child.
    child_name    TEXT NOT NULL,
    -- Which configuration of the child is used. Empty if that wasn't recorded.
    configuration TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (parent_id, child_id, configuration)
) STRICT, WITHOUT ROWID;
INSERT INTO new_references (parent_id, child_id, quantity, child_name)
    SELECT parent_id, child_id, quantity, child_name FROM version_references;
DROP TABLE version_references;
ALTER TABLE new_references RENAME TO version_references;
CREATE INDEX version_references_child ON version_references (child_id);
CREATE TRIGGER references_no_update BEFORE UPDATE ON version_references
    BEGIN SELECT RAISE(ABORT, 'references are never changed'); END;
CREATE TRIGGER references_no_delete BEFORE DELETE ON version_references
    BEGIN SELECT RAISE(ABORT, 'references are never changed'); END;
