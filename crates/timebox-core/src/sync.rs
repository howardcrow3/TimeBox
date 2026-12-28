//! Keeping the same tasks on several devices. The database notes every change by itself (see
//! `migrations/5.sql`); this hands those changes out and takes in the ones from elsewhere.
//!
//! - Each value of a task, step, list or line of history has the time it last changed, and the newest
//!   wins. Of two from the same moment, the one from the device with the larger name wins. So every
//!   device that has seen the same changes, in any order, shows the same tasks.
//! - A deletion is a change with an empty `field`. It beats everything older. A thing exists while its
//!   first value (`created_at`, or `item_id` for steps and history) is newer than its deletion.
//! - Nothing that came out of an email is handed out: no subject, sender, text, link or draft, and no
//!   date or title an AI took from it. A task about an email has the same id on every device, made with
//!   a key only they have. A device that has not read the email shows [`EMAIL`] as its title.
use std::collections::{BTreeMap, BTreeSet};

use hmac::{Hmac, Mac};
use rusqlite::types::Value as Sql;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::store::new_id;
use crate::{Kind, NewItem, Store, StoreError};

type Result<T> = std::result::Result<T, StoreError>;

const EMAIL: &str = "An email task on your computer";

macro_rules! things {
    ($($var:ident $text:literal $table:literal $first:literal [$($field:literal)+];)+) => {
        /// What a change is about.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum Thing { $($var),+ }
        impl Thing {
            fn as_str(self) -> &'static str { match self { $(Self::$var => $text),+ } }
            fn parse(s: &str) -> Option<Self> { match s { $($text => Some(Self::$var),)+ _ => None } }
            fn table(self) -> &'static str { match self { $(Self::$var => $table),+ } }
            /// The value a thing always gets when it is made, and never after.
            fn first(self) -> &'static str { match self { $(Self::$var => $first),+ } }
            fn fields(self) -> &'static [&'static str] { match self { $(Self::$var => &[$($field),+]),+ } }
        }
    };
}
// In the order they have to be made in.
things! {
    List "list" "lists" "created_at" ["name" "created_at"];
    Task "task" "items" "created_at" [
        "title" "ask" "kind" "service" "project" "sender" "url" "icon" "state" "priority" "due" "all_day"
        "repeat" "repeat_day" "list_id" "repeated_from" "snooze_until" "options" "draft" "created_at"
        "activity_at" "done_at" "shared"
    ];
    Step "step" "steps" "item_id" ["item_id" "title" "done" "created_at"];
    Entry "entry" "entries" "item_id" ["item_id" "at" "who" "name" "text"];
    Member "member" "members" "created_at" ["role" "name" "keys" "created_at"];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub kind: Thing,
    pub id: String,
    /// Empty when the thing was deleted.
    pub field: String,
    pub value: Value,
    /// Milliseconds since 1970, and always later than any change the device had seen.
    pub at: i64,
    /// The device it was made on.
    pub by: String,
}

/// Which key a change is locked with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Only the person's own devices can read it.
    Private,
    /// Their AI services can too.
    Shared,
}

/// Turns off the triggers for what is written in a transaction.
fn quiet(conn: &Connection, on: bool) -> rusqlite::Result<usize> {
    conn.execute("UPDATE sync SET quiet = ?1", [on])
}

fn mail_id(key: &[u8], service: &str, reference: &str) -> String {
    // "address/thread". Addresses are the same in any case.
    let (address, thread) = reference.rsplit_once('/').unwrap_or(("", reference));
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("a key of any length works");
    mac.update(format!("{service}\n{}\n{thread}", address.to_lowercase()).as_bytes());
    let hash = mac.finalize().into_bytes();
    uuid::Uuid::from_slice(&hash[..16])
        .expect("16 bytes")
        .to_string()
}

fn sql(v: &Value) -> Option<Sql> {
    Some(match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Number(n) => Sql::Integer(n.as_i64()?),
        Value::String(s) => Sql::Text(s.clone()),
        _ => return None,
    })
}

