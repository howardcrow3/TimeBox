//! What the model is asked about email. An email can say anything, so all an answer can do is become
//! text and a date the person sees: nothing in one can make TimeBox act.
use chrono::{DateTime, Days, Local, NaiveDate};

use crate::{Error, Request, Result};

/// Characters of conversation given to the model, newest first. It fits the model's window in any
/// language.
const ROOM: usize = 5000;

#[derive(Debug, Clone)]
pub struct Letter {
    pub mine: bool,
    pub name: String,
    pub text: String,
    /// Milliseconds since 1970.
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// What the person has to do.
    pub ask: String,
    pub due: Option<NaiveDate>,
}

#[derive(serde::Deserialize)]
struct Found {
    task: String,
    needs_me: bool,
    due: String,
}

/// The task comes first, so the model has said what it is before deciding whether there is one.
const FOUND: &str = r#"root ::= "{\"task\":\"" [^"\\\x00-\x1F]{0,140} "\",\"needs_me\":" ("true" | "false") ",\"due\":\"" date? "\"}"
date ::= "20" [0-9] [0-9] "-" [0-1] [0-9] "-" [0-3] [0-9]"#;

/// Whether the newest email leaves something for the person to do. `Err(Answer)` means only this one
/// could not be read.
pub fn find(
    ask: impl Fn(&Request) -> Result<String>,
    subject: &str,
    letters: &[Letter],
) -> Result<Option<Finding>> {
    let Some(sent) = letters.last().and_then(|l| day(l.at)) else {
        return Ok(None);
    };
    let raw = ask(&Request {
        prompt: include_str!("../prompts/find.md")
            .replace("{{days}}", &days(sent))
            .replace("{{email}}", &conversation(subject, letters)),
        grammar: Some(FOUND),
        max_tokens: 160,
        temperature: 0.0,
    })?;
    let f: Found = serde_json::from_str(raw.trim())
        .map_err(|_| Error::Answer("the local model's answer could not be read".into()))?;
    let task = f.task.trim();
    if !f.needs_me || task.is_empty() {
        return Ok(None);
    }
    Ok(Some(Finding {
        ask: task.into(),
        // A date before the email or far after it is a misreading.
        due: NaiveDate::parse_from_str(&f.due, "%Y-%m-%d")
            .ok()
            .filter(|d| *d >= sent && *d <= sent + Days::new(400)),
    }))
}

/// A reply for the person to check. `say` is what they want said, or empty.
pub fn draft(
    ask: impl Fn(&Request) -> Result<String>,
    subject: &str,
    letters: &[Letter],
    say: &str,
) -> Result<String> {
    let say = match say.trim() {
        "" => "They have not said what to answer. Where it is their decision, leave a gap in square brackets, such as [yes or no].".into(),
        s => format!("What they want to say: {}", s.chars().take(1000).collect::<String>()),
    };
    let raw = ask(&Request {
        prompt: include_str!("../prompts/reply.md")
            .replace("{{say}}", &say)
            .replace("{{email}}", &conversation(subject, letters)),
        grammar: None,
        max_tokens: 500,
        temperature: 0.3,
    })?;
    let text = without_thinking(&raw);
    if text.is_empty() {
        return Err(Error::Answer(
            "the local model did not write anything. Try again".into(),
        ));
    }
    Ok(text)
}

fn day(at: i64) -> Option<NaiveDate> {
    Some(
        DateTime::from_timestamp_millis(at)?
            .with_timezone(&Local)
            .date_naive(),
    )
}

