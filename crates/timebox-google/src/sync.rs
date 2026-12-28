//! Conversations become tasks: starred ones always, others when an AI found something to do in them.
//! [`fetch`] only talks to Gmail and [`save`] only to the
//! database, so the database is never held while waiting for the network.
use std::collections::HashMap;

use mail_parser::MessageParser;
use timebox_core::{Item, Kind, NewItem, State, Store, StoreError, Who};

use crate::oauth::encode;
use crate::{Error, Gmail, Result};

pub const SERVICE: &str = "gmail";

pub const STARRED: &str = "is:starred";
/// What an AI may look through: recent mail that Gmail itself does not sort away.
pub const RECENT: &str =
    "in:inbox newer_than:7d -category:promotions -category:social -category:forums";

/// How many conversations are looked at, newest first.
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

/// What needs doing in a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    pub ask: String,
    /// The end of the day it is due.
    pub due: Option<i64>,
}

/// Conversations matching a Gmail search that changed since `seen` (conversation id to mark).
pub async fn fetch(
    gmail: &Gmail,
    query: &str,
    seen: &HashMap<String, String>,
) -> Result<Vec<Conversation>> {
    let mut out = vec![];
    for (id, mark) in gmail.threads(query, MAX).await? {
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
/// written since. Without a `need`, what the task already says stays.
pub fn save(
    store: &Store,
    address: &str,
    c: &Conversation,
    need: Option<&Need>,
) -> std::result::Result<Item, StoreError> {
    let from = c.messages.iter().find(|m| !m.mine).or(c.messages.first());
    let reference = reference(address, &c.id);
    let was = store.made_from(SERVICE, &reference)?;
    let ask = match (need, &was) {
        (Some(n), _) => &n.ask,
        (None, Some(i)) => &i.ask,
        _ => "You starred this email.",
    };
    let item = store.put(&NewItem {
        kind: Kind::Mail,
        service: SERVICE.into(),
        reference: reference.clone(),
        from: from.map(|m| m.name.clone()).unwrap_or_default(),
        ask: ask.into(),
        due: need.and_then(|n| n.due),
        all_day: need.is_some_and(|n| n.due.is_some()),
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
    let (mut answered, mut stale) = (false, false);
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
        stale |= new;
        answered |= new && !m.mine && item.done_at.is_some_and(|done| m.at > done);
    }
    if item.state == State::Done && answered {
        store.reopen(&item.id)?;
    }
    if stale {
        // It answered an older email.
        store.set_draft(&item.id, None)?;
    }
    store.set_mark(SERVICE, &reference, &c.mark)?;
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
        save(&s, "me@example.com", &c, None).unwrap();
        let i = save(&s, "me@example.com", &c, None).unwrap();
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
        let id = save(&s, "a", &conversation(vec![old.clone()]), None)
            .unwrap()
            .id;
        s.finish(&id).unwrap();
        let after = s.item(&id).unwrap().done_at.unwrap() + 1;
        let mine = mail("m2", after, true, "Thanks");
        let c = conversation(vec![old.clone(), mine.clone()]);
        assert_eq!(save(&s, "a", &c, None).unwrap().state, State::Done);
        let c = conversation(vec![old, mine, mail("m3", after, false, "One more thing")]);
        assert_eq!(save(&s, "a", &c, None).unwrap().state, State::Open);
    }

    #[test]
    fn a_star_or_date_the_person_set_is_kept() {
        let s = Store::in_memory().unwrap();
        let c = conversation(vec![mail("m1", 10, false, "Hi")]);
        let i = save(&s, "a", &c, None).unwrap();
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
        let i = save(&s, "a", &c, None).unwrap();
        assert_eq!((i.priority, i.due, i.all_day), (1, Some(5), true));
    }

    #[test]
    fn what_an_ai_found_is_kept_until_it_finds_something_newer() {
        let s = Store::in_memory().unwrap();
        let mut c = conversation(vec![mail("m1", 10, false, "Please sign")]);
        let need = |ask: &str, due| Need {
            ask: ask.into(),
            due,
        };
        let i = save(&s, "a", &c, Some(&need("Sign it", Some(99)))).unwrap();
        assert_eq!(
            (i.ask.as_str(), i.due, i.all_day),
            ("Sign it", Some(99), true)
        );
        let draft = timebox_core::Draft {
            service: SERVICE.into(),
            to: "Dana".into(),
            body: "Signed.".into(),
        };
        s.set_draft(&i.id, Some(&draft)).unwrap();
        let i = save(&s, "a", &c, None).unwrap();
        assert_eq!((i.ask.as_str(), i.draft), ("Sign it", Some(draft)));
        c.messages.push(mail("m2", 20, false, "And pay"));
        let i = save(&s, "a", &c, Some(&need("Pay it", None))).unwrap();
        assert_eq!((i.ask.as_str(), i.due, i.draft), ("Pay it", Some(99), None));
    }

    #[test]
    fn quoted_emails_and_padding_are_left_out() {
        let body = "Sounds good.\u{200b}\r\n\r\n\r\n\r\nDana\r\n\r\nOn Mon, Jan 5, 2026 at 9:00 AM Me <me@example.com>\r\nwrote:\r\n> Is Friday fine?\r\n";
        assert_eq!(clean(body), "Sounds good.\n\nDana");
        assert_eq!(clean("On time, she wrote back"), "On time, she wrote back");
        assert_eq!(clean("> only a quote"), "> only a quote");
    }
}