type Facts = BTreeMap<String, Value>;

fn facts(conn: &Connection, kind: Thing, id: &str) -> rusqlite::Result<Facts> {
    let mut q =
        conn.prepare_cached("SELECT field, value FROM facts WHERE kind = ?1 AND id = ?2")?;
    let rows = q.query_map([kind.as_str(), id], |r| {
        Ok((r.get(0)?, r.get::<_, String>(1)?))
    })?;
    rows.map(|r| r.map(|(f, v)| (f, serde_json::from_str(&v).unwrap_or(Value::Null))))
        .collect()
}

impl Store {
    /// Starts sharing between devices. `device` names this one, and `mail_key` is the same on all of the
    /// person's devices. Everything already here counts as not handed out yet.
    pub fn sync_as(&self, device: &str, mail_key: &[u8]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.pragma_update(None, "defer_foreign_keys", true)?;
        quiet(&tx, true)?;
        tx.execute(
            "UPDATE sync SET device = ?1, mail_key = ?2",
            params![device, mail_key],
        )?;
        tx.execute("UPDATE facts SET device = ?1 WHERE device = ''", [device])?;
        let mail: Vec<(String, String, String)> = {
            let mut q = tx.prepare(
                "SELECT id, service, reference FROM items WHERE kind = 'mail' AND reference <> ''",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (old, service, reference) in mail {
            let new = mail_id(mail_key, &service, &reference);
            let taken: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM items WHERE id = ?1)",
                [&new],
                |r| r.get(0),
            )?;
            if taken {
                continue;
            }
            for sql in [
                "UPDATE items SET id = ?2 WHERE id = ?1",
                "UPDATE items SET repeated_from = ?2 WHERE repeated_from = ?1",
                "UPDATE steps SET item_id = ?2 WHERE item_id = ?1",
                "UPDATE entries SET item_id = ?2 WHERE item_id = ?1",
                "UPDATE facts SET id = ?2 WHERE kind = 'task' AND id = ?1",
                "UPDATE facts SET value = json_quote(?2)
                 WHERE field IN ('item_id', 'list_id', 'repeated_from') AND value = json_quote(?1)",
            ] {
                tx.execute(sql, [&old, &new])?;
            }
        }
        quiet(&tx, false)?;
        tx.commit()?;
        Ok(())
    }

    /// The id a new task gets. One about an email gets the same on every device.
    pub(crate) fn id_for(&self, new: &NewItem) -> Result<String> {
        if new.kind == Kind::Mail && !new.reference.is_empty() {
            return self.mail_id(&new.service, &new.reference);
        }
        Ok(new_id())
    }

    pub(crate) fn mail_id(&self, service: &str, reference: &str) -> Result<String> {
        let key: Option<Vec<u8>> = self
            .conn
            .query_row("SELECT mail_key FROM sync", [], |r| r.get(0))?;
        Ok(key.map_or_else(new_id, |k| mail_id(&k, service, reference)))
    }

