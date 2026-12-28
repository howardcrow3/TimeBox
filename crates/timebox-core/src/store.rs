use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::{
    repeat, Account, Draft, Edit, Entry, Item, Kind, List, Member, NewItem, Repeat, State, Step,
    Who, Zone,
};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("the task database could not be used: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("that task is not there any more")]
    NotFound,
    #[error("write something first")]
    Empty,
    #[error("this database was made by a newer version of TimeBox")]
    TooNew,
    #[error("the {days}-day trial has ended, so TimeBox is view only. You can still look at everything and export it", days = crate::TRIAL_DAYS)]
    TrialEnded,
}

type Result<T> = std::result::Result<T, StoreError>;

/// Each entry brings the database from one version to the next. Only ever add to the end.
const MIGRATIONS: &[&str] = &[
    "
CREATE TABLE lists (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE items (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  ask TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('mail','ai','own')),
  service TEXT NOT NULL,
  reference TEXT NOT NULL,
  project TEXT NOT NULL,
  sender TEXT NOT NULL,
  url TEXT NOT NULL,
  icon TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('open','working','done')),
  priority INTEGER NOT NULL,
  due INTEGER,
  all_day INTEGER NOT NULL DEFAULT 0,
  repeat TEXT CHECK (repeat IN ('daily','weekdays','weekly','monthly','yearly')),
  repeat_day INTEGER,
  list_id TEXT REFERENCES lists (id) ON DELETE SET NULL,
  repeated_from TEXT REFERENCES items (id) ON DELETE SET NULL,
  snooze_until INTEGER,
  options TEXT NOT NULL,
  draft TEXT,
  created_at INTEGER NOT NULL,
  activity_at INTEGER NOT NULL,
  done_at INTEGER
) STRICT;
CREATE UNIQUE INDEX one_per_reference ON items (service, reference) WHERE reference <> '';
CREATE INDEX items_by_list ON items (list_id);
CREATE INDEX items_by_repeated_from ON items (repeated_from);
CREATE TABLE steps (
  id TEXT PRIMARY KEY,
  item_id TEXT NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  done INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX steps_by_item ON steps (item_id);
CREATE TABLE entries (
  id TEXT PRIMARY KEY,
  item_id TEXT NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  at INTEGER NOT NULL,
  who TEXT NOT NULL CHECK (who IN ('you','ai','other')),
  name TEXT NOT NULL,
  text TEXT NOT NULL
) STRICT;
CREATE INDEX entries_by_item ON entries (item_id, at);
",
    "
ALTER TABLE items ADD COLUMN mark TEXT NOT NULL DEFAULT '';
ALTER TABLE entries ADD COLUMN reference TEXT NOT NULL DEFAULT '';
CREATE UNIQUE INDEX one_entry_per_reference ON entries (item_id, reference) WHERE reference <> '';
CREATE TABLE accounts (
  id TEXT PRIMARY KEY,
  service TEXT NOT NULL,
  address TEXT NOT NULL,
  added_at INTEGER NOT NULL,
  checked_at INTEGER,
  problem TEXT NOT NULL DEFAULT '',
  UNIQUE (service, address)
) STRICT;
",
    // What a connector has already read, kept apart from tasks so that a deleted one stays deleted.
    "
CREATE TABLE seen (
  service TEXT NOT NULL,
  reference TEXT NOT NULL,
  mark TEXT NOT NULL,
  judged TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (service, reference)
) STRICT;
INSERT INTO seen (service, reference, mark) SELECT service, reference, mark FROM items WHERE reference <> '';
ALTER TABLE items DROP COLUMN mark;
",
    "
CREATE TABLE settings (
  name TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;
",
    include_str!("migrations/5.sql"),
    include_str!("migrations/6.sql"),
];

pub struct Store {
    pub(crate) conn: Connection,
    zone: Zone,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::ready(conn)
    }

    pub fn in_memory() -> Result<Self> {
        Self::ready(Connection::open_in_memory()?)
    }

    fn ready(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: usize = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > MIGRATIONS.len() {
            return Err(StoreError::TooNew);
        }
        for (n, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", n + 1)?;
            tx.commit()?;
        }
        Ok(Self {
            conn,
            zone: Zone::default(),
        })
    }

    pub fn zone(&self) -> Zone {
        self.zone
    }

    /// Where the person is, for a server that is somewhere else.
    pub fn set_zone(&mut self, zone: Zone) {
        self.zone = zone;
    }

    pub fn items(&self) -> Result<Vec<Item>> {
        let mut q = self
            .conn
            .prepare("SELECT * FROM items ORDER BY activity_at DESC, id")?;
        let rows = q.query_map([], item)?;
        let mut items: Vec<Item> = rows.collect::<rusqlite::Result<_>>()?;
        let mut steps: HashMap<String, Vec<Step>> = HashMap::new();
        let mut q = self
            .conn
            .prepare("SELECT id, title, done, item_id FROM steps ORDER BY created_at, id")?;
        for row in q.query_map([], |r| Ok((r.get(3)?, step(r)?)))? {
            let (id, step) = row?;
            steps.entry(id).or_default().push(step);
        }
        for i in &mut items {
            i.steps = steps.remove(&i.id).unwrap_or_default();
        }
        Ok(items)
    }

    pub fn item(&self, id: &str) -> Result<Item> {
        let mut found = self
            .conn
            .query_row("SELECT * FROM items WHERE id = ?1", [id], item)
            .optional()?
            .ok_or(StoreError::NotFound)?;
        let mut q = self.conn.prepare(
            "SELECT id, title, done FROM steps WHERE item_id = ?1 ORDER BY created_at, id",
        )?;
        found.steps = q.query_map([id], step)?.collect::<rusqlite::Result<_>>()?;
        Ok(found)
    }

    /// Oldest first.
    pub fn history(&self, id: &str) -> Result<Vec<Entry>> {
        let mut q = self.conn.prepare(
            "SELECT id, at, who, name, text, reference <> '' FROM entries WHERE item_id = ?1 ORDER BY at, reference, id",
        )?;
        let rows = q.query_map([id], |r| {
            Ok(Entry {
                id: r.get(0)?,
                at: r.get(1)?,
                who: parsed(r, 2, Who::parse)?,
                name: r.get(3)?,
                text: r.get(4)?,
                imported: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds a task. A connector that gives a service and reference already in the list gets the
    /// existing task brought up to date instead, so checking twice never makes two tasks. What the
    /// person may have set (title, star, date, done) is left as it is, and so is a draft unless there is a new one.
    pub fn put(&self, new: &NewItem) -> Result<Item> {
        self.may_change()?;
        let title = new.title.trim();
        if title.is_empty() {
            return Err(StoreError::Empty);
        }
        let now = now();
        let tx = self.conn.unchecked_transaction()?;
        let new_id = self.id_for(new)?;
        // Known from another of the person's devices, and only now read here.
        tx.execute(
            "UPDATE items SET service = ?2, reference = ?3 WHERE id = ?1 AND reference = ''",
            [&new_id, &new.service, &new.reference],
        )?;
        let id: String = tx.query_row(
            "INSERT INTO items (id, title, ask, kind, service, reference, project, sender, url, icon, state,
               priority, due, all_day, options, draft, created_at, activity_at, shared)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'open', ?11, ?12, ?16, ?13, ?14, ?15, ?15, ?4 = 'ai')
             ON CONFLICT (service, reference) WHERE reference <> '' DO UPDATE SET
               title = CASE WHEN title_typed THEN title ELSE excluded.title END,
               all_day = CASE WHEN due_typed OR due IS NOT NULL THEN all_day ELSE excluded.all_day END,
               due = CASE WHEN due_typed THEN due ELSE COALESCE(due, excluded.due) END, ask = excluded.ask, project = excluded.project, sender = excluded.sender,
               url = excluded.url, icon = excluded.icon, options = excluded.options,
               draft = COALESCE(excluded.draft, draft)
             RETURNING id",
            params![
                new_id,
                title,
                new.ask,
                new.kind.as_str(),
                new.service,
                new.reference,
                new.project,
                new.from,
                new.url,
                new.icon,
                new.priority.clamp(1, 3),
                new.due,
                json(&new.options),
                new.draft.as_ref().map(json),
                now,
                new.all_day,
            ],
            |r| r.get(0),
        )?;
        tx.commit()?;
        self.item(&id)
    }

    /// Adds a line a connector read somewhere else, once. True when it was not there before.
    pub fn import_entry(
        &self,
        id: &str,
        reference: &str,
        at: i64,
        who: Who,
        name: &str,
        text: &str,
    ) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        // The task is as recent as its newest line, not as the moment it was read.
        let first: bool = tx.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM entries WHERE item_id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        let new = tx.execute(
            "INSERT INTO entries (id, item_id, at, who, name, text, reference) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (item_id, reference) WHERE reference <> '' DO NOTHING",
            params![new_id(), id, at, who.as_str(), name, text, reference],
        )? > 0;
        if new {
            tx.execute(
                "UPDATE items SET activity_at = CASE WHEN ?3 THEN ?2 ELSE MAX(activity_at, ?2) END WHERE id = ?1",
                params![id, at, first],
            )?;
        }
        tx.commit()?;
        Ok(new)
    }

    /// The task a service made from `reference`, if it is still there.
    pub fn made_from(&self, service: &str, reference: &str) -> Result<Option<Item>> {
        let id: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM items WHERE service = ?1 AND reference = ?2",
                [service, reference],
                |r| r.get(0),
            )
            .optional()?;
        // Or one that another device made from it, which was not read here yet.
        let id = id.unwrap_or(self.mail_id(service, reference)?);
        match self.item(&id) {
            Err(StoreError::NotFound) => Ok(None),
            found => found.map(Some),
        }
    }

    /// Remembers which version of something in a service was read. It stays when its task is deleted.
    pub fn set_mark(&self, service: &str, reference: &str, mark: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO seen (service, reference, mark) VALUES (?1, ?2, ?3)
             ON CONFLICT DO UPDATE SET mark = excluded.mark",
            [service, reference, mark],
        )?;
        Ok(())
    }

    /// The marks of what a service read whose reference starts with `prefix`, by the rest of it.
    pub fn marks(&self, service: &str, prefix: &str) -> Result<HashMap<String, String>> {
        let mut q = self
            .conn
            .prepare("SELECT reference, mark FROM seen WHERE service = ?1")?;
        let rows = q.query_map([service], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
        let mut out = HashMap::new();
        for row in rows {
            let (reference, mark) = row?;
            if let Some(rest) = reference.strip_prefix(prefix) {
                out.insert(rest.to_string(), mark);
            }
        }
        Ok(out)
    }

    /// The newest message an AI has looked at in `reference`. Empty when it has not.
    pub fn judged(&self, service: &str, reference: &str) -> Result<String> {
        let found = self
            .conn
            .query_row(
                "SELECT judged FROM seen WHERE service = ?1 AND reference = ?2",
                [service, reference],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.unwrap_or_default())
    }

    pub fn set_judged(&self, service: &str, reference: &str, message: &str) -> Result<()> {
        self.one(self.conn.execute(
            "UPDATE seen SET judged = ?3 WHERE service = ?1 AND reference = ?2",
            [service, reference, message],
        )?)
    }

    pub fn set_draft(&self, id: &str, draft: Option<&Draft>) -> Result<()> {
        self.may_change()?;
        self.change(
            "UPDATE items SET draft = ?2 WHERE id = ?1",
            id,
            draft.map(json),
        )
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut q = self.conn.prepare(
            "SELECT id, service, address, checked_at, problem FROM accounts ORDER BY added_at, rowid",
        )?;
        let rows = q.query_map([], |r| {
            Ok(Account {
                id: r.get(0)?,
                service: r.get(1)?,
                address: r.get(2)?,
                checked_at: r.get(3)?,
                problem: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Signing in to the same address again keeps its account and clears its problem.
    pub fn add_account(&self, service: &str, address: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO accounts (id, service, address, added_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (service, address) DO UPDATE SET problem = ''",
            params![new_id(), service, address, now()],
        )?;
        Ok(())
    }

    /// Records how a check went. An empty `problem` means it worked.
    pub fn checked(&self, account: &str, problem: &str) -> Result<()> {
        self.one(self.conn.execute(
            "UPDATE accounts SET problem = ?2, checked_at = CASE WHEN ?2 = '' THEN ?3 ELSE checked_at END WHERE id = ?1",
            params![account, problem, now()],
        )?)
    }

    /// The tasks that came from it stay.
    pub fn delete_account(&self, account: &str) -> Result<()> {
        self.one(
            self.conn
                .execute("DELETE FROM accounts WHERE id = ?1", [account])?,
        )
    }

    pub fn add_entry(&self, id: &str, who: Who, name: &str, text: &str) -> Result<()> {
        self.may_change()?;
        let text = text.trim();
        if text.is_empty() {
            return Err(StoreError::Empty);
        }
        let tx = self.conn.unchecked_transaction()?;
        self.touch(id)?;
        // Two lines in the same moment still have an order on every device.
        let last: Option<i64> = tx.query_row(
            "SELECT MAX(at) FROM entries WHERE item_id = ?1 AND reference = ''",
            [id],
            |r| r.get(0),
        )?;
        let now = last.map_or(now(), |l| now().max(l + 1));
        tx.execute(
            "INSERT INTO entries (id, item_id, at, who, name, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![new_id(), id, now, who.as_str(), name, text],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Marks a task done. A repeating one is followed by a fresh copy due the next time.
    pub fn finish(&self, id: &str) -> Result<()> {
        self.may_change()?;
        let now = now();
        let was = self.item(id)?;
        if was.state == State::Done {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        self.change(
            "UPDATE items SET state = 'done', done_at = ?2 WHERE id = ?1",
            id,
            now,
        )?;
        if let (Some(every), Some(due)) = (was.repeat, was.due) {
            let day: Option<u32> =
                tx.query_row("SELECT repeat_day FROM items WHERE id = ?1", [id], |r| {
                    r.get(0)
                })?;
            if let Some(next) = repeat::next(self.zone, every, due, day, now) {
                // Finished on two devices at once, it still comes back as one task.
                let new_id = id_from(&format!("{id} {due}"));
                let new = tx.execute(
                    "INSERT INTO items (id, title, ask, kind, service, reference, project, sender, url, icon, state,
                       priority, due, all_day, repeat, repeat_day, list_id, repeated_from, options, created_at, activity_at,
                       shared, title_typed, due_typed)
                     SELECT ?2, title, ask, kind, service, '', project, sender, url, icon, 'open',
                       priority, ?3, all_day, repeat, repeat_day, list_id, id, '[]', ?4, ?4,
                       shared, title_typed, due_typed FROM items WHERE id = ?1
                     ON CONFLICT DO NOTHING",
                    params![id, new_id, next, now],
                )?;
                for (n, s) in was.steps.iter().enumerate().filter(|_| new > 0) {
                    tx.execute(
                        "INSERT INTO steps (id, item_id, title, created_at) VALUES (?1, ?2, ?3, ?4)",
                        params![id_from(&format!("{new_id} {}", s.id)), new_id, s.title, now + n as i64],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Takes back [`Store::finish`]. The copy made for the next time goes too, unless the person has
    /// already done something with it.
    pub fn reopen(&self, id: &str) -> Result<()> {
        self.may_change()?;
        let tx = self.conn.unchecked_transaction()?;
        self.change(
            "UPDATE items SET state = 'open', done_at = NULL, activity_at = ?2 WHERE id = ?1",
            id,
            now(),
        )?;
        tx.execute(
            "DELETE FROM items WHERE repeated_from = ?1 AND state = 'open' AND activity_at = created_at",
            [id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn edit(&self, id: &str, e: &Edit) -> Result<()> {
        self.may_change()?;
        let title = e.title.trim();
        if title.is_empty() {
            return Err(StoreError::Empty);
        }
        // Something can only come back on a date, so without one it does not repeat.
        let every = e.due.and(e.repeat);
        let was = self.item(id)?;
        // Keep the day it was first set for: a task for the 31st goes back to the 31st after February.
        let same = was.due == e.due && was.repeat == every;
        let day = e.due.and_then(|due| repeat::day_of_month(self.zone, due));
        self.conn.execute(
            "UPDATE items SET title = ?2, priority = ?3, due = ?4, all_day = ?5, repeat = ?6, list_id = ?7,
               repeat_day = CASE WHEN ?8 THEN repeat_day ELSE ?9 END,
               title_typed = title_typed OR title <> ?2,
               due_typed = due_typed OR due IS NOT ?4 OR all_day <> ?5 OR repeat IS NOT ?6, activity_at = MAX(?10, created_at + 1)
             WHERE id = ?1",
            params![
                id,
                title,
                e.priority.clamp(1, 3),
                e.due,
                e.all_day,
                every.map(Repeat::as_str),
                e.list,
                same,
                day,
                now(),
            ],
        )?;
        Ok(())
    }

    /// For good, with its history and steps.
    pub fn delete(&self, id: &str) -> Result<()> {
        self.may_change()?;
        self.one(self.conn.execute("DELETE FROM items WHERE id = ?1", [id])?)
    }

    pub fn add_step(&self, id: &str, title: &str) -> Result<()> {
        self.may_change()?;
        let title = title.trim();
        if title.is_empty() {
            return Err(StoreError::Empty);
        }
        let tx = self.conn.unchecked_transaction()?;
        self.touch(id)?;
        tx.execute(
            // Always after the last one, so that they are in the same order on every device.
            "INSERT INTO steps (id, item_id, title, created_at) VALUES (?1, ?2, ?3,
               MAX(?4, (SELECT COALESCE(MAX(created_at) + 1, 0) FROM steps WHERE item_id = ?2)))",
            params![new_id(), id, title, now()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn check_step(&self, step: &str, done: bool) -> Result<()> {
        self.may_change()?;
        let tx = self.conn.unchecked_transaction()?;
        let id: Option<String> = tx
            .query_row(
                "UPDATE steps SET done = ?2 WHERE id = ?1 RETURNING item_id",
                params![step, done],
                |r| r.get(0),
            )
            .optional()?;
        self.touch(&id.ok_or(StoreError::NotFound)?)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_step(&self, step: &str) -> Result<()> {
        self.may_change()?;
        self.one(
            self.conn
                .execute("DELETE FROM steps WHERE id = ?1", [step])?,
        )
    }

    /// What the person writes on a task. When an AI had asked something, its question joins the
    /// history above the answer, and the task waits for the AI.
    pub fn reply(&self, id: &str, text: &str) -> Result<()> {
        self.may_change()?;
        let item = self.item(id)?;
        let asked = item.kind == Kind::Ai && item.state == State::Open;
        if asked && !text.trim().is_empty() {
            self.add_entry(id, Who::Ai, &item.from, &item.ask)?;
        }
        self.add_entry(id, Who::You, "You", text)?;
        if asked {
            self.conn
                .execute("UPDATE items SET state = 'working' WHERE id = ?1", [id])?;
        }
        Ok(())
    }

    /// An AI needs something from the person. Not on a task about an email, which no AI service sees.
    pub fn ask(
        &self,
        id: &str,
        service: &str,
        name: &str,
        ask: &str,
        options: &[String],
    ) -> Result<()> {
        self.may_change()?;
        self.one(self.conn.execute(
            "UPDATE items SET kind = 'ai', shared = 1, service = ?2, sender = ?3, ask = ?4, options = ?5, state = 'open',
               done_at = NULL, snooze_until = NULL, activity_at = ?6 WHERE id = ?1 AND kind <> 'mail'",
            params![id, service, name, ask, json(options), now()],
        )?)
    }

    /// Lets the person's AI services see a task when they reach it from elsewhere, or stops that.
    /// Never a task about an email.
    pub fn share(&self, id: &str, shared: bool) -> Result<()> {
        self.may_change()?;
        self.change(
            "UPDATE items SET shared = ?2 WHERE id = ?1 AND kind <> 'mail'",
            id,
            shared,
        )
    }

    /// Changes when another program, such as an AI app's connector, has written to the database.
    pub fn version(&self) -> Result<i64> {
        Ok(self
            .conn
            .pragma_query_value(None, "data_version", |r| r.get(0))?)
    }

    pub fn setting(&self, name: &str) -> Result<Option<String>> {
        let found = self
            .conn
            .query_row("SELECT value FROM settings WHERE name = ?1", [name], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(found)
    }

    pub fn set_setting(&self, name: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (name, value) VALUES (?1, ?2)
             ON CONFLICT DO UPDATE SET value = excluded.value",
            [name, value],
        )?;
        Ok(())
    }

    /// Forgets every setting whose name starts with `start`.
    pub fn clear_settings(&self, start: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM settings WHERE substr(name, 1, length(?1)) = ?1",
            [start],
        )?;
        Ok(())
    }

    /// Who shares these tasks, oldest first.
    pub fn members(&self) -> Result<Vec<Member>> {
        let mut q = self.conn.prepare(
            "SELECT id, role, name, keys, created_at FROM members ORDER BY created_at, id",
        )?;
        let rows = q.query_map([], |r| {
            Ok(Member {
                id: r.get(0)?,
                role: r.get(1)?,
                name: r.get(2)?,
                keys: r.get(3)?,
                since: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds one, or gives a known one its new name.
    pub fn add_member(&self, id: &str, role: &str, name: &str, keys: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO members (id, role, name, keys, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT DO UPDATE SET name = excluded.name WHERE name <> excluded.name",
            params![id, role, name, keys, now()],
        )?;
        Ok(())
    }

    pub fn remove_member(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM members WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Stops keeping who shares the tasks, without telling the others. For when this device leaves.
    pub fn forget_members(&self) -> Result<()> {
        self.conn.execute_batch(
            "BEGIN;
             UPDATE sync SET quiet = 1;
             DELETE FROM members;
             DELETE FROM facts WHERE kind = 'member';
             UPDATE sync SET quiet = 0;
             COMMIT;",
        )?;
        Ok(())
    }

    pub fn lists(&self) -> Result<Vec<List>> {
        let mut q = self
            .conn
            .prepare("SELECT id, name FROM lists ORDER BY created_at, id")?;
        let rows = q.query_map([], |r| {
            Ok(List {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_list(&self, name: &str) -> Result<List> {
        self.may_change()?;
        let name = name.trim();
        if name.is_empty() {
            return Err(StoreError::Empty);
        }
        let list = List {
            id: new_id(),
            name: name.into(),
        };
        self.conn.execute(
            "INSERT INTO lists (id, name, created_at) VALUES (?1, ?2,
               MAX(?3, (SELECT COALESCE(MAX(created_at) + 1, 0) FROM lists)))",
            params![list.id, list.name, now()],
        )?;
        Ok(list)
    }

    /// The tasks on it stay, on no list.
    pub fn delete_list(&self, id: &str) -> Result<()> {
        self.may_change()?;
        self.one(self.conn.execute("DELETE FROM lists WHERE id = ?1", [id])?)
    }

    fn touch(&self, id: &str) -> Result<()> {
        self.change(
            "UPDATE items SET activity_at = MAX(?2, created_at + 1) WHERE id = ?1",
            id,
            now(),
        )
    }

    fn one(&self, changed: usize) -> Result<()> {
        match changed {
            0 => Err(StoreError::NotFound),
            _ => Ok(()),
        }
    }

    /// Hides the task until a time. `None` brings it back now.
    pub fn snooze(&self, id: &str, until: Option<i64>) -> Result<()> {
        self.may_change()?;
        self.change(
            "UPDATE items SET snooze_until = ?2 WHERE id = ?1",
            id,
            until,
        )
    }

    fn change(&self, sql: &str, id: &str, value: impl rusqlite::ToSql) -> Result<()> {
        self.one(self.conn.execute(sql, params![id, value])?)
    }
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The same id on every device for the same text.
fn id_from(text: &str) -> String {
    uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, text.as_bytes()).to_string()
}

pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn step(r: &Row) -> rusqlite::Result<Step> {
    Ok(Step {
        id: r.get(0)?,
        title: r.get(1)?,
        done: r.get(2)?,
    })
}

fn json<T: serde::Serialize + ?Sized>(v: &T) -> String {
    serde_json::to_string(v).expect("plain text and lists always become JSON")
}

fn parsed<T>(r: &Row, col: usize, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let s: String = r.get(col)?;
    parse(&s).ok_or_else(|| bad(col, format!("unknown value {s}")))
}

fn bad(col: usize, why: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, why.into())
}

fn item(r: &Row) -> rusqlite::Result<Item> {
    let col = |n: &str| r.as_ref().column_index(n);
    let draft: Option<String> = r.get("draft")?;
    let options: String = r.get("options")?;
    Ok(Item {
        id: r.get("id")?,
        title: r.get("title")?,
        ask: r.get("ask")?,
        kind: parsed(r, col("kind")?, Kind::parse)?,
        service: r.get("service")?,
        reference: r.get("reference")?,
        project: r.get("project")?,
        from: r.get("sender")?,
        url: r.get("url")?,
        icon: r.get("icon")?,
        state: parsed(r, col("state")?, State::parse)?,
        priority: r.get("priority")?,
        due: r.get("due")?,
        all_day: r.get("all_day")?,
        repeat: r
            .get::<_, Option<String>>("repeat")?
            .and_then(|s| Repeat::parse(&s)),
        list: r.get("list_id")?,
        steps: vec![],
        snooze_until: r.get("snooze_until")?,
        options: serde_json::from_str(&options).map_err(|e| bad(0, e.to_string()))?,
        draft: draft
            .map(|d| serde_json::from_str(&d))
            .transpose()
            .map_err(|e| bad(0, e.to_string()))?,
        created_at: r.get("created_at")?,
        activity_at: r.get("activity_at")?,
        done_at: r.get("done_at")?,
        shared: r.get("shared")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(reference: &str, title: &str) -> NewItem {
        NewItem {
            kind: Kind::Mail,
            service: "gmail".into(),
            reference: reference.into(),
            from: "A shop".into(),
            options: vec!["Yes".into(), "No".into()],
            draft: Some(Draft {
                service: "gmail".into(),
                to: "a@example.com".into(),
                body: "Hi".into(),
            }),
            ..NewItem::own(title)
        }
    }

    #[test]
    fn a_task_keeps_everything_it_was_given() {
        let s = Store::in_memory().unwrap();
        let i = s.put(&mail("t1", " Ship the camera ")).unwrap();
        assert_eq!(i.title, "Ship the camera");
        assert_eq!((i.kind, i.state), (Kind::Mail, State::Open));
        assert_eq!(i.options, ["Yes", "No"]);
        assert_eq!(i.draft.as_ref().unwrap().to, "a@example.com");
        assert_eq!(s.items().unwrap(), [i]);
    }

    #[test]
    fn the_same_email_twice_is_one_task_and_keeps_its_history() {
        let s = Store::in_memory().unwrap();
        let a = s.put(&mail("t1", "Old")).unwrap();
        s.add_entry(&a.id, Who::You, "You", "On it").unwrap();
        s.finish(&a.id).unwrap();
        let b = s.put(&mail("t1", "New")).unwrap();
        assert_eq!(
            (b.id.as_str(), b.title.as_str(), b.state),
            (a.id.as_str(), "New", State::Done)
        );
        assert_eq!(s.items().unwrap().len(), 1);
        assert_eq!(s.history(&a.id).unwrap().len(), 1);
    }

    #[test]
    fn own_tasks_are_never_merged() {
        let s = Store::in_memory().unwrap();
        s.put(&NewItem::own("Milk")).unwrap();
        s.put(&NewItem::own("Milk")).unwrap();
        assert_eq!(s.items().unwrap().len(), 2);
    }

    #[test]
    fn history_reads_in_order() {
        let s = Store::in_memory().unwrap();
        let i = s.put(&NewItem::own("Milk")).unwrap();
        for t in ["one", "two", "three"] {
            s.add_entry(&i.id, Who::You, "You", t).unwrap();
        }
        let h = s.history(&i.id).unwrap();
        assert_eq!(
            h.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(),
            ["one", "two", "three"]
        );
    }

    #[test]
    fn finish_reopen_and_snooze() {
        let s = Store::in_memory().unwrap();
        let id = s.put(&NewItem::own("Milk")).unwrap().id;
        s.finish(&id).unwrap();
        assert!(s.item(&id).unwrap().done_at.is_some());
        s.reopen(&id).unwrap();
        let i = s.item(&id).unwrap();
        assert_eq!((i.state, i.done_at), (State::Open, None));
        s.snooze(&id, Some(99)).unwrap();
        assert_eq!(s.item(&id).unwrap().snooze_until, Some(99));
        s.snooze(&id, None).unwrap();
        assert_eq!(s.item(&id).unwrap().snooze_until, None);
    }

    fn edit(i: &Item) -> Edit {
        Edit {
            title: i.title.clone(),
            priority: i.priority,
            due: i.due,
            all_day: i.all_day,
            repeat: i.repeat,
            list: i.list.clone(),
        }
    }

    #[test]
    fn a_repeating_task_comes_back_once_with_its_steps_unticked() {
        let s = Store::in_memory().unwrap();
        let i = s.put(&NewItem::own("Water plants")).unwrap();
        let due = now() + 60_000;
        s.edit(
            &i.id,
            &Edit {
                due: Some(due),
                repeat: Some(Repeat::Weekly),
                ..edit(&i)
            },
        )
        .unwrap();
        s.add_step(&i.id, "Kitchen").unwrap();
        s.check_step(&s.item(&i.id).unwrap().steps[0].id, true)
            .unwrap();
        s.finish(&i.id).unwrap();
        s.finish(&i.id).unwrap();
        let open: Vec<_> = s
            .items()
            .unwrap()
            .into_iter()
            .filter(|i| i.state == State::Open)
            .collect();
        assert_eq!(open.len(), 1);
        assert!(open[0].due.unwrap() > due);
        assert_eq!(
            (open[0].steps[0].title.as_str(), open[0].steps[0].done),
            ("Kitchen", false)
        );

        s.reopen(&i.id).unwrap();
        assert_eq!(s.items().unwrap().len(), 1, "undo takes the next one back");

        s.finish(&i.id).unwrap();
        let next = s
            .items()
            .unwrap()
            .into_iter()
            .find(|i| i.state == State::Open)
            .unwrap();
        s.add_step(&next.id, "Balcony").unwrap();
        s.reopen(&i.id).unwrap();
        assert_eq!(
            s.items().unwrap().len(),
            2,
            "but not once it has been changed"
        );
    }

    #[test]
    fn a_task_without_a_date_does_not_repeat() {
        let s = Store::in_memory().unwrap();
        let i = s.put(&NewItem::own("Milk")).unwrap();
        s.edit(
            &i.id,
            &Edit {
                repeat: Some(Repeat::Daily),
                ..edit(&i)
            },
        )
        .unwrap();
        assert_eq!(s.item(&i.id).unwrap().repeat, None);
    }

    #[test]
    fn deleting_a_list_keeps_its_tasks_and_deleting_a_task_takes_everything_with_it() {
        let s = Store::in_memory().unwrap();
        let l = s.add_list("Home").unwrap();
        let i = s.put(&NewItem::own("Milk")).unwrap();
        s.edit(
            &i.id,
            &Edit {
                list: Some(l.id.clone()),
                ..edit(&i)
            },
        )
        .unwrap();
        assert_eq!(s.item(&i.id).unwrap().list.as_ref(), Some(&l.id));
        s.delete_list(&l.id).unwrap();
        assert_eq!(s.item(&i.id).unwrap().list, None);
        s.add_step(&i.id, "Oat").unwrap();
        s.add_entry(&i.id, Who::You, "You", "x").unwrap();
        s.delete(&i.id).unwrap();
        let left: i64 = s
            .conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM steps) + (SELECT COUNT(*) FROM entries)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn what_was_read_is_remembered_without_its_task() {
        let s = Store::in_memory().unwrap();
        let i = s.put(&mail("a/t1", "Sign")).unwrap();
        s.set_mark("gmail", "a/t1", "7").unwrap();
        s.set_judged("gmail", "a/t1", "m1").unwrap();
        s.set_mark("gmail", "a/t1", "8").unwrap();
        assert_eq!(s.made_from("gmail", "a/t1").unwrap(), Some(i.clone()));
        s.delete(&i.id).unwrap();
        assert_eq!(s.made_from("gmail", "a/t1").unwrap(), None);
        assert_eq!(s.marks("gmail", "a/").unwrap()["t1"], "8");
        assert_eq!(s.judged("gmail", "a/t1").unwrap(), "m1");
        assert_eq!(s.judged("gmail", "a/t2").unwrap(), "");
    }

    #[test]
    fn a_draft_stays_until_it_is_cleared() {
        let s = Store::in_memory().unwrap();
        let i = s.put(&mail("t1", "Sign")).unwrap();
        let again = NewItem {
            draft: None,
            ..mail("t1", "Sign")
        };
        assert!(s.put(&again).unwrap().draft.is_some());
        s.set_draft(&i.id, None).unwrap();
        assert!(s.put(&again).unwrap().draft.is_none());
    }

    #[test]
    fn empty_text_and_missing_tasks_are_refused() {
        let s = Store::in_memory().unwrap();
        assert!(matches!(s.put(&NewItem::own("  ")), Err(StoreError::Empty)));
        assert!(matches!(s.finish("nope"), Err(StoreError::NotFound)));
        assert!(matches!(
            s.add_entry("nope", Who::You, "You", "x"),
            Err(StoreError::NotFound)
        ));
    }

    #[test]
    fn a_database_from_before_syncing_is_all_handed_out_except_email() {
        let conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..4] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 4).unwrap();
        conn.execute_batch(
            "INSERT INTO lists VALUES ('l', 'Home', 1);
             INSERT INTO items (id, title, ask, kind, service, reference, project, sender, url, icon, state, priority,
               list_id, options, created_at, activity_at) VALUES
               ('own', 'Milk', '', 'own', '', '', '', '', '', '', 'open', 3, 'l', '[]', 1, 5),
               ('mail', 'Secret', 'Secret', 'mail', 'gmail', 'a/t', '', 'Secret', 'Secret', '', 'open', 1, NULL, '[]', 1, 6),
               ('ai', 'Pick', 'Which?', 'ai', 'claude', '', '', 'Claude', '', '', 'open', 2, NULL, '[\"A\"]', 1, 7);
             INSERT INTO steps VALUES ('s2', 'own', 'First', 0), ('s1', 'own', 'Second', 1);
             INSERT INTO entries (id, item_id, at, who, name, text, reference) VALUES
               ('e1', 'mail', 3, 'other', 'Secret', 'Secret', 'm1'), ('e2', 'mail', 4, 'you', 'You', 'Mine', '');",
        )
        .unwrap();
        let old = Store::ready(conn).unwrap();
        old.sync_as("old", b"key").unwrap();
        let mut out = old.everything(crate::Scope::Private).unwrap();
        assert!(!serde_json::to_string(&out).unwrap().contains("Secret"));
        out.extend(old.everything(crate::Scope::Shared).unwrap());
        assert_eq!(
            old.outgoing(crate::Scope::Private, 0).unwrap().0.len(),
            out.iter()
                .filter(|c| c.id != "ai" || c.field == "shared")
                .count()
        );
        let new = Store::in_memory().unwrap();
        new.apply(&out).unwrap();
        let steps = |s: &Store| s.item("own").unwrap().steps;
        assert_eq!(steps(&new), steps(&old));
        assert_eq!(steps(&new)[0].title, "First");
        assert_eq!(new.item("own").unwrap(), old.item("own").unwrap());
        assert_eq!(new.item("ai").unwrap(), old.item("ai").unwrap());
        assert_eq!(
            (new.items().unwrap().len(), new.lists().unwrap().len()),
            (3, 1)
        );
    }

    #[test]
    fn tasks_are_still_there_after_a_restart_and_a_newer_database_is_left_alone() {
        let path = std::env::temp_dir().join(format!("timebox-{}.db", uuid::Uuid::new_v4()));
        Store::open(&path)
            .unwrap()
            .put(&NewItem::own("Milk"))
            .unwrap();
        let s = Store::open(&path).unwrap();
        assert_eq!(s.items().unwrap()[0].title, "Milk");
        s.conn.pragma_update(None, "user_version", 99).unwrap();
        drop(s);
        assert!(matches!(Store::open(&path), Err(StoreError::TooNew)));
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", path.display()));
        }
    }
}
