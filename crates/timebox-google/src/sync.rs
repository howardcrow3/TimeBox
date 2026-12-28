//! Starred conversations become tasks. [`fetch`] only talks to Gmail and [`save`] only to the
//! database, so the database is never held while waiting for the network.
use std::collections::HashMap;

use mail_parser::MessageParser;
use timebox_core::{Item, Kind, NewItem, State, Store, StoreError, Who};

use crate::oauth::encode;
use crate::{Error, Gmail, Result};

pub const SERVICE: &str = "gmail";

/// How many starred conversations are looked at, newest first.
const MAX: usize = 50;
/// The longest text kept from one email.
const LONGEST: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub at: i64,
    pub mine: bool,
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    pub id: String,
    pub mark: String,
    pub subject: String,
    pub messages: Vec<Message>,
}

/// Starred conversations that changed since `seen` (conversation id to mark).
pub async fn fetch(gmail: &Gmail, seen: &HashMap<String, String>) -> Result<Vec<Conversation>> {
    let mut out = vec![];
    for (id, mark) in gmail.threads("is:starred", MAX).await? {
        if seen.get(&id) == Some(&mark) {
            continue;
        }
        let mut c = Conversation {
            mark,
            subject: String::new(),
            messages: vec![],
            id,
        };
        for (id, mine, at) in gmail.messages(&c.id).await? {
            let raw = gmail.raw(&id).await?;
            let mail = MessageParser::default()
                .parse(&raw)
                .ok_or_else(|| Error::Mail("an email could not be read".into()))?;
            if c.subject.is_empty() {
                c.subject = mail.subject().unwrap_or_default().trim().to_string();
            }
            let sender = mail.from().and_then(|f| f.first());
            c.messages.push(Message {
                id,
                at,
                mine,
                name: sender
                    .and_then(|s| s.name().or_else(|| s.address()))
                    .unwrap_or("Someone")
                    .to_string(),
                text: clean(&mail.body_text(0).unwrap_or_default()),
            });
        }
        if !c.messages.is_empty() {
            out.push(c);
        }
    }
    Ok(out)
}

/// Makes or updates the task for a conversation. A finished task comes back when someone else has
/// written since.
pub fn save(
    store: &Store,
    address: &str,
    c: &Conversation,
) -> std::result::Result<Item, StoreError> {
    let from = c.messages.iter().find(|m| !m.mine).or(c.messages.first());
    let item = store.put(&NewItem {
        kind: Kind::Mail,
        service: SERVICE.into(),
        reference: reference(address, &c.id),
        from: from.map(|m| m.name.clone()).unwrap_or_default(),
        ask: "You starred this email.".into(),
        url: format!(
            "https://mail.google.com/mail/?authuser={}#all/{}",
            encode(address),
            c.id
        ),
        priority: 2,
        ..NewItem::own(if c.subject.is_empty() {
            "Email without a subject"
        } else {
            &c.subject
        })
    })?;
    let mut answered = false;
    for m in &c.messages {
        let (who, name) = if m.mine {
            (Who::You, "You")
        } else {
            (Who::Other, m.name.as_str())
        };
        let text = if m.text.is_empty() {
            "(No text in this email)"
        } else {
            &m.text
        };
        let new = store.import_entry(&item.id, &m.id, m.at, who, name, text)?;
        answered |= new && !m.mine && item.done_at.is_some_and(|done| m.at > done);
    }
    if item.state == State::Done && answered {
        store.reopen(&item.id)?;
    }
    store.set_mark(&item.id, &c.mark)?;
    store.item(&item.id)
}

/// The same conversation can be in two of the person's mailboxes, as two tasks.
pub fn reference(address: &str, thread: &str) -> String {
    format!("{address}/{thread}")
}