    /// Whether the person deleted the task about this email, here or on another device.
    pub fn was_deleted(&self, service: &str, reference: &str) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM facts WHERE kind = 'task' AND id = ?1 AND field = '')",
            [self.mail_id(service, reference)?],
            |r| r.get(0),
        )?)
    }

    /// What changed here since `after`, which is what the last call returned, or 0. Changes that came in
    /// through [`Store::apply`] are not among them. When a task moves between scopes, all of it comes
    /// again under the new one, and the old one gets only its new `shared`.
    pub fn outgoing(&self, scope: Scope, after: i64) -> Result<(Vec<Change>, i64)> {
        let tx = self.conn.unchecked_transaction()?;
        let changes = read(&tx, scope, Some(after))?;
        let seq = tx.query_row("SELECT seq FROM sync", [], |r| r.get(0))?;
        Ok((changes, seq))
    }

    /// Everything there is in a scope, wherever it was changed.
    pub fn everything(&self, scope: Scope) -> Result<Vec<Change>> {
        Ok(read(&self.conn, scope, None)?)
    }

    /// Takes in changes from another device. In any order, and any number of times, the result is the same.
    /// Returns whether anything here changed.
    pub fn apply(&self, changes: &[Change]) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        quiet(&tx, true)?;
        let mut touched = BTreeSet::new();
        for c in changes {
            if take(&tx, c)? {
                touched.insert((c.kind, c.id.clone()));
            }
        }
        // What was waiting for one of these, or pointed to it.
        for (kind, id) in touched.clone() {
            if matches!(kind, Thing::List | Thing::Task) {
                let mut q = tx.prepare_cached(
                    "SELECT kind, id FROM facts
                     WHERE field IN ('item_id', 'list_id', 'repeated_from') AND value = json_quote(?1)",
                )?;
                for row in q.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))? {
                    let (kind, id) = row?;
                    if let Some(kind) = Thing::parse(&kind) {
                        touched.insert((kind, id));
                    }
                }
            }
        }
        for (kind, id) in &touched {
            // One that this version can't store must not stop the others.
            tx.execute_batch("SAVEPOINT one")?;
            match show(&tx, *kind, id) {
                Ok(()) => tx.execute_batch("RELEASE one")?,
                Err(rusqlite::Error::SqliteFailure(e, _))
                    if e.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    tx.execute_batch("ROLLBACK TO one; RELEASE one")?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        quiet(&tx, false)?;
        tx.commit()?;
        Ok(!touched.is_empty())
    }

    /// Forgets, only here, the tasks AI services may not see. For a server that works for them.
    pub fn keep_shared(&self) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        quiet(&tx, true)?;
        tx.execute("DELETE FROM items WHERE NOT shared", [])?;
        quiet(&tx, false)?;
        tx.commit()?;
        Ok(())
    }
}

fn read(conn: &Connection, scope: Scope, after: Option<i64>) -> rusqlite::Result<Vec<Change>> {
    let mut q = conn.prepare(
        "SELECT f.kind, f.id, f.field, f.value, f.at, f.device FROM facts f
         WHERE (?2 IS NULL OR f.seq > ?2) AND (
           ?1 = CASE
             WHEN f.field = '' THEN CAST(f.value AS INTEGER)
             WHEN f.kind = 'task' THEN (SELECT shared FROM items WHERE id = f.id)
             WHEN f.kind = 'step' THEN (SELECT i.shared FROM steps s JOIN items i ON i.id = s.item_id WHERE s.id = f.id)
             WHEN f.kind = 'entry' THEN (SELECT i.shared FROM entries e JOIN items i ON i.id = e.item_id WHERE e.id = f.id)
             ELSE 0 END
           OR (?2 IS NOT NULL AND f.kind = 'task' AND f.field = 'shared'))
         ORDER BY f.seq, f.at",
    )?;
    let rows = q.query_map(params![scope == Scope::Shared, after], |r| {
        let value: String = r.get(3)?;
        Ok(Change {
            kind: Thing::parse(&r.get::<_, String>(0)?).unwrap_or(Thing::Task),
            id: r.get(1)?,
            field: r.get(2)?,
            value: serde_json::from_str(&value).unwrap_or(Value::Null),
            at: r.get(4)?,
            by: r.get(5)?,
        })
    })?;
    rows.collect()
}

