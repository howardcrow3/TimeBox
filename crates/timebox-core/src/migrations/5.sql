-- Every value that is shared between a person's devices, with when it last changed and on which device.
-- The triggers keep it up to date whoever writes to the tables. `sync.rs` says how it is used.
ALTER TABLE items ADD COLUMN shared INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN title_typed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE items ADD COLUMN due_typed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE steps ADD COLUMN created_at INTEGER NOT NULL DEFAULT 0;
UPDATE steps SET created_at = rowid;
UPDATE items SET shared = 1 WHERE kind = 'ai';
CREATE TABLE facts (
  kind TEXT NOT NULL,
  id TEXT NOT NULL,
  field TEXT NOT NULL,
  value TEXT NOT NULL,
  at INTEGER NOT NULL,
  device TEXT NOT NULL,
  seq INTEGER NOT NULL,
  PRIMARY KEY (kind, id, field)
) STRICT, WITHOUT ROWID;
CREATE INDEX facts_by_seq ON facts (seq);
CREATE INDEX facts_by_parent ON facts (value) WHERE field IN ('item_id', 'list_id', 'repeated_from');
CREATE TABLE sync (
  seq INTEGER NOT NULL,
  at INTEGER NOT NULL,
  device TEXT NOT NULL,
  mail_key BLOB,
  quiet INTEGER NOT NULL
) STRICT;
INSERT INTO sync VALUES (1, 0, '', NULL, 0);
CREATE TRIGGER item_added AFTER INSERT ON items WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  DELETE FROM facts WHERE kind = 'task' AND id = NEW.id AND field = '';
  INSERT INTO facts SELECT 'task', NEW.id, c.field, c.value, s.at, s.device, s.seq FROM sync s, (
    SELECT 'title' AS field, json_quote(NEW.title) AS value, (NEW.kind <> 'mail' OR NEW.title_typed) AS ok
    UNION ALL SELECT 'ask', json_quote(NEW.ask), NEW.kind <> 'mail'
    UNION ALL SELECT 'kind', json_quote(NEW.kind), 1
    UNION ALL SELECT 'service', json_quote(NEW.service), 1
    UNION ALL SELECT 'project', json_quote(NEW.project), NEW.kind <> 'mail'
    UNION ALL SELECT 'sender', json_quote(NEW.sender), NEW.kind <> 'mail'
    UNION ALL SELECT 'url', json_quote(NEW.url), NEW.kind <> 'mail'
    UNION ALL SELECT 'icon', json_quote(NEW.icon), NEW.kind <> 'mail'
    UNION ALL SELECT 'state', json_quote(NEW.state), 1
    UNION ALL SELECT 'priority', json_quote(NEW.priority), 1
    UNION ALL SELECT 'due', json_quote(NEW.due), (NEW.kind <> 'mail' OR NEW.due_typed)
    UNION ALL SELECT 'all_day', json_quote(NEW.all_day), (NEW.kind <> 'mail' OR NEW.due_typed)
    UNION ALL SELECT 'repeat', json_quote(NEW.repeat), 1
    UNION ALL SELECT 'repeat_day', json_quote(NEW.repeat_day), (NEW.kind <> 'mail' OR NEW.due_typed)
    UNION ALL SELECT 'list_id', json_quote(NEW.list_id), 1
    UNION ALL SELECT 'repeated_from', json_quote(NEW.repeated_from), 1
    UNION ALL SELECT 'snooze_until', json_quote(NEW.snooze_until), 1
    UNION ALL SELECT 'options', json_quote(NEW.options), NEW.kind <> 'mail'
    UNION ALL SELECT 'draft', json_quote(NEW.draft), NEW.kind <> 'mail'
    UNION ALL SELECT 'created_at', json_quote(NEW.created_at), 1
    UNION ALL SELECT 'activity_at', json_quote(NEW.activity_at), NEW.kind <> 'mail'
    UNION ALL SELECT 'done_at', json_quote(NEW.done_at), 1
    UNION ALL SELECT 'shared', json_quote(NEW.shared), NEW.shared
  ) c WHERE c.ok
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
CREATE TRIGGER item_changed AFTER UPDATE ON items WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT INTO facts SELECT 'task', NEW.id, c.field, c.value, s.at, s.device, s.seq FROM sync s, (
    SELECT 'title' AS field, json_quote(NEW.title) AS value, (OLD.title IS NOT NEW.title OR OLD.title_typed <> NEW.title_typed) AND (NEW.kind <> 'mail' OR NEW.title_typed) AS ok
    UNION ALL SELECT 'ask', json_quote(NEW.ask), OLD.ask IS NOT NEW.ask AND NEW.kind <> 'mail'
    UNION ALL SELECT 'kind', json_quote(NEW.kind), OLD.kind IS NOT NEW.kind
    UNION ALL SELECT 'service', json_quote(NEW.service), OLD.service IS NOT NEW.service
    UNION ALL SELECT 'project', json_quote(NEW.project), OLD.project IS NOT NEW.project AND NEW.kind <> 'mail'
    UNION ALL SELECT 'sender', json_quote(NEW.sender), OLD.sender IS NOT NEW.sender AND NEW.kind <> 'mail'
    UNION ALL SELECT 'url', json_quote(NEW.url), OLD.url IS NOT NEW.url AND NEW.kind <> 'mail'
    UNION ALL SELECT 'icon', json_quote(NEW.icon), OLD.icon IS NOT NEW.icon AND NEW.kind <> 'mail'
    UNION ALL SELECT 'state', json_quote(NEW.state), OLD.state IS NOT NEW.state
    UNION ALL SELECT 'priority', json_quote(NEW.priority), OLD.priority IS NOT NEW.priority
    UNION ALL SELECT 'due', json_quote(NEW.due), (OLD.due IS NOT NEW.due OR OLD.due_typed <> NEW.due_typed) AND (NEW.kind <> 'mail' OR NEW.due_typed)
    UNION ALL SELECT 'all_day', json_quote(NEW.all_day), (OLD.all_day IS NOT NEW.all_day OR OLD.due_typed <> NEW.due_typed) AND (NEW.kind <> 'mail' OR NEW.due_typed)
    UNION ALL SELECT 'repeat', json_quote(NEW.repeat), OLD.repeat IS NOT NEW.repeat
    UNION ALL SELECT 'repeat_day', json_quote(NEW.repeat_day), (OLD.repeat_day IS NOT NEW.repeat_day OR OLD.due_typed <> NEW.due_typed) AND (NEW.kind <> 'mail' OR NEW.due_typed)
    UNION ALL SELECT 'list_id', json_quote(NEW.list_id), OLD.list_id IS NOT NEW.list_id
    UNION ALL SELECT 'repeated_from', json_quote(NEW.repeated_from), OLD.repeated_from IS NOT NEW.repeated_from
    UNION ALL SELECT 'snooze_until', json_quote(NEW.snooze_until), OLD.snooze_until IS NOT NEW.snooze_until
    UNION ALL SELECT 'options', json_quote(NEW.options), OLD.options IS NOT NEW.options AND NEW.kind <> 'mail'
    UNION ALL SELECT 'draft', json_quote(NEW.draft), OLD.draft IS NOT NEW.draft AND NEW.kind <> 'mail'
    UNION ALL SELECT 'activity_at', json_quote(NEW.activity_at), OLD.activity_at IS NOT NEW.activity_at AND NEW.kind <> 'mail'
    UNION ALL SELECT 'done_at', json_quote(NEW.done_at), OLD.done_at IS NOT NEW.done_at
    UNION ALL SELECT 'shared', json_quote(NEW.shared), OLD.shared IS NOT NEW.shared
  ) c WHERE c.ok
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
-- Every device has to hear all of it again, under the other key.
CREATE TRIGGER item_shared AFTER UPDATE OF shared ON items
WHEN OLD.shared <> NEW.shared AND (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1;
  UPDATE facts SET seq = (SELECT seq FROM sync) WHERE (kind = 'task' AND id = NEW.id)
    OR (kind = 'step' AND id IN (SELECT id FROM steps WHERE item_id = NEW.id))
    OR (kind = 'entry' AND id IN (SELECT id FROM entries WHERE item_id = NEW.id));
END;
CREATE TRIGGER item_deleted AFTER DELETE ON items WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  DELETE FROM facts WHERE kind = 'task' AND id = OLD.id;
  INSERT INTO facts SELECT 'task', OLD.id, '', OLD.shared, at, device, seq FROM sync;
END;
CREATE TRIGGER step_added AFTER INSERT ON steps WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  DELETE FROM facts WHERE kind = 'step' AND id = NEW.id AND field = '';
  INSERT INTO facts SELECT 'step', NEW.id, c.field, c.value, s.at, s.device, s.seq FROM sync s, (
    SELECT 'item_id' AS field, json_quote(NEW.item_id) AS value, 1 AS ok
    UNION ALL SELECT 'title', json_quote(NEW.title), 1
    UNION ALL SELECT 'done', json_quote(NEW.done), 1
    UNION ALL SELECT 'created_at', json_quote(NEW.created_at), 1
  ) c WHERE c.ok
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
CREATE TRIGGER step_changed AFTER UPDATE ON steps WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT INTO facts SELECT 'step', NEW.id, c.field, c.value, s.at, s.device, s.seq FROM sync s, (
    SELECT 'title' AS field, json_quote(NEW.title) AS value, OLD.title IS NOT NEW.title AS ok
    UNION ALL SELECT 'done', json_quote(NEW.done), OLD.done IS NOT NEW.done
  ) c WHERE c.ok
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
-- With its task gone too, the task's own deletion says enough.
CREATE TRIGGER step_deleted AFTER DELETE ON steps WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  DELETE FROM facts WHERE kind = 'step' AND id = OLD.id;
  INSERT INTO facts SELECT 'step', OLD.id, '', i.shared, s.at, s.device, s.seq FROM sync s, items i WHERE i.id = OLD.item_id;
END;
CREATE TRIGGER entry_deleted AFTER DELETE ON entries BEGIN
  DELETE FROM facts WHERE kind = 'entry' AND id = OLD.id;
END;
CREATE TRIGGER list_added AFTER INSERT ON lists WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  DELETE FROM facts WHERE kind = 'list' AND id = NEW.id AND field = '';
  INSERT INTO facts SELECT 'list', NEW.id, c.field, c.value, s.at, s.device, s.seq FROM sync s, (
    SELECT 'name' AS field, json_quote(NEW.name) AS value, 1 AS ok
    UNION ALL SELECT 'created_at', json_quote(NEW.created_at), 1
  ) c WHERE c.ok
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
CREATE TRIGGER list_changed AFTER UPDATE ON lists WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT INTO facts SELECT 'list', NEW.id, c.field, c.value, s.at, s.device, s.seq FROM sync s, (
    SELECT 'name' AS field, json_quote(NEW.name) AS value, OLD.name IS NOT NEW.name AS ok
  ) c WHERE c.ok
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
CREATE TRIGGER list_deleted AFTER DELETE ON lists WHEN (SELECT NOT quiet FROM sync) BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  DELETE FROM facts WHERE kind = 'list' AND id = OLD.id;
  INSERT INTO facts SELECT 'list', OLD.id, '', 0, at, device, seq FROM sync;
END;
CREATE TRIGGER entry_added AFTER INSERT ON entries WHEN (SELECT NOT quiet FROM sync) AND NEW.reference = '' AND (NEW.who = 'you' OR (SELECT kind FROM items WHERE id = NEW.item_id) <> 'mail') BEGIN
  UPDATE sync SET seq = seq + 1, at = MAX(at + 1, CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT INTO facts SELECT 'entry', NEW.id, c.field, c.value, s.at, s.device, s.seq FROM sync s, (
    SELECT 'item_id' AS field, json_quote(NEW.item_id) AS value, 1 AS ok
    UNION ALL SELECT 'at', json_quote(NEW.at), 1
    UNION ALL SELECT 'who', json_quote(NEW.who), 1
    UNION ALL SELECT 'name', json_quote(NEW.name), 1
    UNION ALL SELECT 'text', json_quote(NEW.text), 1
  ) c WHERE c.ok
  ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = excluded.seq;
END;
INSERT INTO facts SELECT 'task', t.id, 'title', json_quote(t.title), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'ask', json_quote(t.ask), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'kind', json_quote(t.kind), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'service', json_quote(t.service), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'project', json_quote(t.project), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'sender', json_quote(t.sender), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'url', json_quote(t.url), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'icon', json_quote(t.icon), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'state', json_quote(t.state), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'priority', json_quote(t.priority), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'due', json_quote(t.due), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'all_day', json_quote(t.all_day), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'repeat', json_quote(t.repeat), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'repeat_day', json_quote(t.repeat_day), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'list_id', json_quote(t.list_id), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'repeated_from', json_quote(t.repeated_from), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'snooze_until', json_quote(t.snooze_until), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'options', json_quote(t.options), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'draft', json_quote(t.draft), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'created_at', json_quote(t.created_at), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'activity_at', json_quote(t.activity_at), t.activity_at, '', 1 FROM items t WHERE t.kind <> 'mail';
INSERT INTO facts SELECT 'task', t.id, 'done_at', json_quote(t.done_at), t.activity_at, '', 1 FROM items t;
INSERT INTO facts SELECT 'task', t.id, 'shared', json_quote(t.shared), t.activity_at, '', 1 FROM items t WHERE t.shared;
INSERT INTO facts SELECT 'step', t.id, 'item_id', json_quote(t.item_id), i.activity_at, '', 1 FROM steps t JOIN items i ON i.id = t.item_id;
INSERT INTO facts SELECT 'step', t.id, 'title', json_quote(t.title), i.activity_at, '', 1 FROM steps t JOIN items i ON i.id = t.item_id;
INSERT INTO facts SELECT 'step', t.id, 'done', json_quote(t.done), i.activity_at, '', 1 FROM steps t JOIN items i ON i.id = t.item_id;
INSERT INTO facts SELECT 'step', t.id, 'created_at', json_quote(t.created_at), i.activity_at, '', 1 FROM steps t JOIN items i ON i.id = t.item_id;
INSERT INTO facts SELECT 'entry', t.id, 'item_id', json_quote(t.item_id), t.at, '', 1 FROM entries t JOIN items i ON i.id = t.item_id WHERE t.reference = '' AND (t.who = 'you' OR i.kind <> 'mail');
INSERT INTO facts SELECT 'entry', t.id, 'at', json_quote(t.at), t.at, '', 1 FROM entries t JOIN items i ON i.id = t.item_id WHERE t.reference = '' AND (t.who = 'you' OR i.kind <> 'mail');
INSERT INTO facts SELECT 'entry', t.id, 'who', json_quote(t.who), t.at, '', 1 FROM entries t JOIN items i ON i.id = t.item_id WHERE t.reference = '' AND (t.who = 'you' OR i.kind <> 'mail');
INSERT INTO facts SELECT 'entry', t.id, 'name', json_quote(t.name), t.at, '', 1 FROM entries t JOIN items i ON i.id = t.item_id WHERE t.reference = '' AND (t.who = 'you' OR i.kind <> 'mail');
INSERT INTO facts SELECT 'entry', t.id, 'text', json_quote(t.text), t.at, '', 1 FROM entries t JOIN items i ON i.id = t.item_id WHERE t.reference = '' AND (t.who = 'you' OR i.kind <> 'mail');
INSERT INTO facts SELECT 'list', t.id, 'name', json_quote(t.name), t.created_at, '', 1 FROM lists t;
INSERT INTO facts SELECT 'list', t.id, 'created_at', json_quote(t.created_at), t.created_at, '', 1 FROM lists t;
UPDATE sync SET at = COALESCE((SELECT MAX(at) FROM facts), 0);
