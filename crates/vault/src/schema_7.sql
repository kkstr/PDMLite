-- Takes schema version 6 to 7: users, groups and their rights, in place of the single owner.
-- db.rs copies the owner into the new tables after this, and then drops the old one.

-- Users are never deleted, only disabled, because the history names them. AUTOINCREMENT means an
-- ID is never reused.
CREATE TABLE users (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    username      TEXT NOT NULL,
    -- Lower-case name, so that names are unique whatever their case.
    name_key      TEXT NOT NULL UNIQUE,
    full_name     TEXT NOT NULL DEFAULT '',
    -- Argon2id, with its own salt.
    password_hash TEXT NOT NULL,
    enabled       INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    last_sign_in  TEXT,
    -- Goes up with every change, so that a stale edit can be refused.
    changed       INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE groups (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    name     TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    -- Set on the two groups that the vault makes itself, which can't be deleted.
    built_in TEXT UNIQUE CHECK (built_in IN ('admins', 'users')),
    changed  INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE group_rights (
    group_id INTEGER NOT NULL REFERENCES groups (id),
    allows   TEXT NOT NULL CHECK (allows IN ('view', 'edit', 'rename', 'delete', 'folders', 'admin')),
    PRIMARY KEY (group_id, allows)
) STRICT, WITHOUT ROWID;

CREATE TABLE user_groups (
    user_id  INTEGER NOT NULL REFERENCES users (id),
    group_id INTEGER NOT NULL REFERENCES groups (id),
    PRIMARY KEY (user_id, group_id)
) STRICT, WITHOUT ROWID;

INSERT INTO groups (id, name, name_key, built_in)
    VALUES (1, 'Administrators', 'administrators', 'admins'), (2, 'Users', 'users', 'users');
INSERT INTO group_rights (group_id, allows) VALUES
    (1, 'view'), (1, 'edit'), (1, 'rename'), (1, 'delete'), (1, 'folders'), (1, 'admin'),
    (2, 'view'), (2, 'edit'), (2, 'rename'), (2, 'folders');

-- Names that users had before. They are never given to someone else, so that a name in the history
-- always means the same person.
CREATE TABLE former_usernames (
    name_key TEXT PRIMARY KEY,
    name     TEXT NOT NULL,
    user_id  INTEGER NOT NULL REFERENCES users (id)
) STRICT, WITHOUT ROWID;
CREATE TRIGGER former_usernames_no_update BEFORE UPDATE ON former_usernames
    BEGIN SELECT RAISE(ABORT, 'former names are never changed'); END;
CREATE TRIGGER former_usernames_no_delete BEFORE DELETE ON former_usernames
    BEGIN SELECT RAISE(ABORT, 'former names are never changed'); END;

-- History from now on also says which user it was, by ID. Older rows, and those made with a key
-- or a command that belongs to no user, have only the name.
ALTER TABLE versions ADD COLUMN user_id INTEGER REFERENCES users (id);
ALTER TABLE revisions ADD COLUMN user_id INTEGER REFERENCES users (id);
ALTER TABLE log ADD COLUMN user_id INTEGER REFERENCES users (id);
ALTER TABLE checkouts ADD COLUMN user_id INTEGER REFERENCES users (id);

-- Whose key it is. Empty for keys made with key-add, which belong to no user.
ALTER TABLE keys ADD COLUMN user_id INTEGER REFERENCES users (id);
ALTER TABLE keys ADD COLUMN last_used TEXT;

-- What administrators changed. Never holds passwords or their hashes.
CREATE TABLE admin_log (
    seq      INTEGER PRIMARY KEY AUTOINCREMENT,
    at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    user     TEXT NOT NULL,
    user_id  INTEGER REFERENCES users (id),
    computer TEXT NOT NULL,
    what     TEXT NOT NULL
) STRICT;
CREATE TRIGGER admin_log_no_update BEFORE UPDATE ON admin_log
    BEGIN SELECT RAISE(ABORT, 'the admin log is never changed'); END;
CREATE TRIGGER admin_log_no_delete BEFORE DELETE ON admin_log
    BEGIN SELECT RAISE(ABORT, 'the admin log is never changed'); END;