/// Notes one change, unless something newer is known. True when it was news.
fn take(conn: &Connection, c: &Change) -> rusqlite::Result<bool> {
    let kind = c.kind.as_str();
    conn.execute("UPDATE sync SET at = MAX(at, ?1)", [c.at])?;
    let known: Option<(i64, String)> = conn
        .query_row(
            "SELECT at, device FROM facts WHERE kind = ?1 AND id = ?2 AND field IN (?3, '')
             ORDER BY at DESC, device DESC LIMIT 1",
            [kind, &c.id, &c.field],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if known.is_some_and(|k| k >= (c.at, c.by.clone())) {
        return Ok(false);
    }
    if c.field.is_empty() {
        conn.execute(
            "DELETE FROM facts WHERE kind = ?1 AND id = ?2 AND (at, device) < (?3, ?4)",
            params![kind, c.id, c.at, c.by],
        )?;
    }
    conn.execute(
        "INSERT INTO facts VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)
         ON CONFLICT DO UPDATE SET value = excluded.value, at = excluded.at, device = excluded.device, seq = 0",
        params![kind, c.id, c.field, c.value.to_string(), c.at, c.by],
    )?;
    Ok(true)
}

/// Makes the tables say what the facts say about one thing.
fn show(conn: &Connection, kind: Thing, id: &str) -> rusqlite::Result<()> {
    let mut facts = facts(conn, kind, id)?;
    let table = kind.table();
    if !facts.contains_key(kind.first()) {
        // Deleted, or not all of it is here yet.
        if facts.contains_key("") {
            conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])?;
        }
        return Ok(());
    }
    let there = |table: &str, id: &Value| -> rusqlite::Result<bool> {
        conn.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE id = ?1)"),
            [id.as_str()],
            |r| r.get(0),
        )
    };
    let exists = there(table, &Value::from(id))?;
    let mail = kind == Thing::Task && facts.get("kind").is_some_and(|k| k == "mail");
    match kind {
        Thing::Step | Thing::Entry if !there("items", &facts["item_id"])? => return Ok(()),
        Thing::Task => {
            // Points nowhere until that one is here too.
            for (field, table) in [("list_id", "lists"), ("repeated_from", "items")] {
                if let Some(v) = facts.get_mut(field) {
                    if !there(table, v)? {
                        *v = Value::Null;
                    }
                }
            }
            if !exists {
                conn.execute(
                    "INSERT INTO items (id, title, ask, kind, service, reference, project, sender, url, icon, state,
                       priority, options, created_at, activity_at)
                     VALUES (?1, ?2, '', 'own', '', '', '', '', '', '', 'open', 3, '[]', ?3, ?3)",
                    params![
                        id,
                        if mail { EMAIL } else { "" },
                        facts["created_at"].as_i64().unwrap_or_default()
                    ],
                )?;
            }
        }
        Thing::List if !exists => {
            conn.execute("INSERT INTO lists VALUES (?1, '', 0)", [id])?;
        }
        Thing::Member if !exists => {
            conn.execute("INSERT INTO members VALUES (?1, '', '', '', 0)", [id])?;
        }
        Thing::Step if !exists => {
            conn.execute(
                "INSERT INTO steps (id, item_id, title) VALUES (?1, ?2, '')",
                [Some(id), facts["item_id"].as_str()],
            )?;
        }
        Thing::Entry if !exists => {
            conn.execute(
                "INSERT INTO entries (id, item_id, at, who, name, text) VALUES (?1, ?2, 0, 'you', '', '')",
                [Some(id), facts["item_id"].as_str()],
            )?;
        }
        _ => {}
    }
    let mut set = vec![];
    let mut values = vec![Sql::Text(id.into())];
    for field in kind.fields() {
        if let Some(v) = facts.get(*field).and_then(sql) {
            values.push(v);
            set.push(format!("{field} = ?{}", values.len()));
        }
    }
    if mail {
        for (field, typed) in [("title", "title_typed"), ("due", "due_typed")] {
            if facts.contains_key(field) {
                set.push(format!("{typed} = 1"));
            }
        }
    }
    conn.execute(
        &format!("UPDATE {table} SET {} WHERE id = ?1", set.join(", ")),
        params_from_iter(values),
    )?;
    if mail && !exists {
        // The next time of a repeating one: this device may have read the email it is about.
        conn.execute(
            "UPDATE items SET title = CASE WHEN items.title_typed THEN items.title ELSE p.title END,
               ask = p.ask, sender = p.sender, url = p.url
             FROM items p WHERE items.id = ?1 AND p.id = items.repeated_from",
            [id],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::now;
    use crate::{Edit, Item, Repeat, State, Who};

    const KEY: &[u8] = b"the same on every device";

    fn device(name: &str) -> Store {
        let s = Store::in_memory().unwrap();
        s.sync_as(name, KEY).unwrap();
        s
    }
    fn all(s: &Store) -> Vec<Change> {
        let mut all = s.outgoing(Scope::Private, 0).unwrap().0;
        all.extend(s.outgoing(Scope::Shared, 0).unwrap().0);
        all
    }
    /// Both ways, as if both had been away for a while.
    fn meet(a: &Store, b: &Store) {
        let (from_a, from_b) = (all(a), all(b));
        a.apply(&from_b).unwrap();
        b.apply(&from_a).unwrap();
        assert_eq!(seen(a), seen(b));
    }
    fn seen(s: &Store) -> Vec<(Item, Vec<(String, String)>)> {
        let mut items = s.items().unwrap();
        items.sort_by(|a, b| a.id.cmp(&b.id));
        items
            .into_iter()
            .map(|i| {
                let h = s.history(&i.id).unwrap();
                (i, h.into_iter().map(|e| (e.name, e.text)).collect())
            })
            .collect()
    }
    fn edit(s: &Store, id: &str, change: impl FnOnce(&mut Edit)) {
        let i = s.item(id).unwrap();
        let mut e = Edit {
            title: i.title,
            priority: i.priority,
            due: i.due,
            all_day: i.all_day,
            repeat: i.repeat,
            list: i.list,
        };
        change(&mut e);
        s.edit(id, &e).unwrap();
    }
    fn mail(title: &str) -> NewItem {
        NewItem {
            kind: Kind::Mail,
            service: "gmail".into(),
            reference: "Me@example.com/t1".into(),
            from: "Secret sender".into(),
            ask: "Secret ask".into(),
            url: "https://secret".into(),
            due: Some(5_000),
            ..NewItem::own(title)
        }
    }

    #[test]
    fn two_devices_change_different_things_and_both_survive() {
        let (a, b) = (device("a"), device("b"));
        let list = a.add_list("Home").unwrap();
        let id = a.put(&NewItem::own("Milk")).unwrap().id;
        edit(&a, &id, |e| e.list = Some(list.id.clone()));
        a.add_step(&id, "Oat").unwrap();
        meet(&a, &b);
        edit(&a, &id, |e| e.title = "Oat milk".into());
        edit(&b, &id, |e| e.due = Some(99));
        b.add_step(&id, "Two").unwrap();
        a.add_entry(&id, Who::You, "You", "From a").unwrap();
        b.add_entry(&id, Who::You, "You", "From b").unwrap();
        meet(&a, &b);
        let i = b.item(&id).unwrap();
        assert_eq!((i.title.as_str(), i.due), ("Oat milk", Some(99)));
        assert_eq!((i.steps.len(), i.list), (2, Some(list.id.clone())));
        assert_eq!(b.history(&id).unwrap().len(), 2);
        // The later of two changes to the same thing.
        edit(&a, &id, |e| e.title = "One".into());
        b.apply(&all(&a)).unwrap();
        edit(&b, &id, |e| e.title = "Two".into());
        meet(&a, &b);
        assert_eq!(a.item(&id).unwrap().title, "Two");
        a.delete_list(&list.id).unwrap();
        meet(&a, &b);
        assert!(b.lists().unwrap().is_empty() && b.item(&id).unwrap().list.is_none());
    }

    #[test]
    fn what_was_added_at_the_same_moment_is_in_the_same_order_everywhere() {
        let (a, b) = (device("a"), device("b"));
        let id = a.put(&NewItem::own("Milk")).unwrap().id;
        b.apply(&all(&a)).unwrap();
        for (s, text) in [(&a, "One"), (&b, "Two")] {
            s.add_entry(&id, Who::You, "You", text).unwrap();
            s.add_step(&id, text).unwrap();
            s.add_list(text).unwrap();
        }
        let same = |s: &Store| {
            let mut changes = all(s);
            for c in &mut changes {
                if c.kind != Thing::Task && matches!(c.field.as_str(), "at" | "created_at") {
                    (c.value, c.at) = (Value::from(7), i64::MAX / 2);
                }
            }
            changes
        };
        let (from_a, from_b) = (same(&a), same(&b));
        a.apply(&[from_a.clone(), from_b.clone()].concat()).unwrap();
        b.apply(&[from_b, from_a].concat()).unwrap();
        assert_eq!(seen(&a), seen(&b));
        assert_eq!(a.lists().unwrap(), b.lists().unwrap());
        assert_eq!(b.item(&id).unwrap().steps.len(), 2);
        let mut quick = vec![];
        for n in 0..20 {
            quick.push(n.to_string());
            b.add_list(&n.to_string()).unwrap();
        }
        let names = b.lists().unwrap().into_iter().skip(2).map(|l| l.name);
        assert_eq!(names.collect::<Vec<_>>(), quick);
    }

    #[test]
    fn every_device_knows_who_is_in() {
        let (a, b) = (device("a"), device("b"));
        a.add_member("1", "device", "New device", "k").unwrap();
        a.add_member("2", "ai", "Claude", "k").unwrap();
        b.apply(&all(&a)).unwrap();
        b.add_member("1", "device", "Laptop", "not this").unwrap();
        b.remove_member("2").unwrap();
        a.apply(&all(&b)).unwrap();
        let m = a.members().unwrap();
        assert_eq!(
            (m.len(), m[0].name.as_str(), m[0].keys.as_str()),
            (1, "Laptop", "k")
        );
        assert_eq!(m, b.members().unwrap());
        assert!(a.outgoing(Scope::Shared, 0).unwrap().0.is_empty());
        b.forget_members().unwrap();
        assert!(b.members().unwrap().is_empty() && all(&b).is_empty());
    }

    #[test]
    fn any_order_any_number_of_times_gives_the_same() {
        let a = device("a");
        let list = a.add_list("Home").unwrap();
        let id = a.put(&NewItem::own("Milk")).unwrap().id;
        edit(&a, &id, |e| e.list = Some(list.id.clone()));
        a.add_step(&id, "Oat").unwrap();
        a.add_entry(&id, Who::You, "You", "Hi").unwrap();
        let first = all(&a);
        let gone = a.put(&NewItem::own("Gone")).unwrap().id;
        a.add_step(&gone, "x").unwrap();
        let more = all(&a);
        a.delete(&gone).unwrap();
        a.finish(&id).unwrap();
        let mut changes = [first, more, all(&a)].concat();
        for turn in 0..40 {
            // A different order each time, one by one or a few at once.
            let n = changes.len();
            changes.sort_by_key(|c| c.at.wrapping_mul(turn * 7919 + 1) % 101);
            changes.rotate_left(turn as usize % n);
            let b = device("b");
            for part in changes.chunks(1 + turn as usize % 5) {
                b.apply(part).unwrap();
            }
            assert_eq!(seen(&b), seen(&a), "turn {turn}");
            assert!(!b.apply(&changes).unwrap());
            assert!(all(&b).is_empty(), "what came in does not go out again");
            let mut both = [
                b.everything(Scope::Private).unwrap(),
                a.everything(Scope::Private).unwrap(),
            ];
            for e in &mut both {
                e.sort_by_key(|c| (c.kind, c.id.clone(), c.field.clone()));
            }
            assert_eq!(both[0], both[1]);
        }
    }

    #[test]
    fn deleted_stays_deleted_and_only_what_is_new_goes_out() {
        let (a, b) = (device("a"), device("b"));
        let id = a.put(&NewItem::own("Milk")).unwrap().id;
        a.add_step(&id, "Oat").unwrap();
        let old = all(&a);
        b.apply(&old).unwrap();
        let (_, cursor) = a.outgoing(Scope::Private, 0).unwrap();
        assert!(a.outgoing(Scope::Private, cursor).unwrap().0.is_empty());
        a.delete_step(&a.item(&id).unwrap().steps[0].id).unwrap();
        let (out, cursor) = a.outgoing(Scope::Private, cursor).unwrap();
        assert!(out
            .iter()
            .any(|c| c.kind == Thing::Step && c.field.is_empty()));
        b.apply(&out).unwrap();
        b.apply(&old).unwrap();
        assert!(b.item(&id).unwrap().steps.is_empty());
        a.add_step(&id, "Soy").unwrap();
        a.delete(&id).unwrap();
        let (out, _) = a.outgoing(Scope::Private, cursor).unwrap();
        assert_eq!(out.len(), 1, "one line says it: {out:?}");
        // Changed elsewhere at the same time: it is still gone.
        edit(&b, &id, |e| e.title = "Oat milk".into());
        meet(&a, &b);
        assert!(b.items().unwrap().is_empty());
        b.apply(&old).unwrap();
        assert!(b.items().unwrap().is_empty());
    }

    #[test]
    fn a_repeating_task_finished_on_both_comes_back_once() {
        let (a, b) = (device("a"), device("b"));
        let id = a.put(&NewItem::own("Water plants")).unwrap().id;
        edit(&a, &id, |e| {
            e.due = Some(now() + 60_000);
            e.repeat = Some(Repeat::Weekly);
        });
        a.add_step(&id, "Kitchen").unwrap();
        meet(&a, &b);
        a.finish(&id).unwrap();
        b.finish(&id).unwrap();
        meet(&a, &b);
        let open = |s: &Store| {
            let i = s.items().unwrap();
            i.into_iter()
                .filter(|i| i.state == State::Open)
                .collect::<Vec<_>>()
        };
        assert_eq!((open(&a).len(), open(&a)[0].steps.len()), (1, 1));
        // Taken back and finished again: the same one returns.
        a.reopen(&id).unwrap();
        meet(&a, &b);
        assert_eq!(b.items().unwrap().len(), 1);
        a.finish(&id).unwrap();
        meet(&a, &b);
        assert_eq!((b.items().unwrap().len(), open(&b).len()), (2, 1));
    }

    #[test]
    fn nothing_from_an_email_goes_out() {
        let a = Store::in_memory().unwrap();
        // One from before syncing was turned on, with everything that can happen to it.
        let id = a.put(&mail("Secret subject")).unwrap().id;
        a.import_entry(&id, "m1", 10, Who::Other, "Secret sender", "Secret text")
            .unwrap();
        a.sync_as("a", KEY).unwrap();
        let id = a
            .made_from("gmail", "Me@example.com/t1")
            .unwrap()
            .unwrap()
            .id;
        assert_eq!(a.history(&id).unwrap().len(), 1);
        let draft = crate::Draft {
            service: "gmail".into(),
            to: "Secret".into(),
            body: "Secret".into(),
        };
        a.set_draft(&id, Some(&draft)).unwrap();
        a.add_entry(&id, Who::Ai, "Claude", "Secret summary")
            .unwrap();
        a.add_entry(&id, Who::You, "You", "My note").unwrap();
        a.add_step(&id, "My step").unwrap();
        a.put(&mail("Secret new subject")).unwrap();
        assert!(a.share(&id, true).is_err() && a.ask(&id, "claude", "Claude", "?", &[]).is_err());
        edit(&a, &id, |e| e.priority = 1);
        a.add_entry(&id, Who::You, "You", "Another").unwrap();
        let out = all(&a);
        let words = serde_json::to_string(&out).unwrap().to_lowercase();
        assert!(
            !words.contains("secret") && !words.contains("example.com") && !words.contains("t1\""),
            "{words}"
        );
        assert!(
            !out.iter().any(|c| c.field == "due"),
            "an AI took the date from the email"
        );

        // A phone without the mailbox, and a computer that reads the same email later.
        let b = device("b");
        b.apply(&out).unwrap();
        let i = b.item(&id).unwrap();
        assert_eq!(
            (i.title.as_str(), i.priority, i.kind),
            (EMAIL, 1, Kind::Mail)
        );
        assert_eq!((i.steps.len(), b.history(&id).unwrap().len()), (1, 2));
        let found = b.made_from("gmail", "me@example.com/t1").unwrap();
        assert_eq!(found.map(|i| i.id).as_ref(), Some(&id));
        let i = b
            .put(&NewItem {
                reference: "me@example.com/t1".into(),
                ..mail("Secret subject")
            })
            .unwrap();
        assert_eq!(
            (i.id.as_str(), i.title.as_str(), i.priority),
            (id.as_str(), "Secret subject", 1)
        );
        assert_eq!((i.due, b.items().unwrap().len()), (Some(5_000), 1));

        // What the person typed is theirs.
        edit(&b, &id, |e| {
            e.title = "Call the shop".into();
            e.due = Some(7_000);
        });
        a.apply(&all(&b)).unwrap();
        let i = a.put(&mail("Secret subject")).unwrap();
        assert_eq!((i.title.as_str(), i.due), ("Call the shop", Some(7_000)));
        assert!(!serde_json::to_string(&all(&b)).unwrap().contains("ecret"));
        a.delete(&id).unwrap();
        b.apply(&all(&a)).unwrap();
        assert!(b.was_deleted("gmail", "me@example.com/t1").unwrap());
    }

    #[test]
    fn a_task_moves_between_scopes_without_being_deleted() {
        let (a, b) = (device("a"), device("b"));
        let id = a.put(&NewItem::own("Milk")).unwrap().id;
        a.add_step(&id, "Oat").unwrap();
        assert!(a.outgoing(Scope::Shared, 0).unwrap().0.is_empty());
        meet(&a, &b);
        let after = b.outgoing(Scope::Shared, 0).unwrap().1;
        b.share(&id, true).unwrap();
        let (shared, cursor) = b.outgoing(Scope::Shared, after).unwrap();
        assert!(shared.iter().any(|c| c.field == "title" && c.by == "a"));
        assert!(shared.iter().any(|c| c.kind == Thing::Step));
        let service = device("service");
        service.apply(&shared).unwrap();
        service.keep_shared().unwrap();
        assert_eq!(service.items().unwrap().len(), 1);
        service.add_entry(&id, Who::Ai, "Claude", "Bought").unwrap();
        b.apply(&all(&service)).unwrap();
        a.apply(&shared).unwrap();
        a.apply(&all(&service)).unwrap();
        assert_eq!(seen(&a), seen(&b));
        assert_eq!(a.history(&id).unwrap()[0].text, "Bought");

        b.share(&id, false).unwrap();
        let (left, _) = b.outgoing(Scope::Shared, cursor).unwrap();
        assert_eq!(left.len(), 1, "only that it left: {left:?}");
        service.apply(&left).unwrap();
        service.keep_shared().unwrap();
        assert!(service.items().unwrap().is_empty());
        a.apply(&left).unwrap();
        assert_eq!(a.items().unwrap().len(), 1);
        let private = b.outgoing(Scope::Private, cursor).unwrap().0;
        assert!(private.iter().any(|c| c.value == "Bought"));
        assert!(b.everything(Scope::Shared).unwrap().is_empty());
    }

    #[test]
    fn what_this_version_does_not_know_does_no_harm() {
        let (a, b) = (device("a"), device("b"));
        let id = a.put(&NewItem::own("Milk")).unwrap().id;
        let mut changes = all(&a);
        let odd = |field: &str, value: Value| Change {
            field: field.into(),
            value,
            at: i64::MAX / 2,
            ..changes[0].clone()
        };
        let odd = [odd("color", "red".into()), odd("id", "x".into())];
        changes.extend(odd);
        let bad = Change {
            id: "bad".into(),
            ..changes[0].clone()
        };
        for (field, value) in [("created_at", Value::from(1)), ("state", "melted".into())] {
            changes.push(Change {
                field: field.into(),
                value,
                ..bad.clone()
            });
        }
        b.apply(&changes).unwrap();
        assert_eq!(b.items().unwrap().len(), 1);
        assert_eq!(b.item(&id).unwrap().title, "Milk");
    }
}
