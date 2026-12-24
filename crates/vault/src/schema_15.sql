-- Takes schema version 14 to 15: a file can be added from File Explorer, where nobody has read its
-- properties and references.

-- The versions that SOLIDWORKS has never been asked about. An empty list of references on one of
-- them says nothing. History, like the versions themselves: a check-in from SOLIDWORKS makes a
-- version that isn't listed here.
CREATE TABLE unread_versions (
    version_id INTEGER PRIMARY KEY REFERENCES versions (id),
    at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
) STRICT;

CREATE TRIGGER unread_versions_no_update BEFORE UPDATE ON unread_versions
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
CREATE TRIGGER unread_versions_no_delete BEFORE DELETE ON unread_versions
    BEGIN SELECT RAISE(ABORT, 'history is never changed'); END;
