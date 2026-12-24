-- Takes schema version 15 to 16: a check-in can replace the latest version instead of adding one.
-- The version keeps its row and number. What it held before is noted here, for good, and the
-- content itself is removed later.

CREATE TABLE overwritten (
    id          INTEGER PRIMARY KEY,
    version_id  INTEGER NOT NULL REFERENCES versions (id),
    -- As they were on the version.
    checksum    TEXT NOT NULL,
    size        INTEGER NOT NULL,
    comment     TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    user        TEXT NOT NULL,
    computer    TEXT NOT NULL,
    user_id     INTEGER REFERENCES users (id),
    -- Who replaced it is whoever stored what came next.
    replaced_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE INDEX overwritten_version ON overwritten (version_id);

CREATE TRIGGER overwritten_no_update BEFORE UPDATE ON overwritten
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
CREATE TRIGGER overwritten_no_delete BEFORE DELETE ON overwritten
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;

-- vault.rs refuses these with a reason. This is the last line of defence.
CREATE TRIGGER overwritten_only_if_free BEFORE INSERT ON overwritten
    WHEN EXISTS (SELECT 1 FROM revisions WHERE version_id = NEW.version_id)
        OR EXISTS (SELECT 1 FROM version_references WHERE child_id = NEW.version_id)
        OR EXISTS (SELECT 1 FROM jobs WHERE version_id = NEW.version_id)
        OR EXISTS (SELECT 1 FROM written_from
                   WHERE NEW.version_id IN (version_id, from_version_id))
        OR EXISTS (SELECT 1 FROM versions v JOIN versions later ON later.file_id = v.file_id
                   WHERE v.id = NEW.version_id AND later.number > v.number)
    BEGIN SELECT RAISE(ABORT, 'this version can not be replaced'); END;

-- The versions whose present content is noted above. Only between that note and the arrival of the
-- new content may anything about a version change, which is within one transaction.
CREATE VIEW being_overwritten AS
    SELECT v.id FROM versions v JOIN overwritten o ON o.version_id = v.id
        AND o.checksum = v.checksum AND o.created_at = v.created_at;

DROP TRIGGER versions_no_update;
CREATE TRIGGER versions_no_update BEFORE UPDATE ON versions
    WHEN NEW.id IS NOT OLD.id OR NEW.file_id IS NOT OLD.file_id OR NEW.number IS NOT OLD.number
        OR NEW.created_at IS OLD.created_at
        OR NOT EXISTS (SELECT 1 FROM being_overwritten WHERE id = OLD.id)
    BEGIN SELECT RAISE(ABORT, 'versions are never changed'); END;

DROP TRIGGER references_no_delete;
CREATE TRIGGER references_no_delete BEFORE DELETE ON version_references
    WHEN NOT EXISTS (SELECT 1 FROM being_overwritten WHERE id = OLD.parent_id)
    BEGIN SELECT RAISE(ABORT, 'references are never changed'); END;

DROP TRIGGER card_values_no_delete;
CREATE TRIGGER card_values_no_delete BEFORE DELETE ON card_values
    WHEN NOT EXISTS (SELECT 1 FROM being_overwritten WHERE id = OLD.version_id)
    BEGIN SELECT RAISE(ABORT, 'card values are never changed'); END;

DROP TRIGGER version_configurations_no_delete;
CREATE TRIGGER version_configurations_no_delete BEFORE DELETE ON version_configurations
    WHEN NOT EXISTS (SELECT 1 FROM being_overwritten WHERE id = OLD.version_id)
    BEGIN SELECT RAISE(ABORT, 'configurations are never changed'); END;

DROP TRIGGER configuration_values_no_delete;
CREATE TRIGGER configuration_values_no_delete BEFORE DELETE ON configuration_values
    WHEN NOT EXISTS (SELECT 1 FROM being_overwritten WHERE id = OLD.version_id)
    BEGIN SELECT RAISE(ABORT, 'configurations are never changed'); END;

DROP TRIGGER unread_versions_no_delete;
CREATE TRIGGER unread_versions_no_delete BEFORE DELETE ON unread_versions
    WHEN NOT EXISTS (SELECT 1 FROM being_overwritten WHERE id = OLD.version_id)
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
