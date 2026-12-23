-- Takes schema version 5 to 6: the owner can sign in with a username and password.

-- There is one owner, so at most one row. Only an Argon2id hash of the password, with its own salt.
CREATE TABLE owner (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    username      TEXT NOT NULL,
    password_hash TEXT NOT NULL
) STRICT;

-- Keys made by signing in can be replaced by signing in again. Those from key-add never are.
ALTER TABLE keys ADD COLUMN signed_in INTEGER NOT NULL DEFAULT 0 CHECK (signed_in IN (0, 1));
-- A new sign-in key leaves the old one working until it is first used, so that a lost reply or a
-- failure to save it locks nobody out.
ALTER TABLE keys ADD COLUMN used INTEGER NOT NULL DEFAULT 1 CHECK (used IN (0, 1));
DROP INDEX keys_computer;
CREATE UNIQUE INDEX keys_computer ON keys (computer, used) WHERE revoked_at IS NULL;