/// Small models are poor at working out dates, so they get to look them up.
fn days(sent: NaiveDate) -> String {
    (0..14)
        .map(|n| {
            let d = sent + Days::new(n);
            let note = match n {
                0 => " (the day of the newest email)",
                1 => " (the day after)",
                _ => "",
            };
            format!("{}{note}", d.format("%A %Y-%m-%d"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The newest emails that fit, oldest first.
fn conversation(subject: &str, letters: &[Letter]) -> String {
    let mut room = ROOM;
    let mut parts = vec![];
    for l in letters.iter().rev() {
        if room == 0 {
            break;
        }
        let text: String = l.text.chars().take(room).collect();
        room -= text.chars().count();
        let from = if l.mine { "me" } else { &l.name };
        parts.push(format!("From: {from}\n{text}"));
    }
    parts.reverse();
    let subject: String = subject.chars().take(200).collect();
    format!("Subject: {subject}\n\n{}", parts.join("\n\n---\n\n"))
}

/// The model may write its reasoning first, between tags. It is not part of the answer.
fn without_thinking(raw: &str) -> String {
    let answer = match (raw.rfind("</think>"), raw.find("<think>")) {
        (Some(end), _) => &raw[end + "</think>".len()..],
        (None, Some(start)) => &raw[..start],
        _ => raw,
    };
    answer.trim().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn letter(mine: bool, text: &str) -> Letter {
        let at = Local.with_ymd_and_hms(2027, 1, 5, 10, 0, 0).unwrap();
        Letter {
            mine,
            name: "Dana".into(),
            text: text.into(),
            at: at.timestamp_millis(),
        }
    }
    fn answer(raw: &'static str) -> impl Fn(&Request) -> Result<String> {
        move |_| Ok(raw.into())
    }
    fn look(raw: &'static str) -> Result<Option<Finding>> {
        find(
            answer(raw),
            "Hi",
            &[letter(false, "Can you sign it by Friday?")],
        )
    }

    #[test]
    fn an_email_that_asks_for_something_is_a_task_with_its_date() {
        let f = look(r#"{"task":"Sign the lease","needs_me":true,"due":"2027-01-08"}"#);
        assert_eq!(
            f.unwrap(),
            Some(Finding {
                ask: "Sign the lease".into(),
                due: NaiveDate::from_ymd_opt(2027, 1, 8)
            })
        );
        let none = look(r#"{"task":"Read a newsletter","needs_me":false,"due":""}"#);
        assert_eq!(none.unwrap(), None);
    }

    #[test]
    fn impossible_dates_are_dropped_and_bad_answers_are_only_about_that_email() {
        for due in ["2026-01-08", "2029-01-08", "2027-13-39", ""] {
            let raw = format!(r#"{{"task":"Sign","needs_me":true,"due":"{due}"}}"#);
            let f = find(|_| Ok(raw.clone()), "Hi", &[letter(false, "x")]);
            assert_eq!(f.unwrap().unwrap().due, None, "{due}");
        }
        assert!(matches!(look(r#"{"task":"Si"#), Err(Error::Answer(_))));
    }

    #[test]
    fn the_newest_emails_are_kept_when_a_conversation_is_long() {
        let all = [
            letter(false, "first"),
            letter(true, &"é".repeat(ROOM - 3)),
            letter(false, "new"),
        ];
        let c = conversation("Lease", &all);
        assert!(c.starts_with("Subject: Lease") && c.ends_with("From: Dana\nnew"));
        assert!(c.contains("From: me\né") && !c.contains("first"));
        let seen = std::cell::RefCell::new(String::new());
        let _ = find(
            |r| {
                *seen.borrow_mut() = r.prompt.clone();
                Err(Error::Cancelled)
            },
            "Lease",
            &all,
        );
        assert!(seen.borrow().contains("Friday 2027-01-08"));
        assert!(!seen.borrow().contains("{{"));
    }

    #[test]
    fn a_draft_is_only_the_reply() {
        let d = draft(
            answer("<think>\nhm\n</think>\n\nHello Dana,\n\nYes."),
            "Hi",
            &[letter(false, "x")],
            "yes",
        );
        assert_eq!(d.unwrap(), "Hello Dana,\n\nYes.");
        assert!(draft(answer("<think>so"), "Hi", &[], "").is_err());
    }
}