/// The new part of an email: no quoted earlier emails, invisible characters or runs of blank lines.
fn clean(body: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    let lines: Vec<String> = body
        .lines()
        .map(|l| {
            l.chars()
                .filter(|c| {
                    !matches!(
                        c,
                        '\u{34f}' | '\u{200b}'..='\u{200f}' | '\u{ad}' | '\u{feff}' | '\u{2007}'
                    )
                })
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect();
    for (n, line) in lines.iter().enumerate() {
        // "On Monday, Dana wrote:" is sometimes broken over two lines.
        let start = line.trim_start();
        let next = lines.get(n + 1).map(|l| l.trim_end()).unwrap_or_default();
        let quote = start.starts_with('>')
            || (start.starts_with("On ")
                && (start.ends_with("wrote:") || next.ends_with("wrote:")));
        if quote && !out.is_empty() {
            break;
        }
        if start.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    if out.chars().count() > LONGEST {
        out = out.chars().take(LONGEST).collect::<String>() + "…";
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(id: &str, at: i64, mine: bool, text: &str) -> Message {
        Message {
            id: id.into(),
            at,
            mine,
            name: "Dana".into(),
            text: text.into(),
        }
    }
    fn conversation(messages: Vec<Message>) -> Conversation {
        Conversation {
            id: "t1".into(),
            mark: "7".into(),
            subject: "Your order".into(),
            messages,
        }
    }

    #[test]
    fn a_starred_email_is_one_task_with_the_whole_conversation() {
        let s = Store::in_memory().unwrap();
        let c = conversation(vec![
            mail("m1", 10, false, "Can you confirm?"),
            mail("m2", 20, true, "Yes"),
        ]);
        save(&s, "me@example.com", &c).unwrap();
        let i = save(&s, "me@example.com", &c).unwrap();
        assert_eq!(s.items().unwrap().len(), 1);
        assert_eq!(
            (i.title.as_str(), i.from.as_str(), i.activity_at),
            ("Your order", "Dana", 20)
        );
        assert!(i.url.contains("authuser=me%40example.com") && i.url.ends_with("#all/t1"));
        let h = s.history(&i.id).unwrap();
        assert_eq!(
            h.iter()
                .map(|e| (e.who, e.text.as_str()))
                .collect::<Vec<_>>(),
            [(Who::Other, "Can you confirm?"), (Who::You, "Yes")]
        );
        assert_eq!(
            s.marks("gmail", "me@example.com/").unwrap(),
            HashMap::from([("t1".into(), "7".into())])
        );
    }

    #[test]
    fn a_finished_task_comes_back_only_for_a_new_email_from_someone_else() {
        let s = Store::in_memory().unwrap();
        let old = mail("m1", 10, false, "Hi");
        let id = save(&s, "a", &conversation(vec![old.clone()])).unwrap().id;
        s.finish(&id).unwrap();
        let after = s.item(&id).unwrap().done_at.unwrap() + 1;
        let mine = mail("m2", after, true, "Thanks");
        let c = conversation(vec![old.clone(), mine.clone()]);
        assert_eq!(save(&s, "a", &c).unwrap().state, State::Done);
        let c = conversation(vec![old, mine, mail("m3", after, false, "One more thing")]);
        assert_eq!(save(&s, "a", &c).unwrap().state, State::Open);
    }

    #[test]
    fn a_star_or_date_the_person_set_is_kept() {
        let s = Store::in_memory().unwrap();
        let c = conversation(vec![mail("m1", 10, false, "Hi")]);
        let i = save(&s, "a", &c).unwrap();
        s.edit(
            &i.id,
            &timebox_core::Edit {
                title: i.title,
                priority: 1,
                due: Some(5),
                all_day: true,
                repeat: None,
                list: None,
            },
        )
        .unwrap();
        let i = save(&s, "a", &c).unwrap();
        assert_eq!((i.priority, i.due, i.all_day), (1, Some(5), true));
    }

    #[test]
    fn quoted_emails_and_padding_are_left_out() {
        let body = "Sounds good.\u{200b}\r\n\r\n\r\n\r\nDana\r\n\r\nOn Mon, Jan 5, 2026 at 9:00 AM Me <me@example.com>\r\nwrote:\r\n> Is Friday fine?\r\n";
        assert_eq!(clean(body), "Sounds good.\n\nDana");
        assert_eq!(clean("On time, she wrote back"), "On time, she wrote back");
        assert_eq!(clean("> only a quote"), "> only a quote");
    }
}
