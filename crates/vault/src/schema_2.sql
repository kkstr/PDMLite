-- Takes schema version 1 to 2: files can be deleted and recovered.

-- Set while a file is deleted. Its versions, and its hold on the name, are kept.
ALTER TABLE files ADD COLUMN deleted_at TEXT;
