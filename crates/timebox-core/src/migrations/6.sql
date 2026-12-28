-- Who shares the tasks: the person's devices, their recovery code and the AI services they let in. Every
-- device keeps this list itself, so that nobody can be slipped into it on the way.
CREATE TABLE members (
  id TEXT PRIMARY KEY,
  role TEXT NOT NULL,
  name TEXT NOT NULL,
  keys TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE TRIGGER member_added AFTER INSERT ON members WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  DELETE FROM facts WHERE kind = 'member' AND id = NEW.id AND field = '';
  INSERT INTO facts SELECT 'member', NEW.id, c.field, c.value, s.at, s.device, s.seq FROM sync s, (
    SELECT 'role' AS field, json_quote(NEW.role) AS value, 1 AS ok
    UNION ALL SELECT 'name', json_quote(NEW.name), 1
    UNION ALL SELECT 'keys', json_quote(NEW.keys), 1
    UNION ALL SELECT 'created_at', json_quote(NEW.created_at), 1
  ) c WHERE c.ok
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
CREATE TRIGGER member_changed AFTER UPDATE OF name ON members WHEN OLD.name <> NEW.name AND (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT INTO facts SELECT 'member', NEW.id, 'name', json_quote(NEW.name), at, device, seq FROM sync WHERE 1
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
CREATE TRIGGER member_deleted AFTER DELETE ON members WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  DELETE FROM facts WHERE kind = 'member' AND id = OLD.id;
  INSERT INTO facts SELECT 'member', OLD.id, '', 0, at, device, seq FROM sync;
END;
