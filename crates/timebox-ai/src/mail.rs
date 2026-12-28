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
    kind: String,
    #[serde(default)]
    task: String,
    /// The deadline in the email's own words.
    #[serde(default)]
    when: String,
    #[serde(default)]
    due: String,
}

/// The model says what an email is, which it does well. Whether that needs the person is decided here,
/// because asked directly it plays safe and says no.
const NEEDS_ME: [&str; 3] = ["question", "request", "bill"];
const FOUND: &str = r#"root ::= "{\"kind\":\"" (mine | other)
mine ::= ("question" | "request" | "bill") "\",\"task\":\"" [^"\\\x00-\x20,.:;!?0-9]{2,30} " " text{5,130} "\",\"when\":\"" ("\",\"due\":\"\"}" | text{3,50} "\",\"due\":\"" date "\"}")
other ::= ("advert" | "newsletter" | "receipt" | "update" | "thanks" | "junk") "\"}"
text ::= [^"\\\x00-\x1F]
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
            .replace("{{sent}}", &sent.format("%A %Y-%m-%d").to_string())
            .replace("{{days}}", &days(sent))
            .replace("{{email}}", &conversation(subject, letters)),
        grammar: Some(FOUND),
        max_tokens: 160,
        temperature: 0.0,
    })?;
    let f: Found = serde_json::from_str(raw.trim())
        .map_err(|_| Error::Answer("the local model's answer could not be read".into()))?;
    let task = f.task.trim();
    if !NEEDS_ME.contains(&f.kind.as_str()) || task.is_empty() {
        return Ok(None);
    }
    Ok(Some(Finding {
        ask: task.into(),
        due: due(&f, letters.last().map_or("", |l| &l.text), sent),
    }))
}

/// No date is better than a wrong one, so it counts only when the email itself gives it.
fn due(f: &Found, email: &str, sent: NaiveDate) -> Option<NaiveDate> {
    let words = |s: &str| -> Vec<String> {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(String::from)
            .collect()
    };
    let (said, email) = (words(&f.when), words(email));
    if said.is_empty() || !email.windows(said.len()).any(|w| w == said) {
        return None;
    }
    // Without a number in it there is no date the model can have read.
    let dated = f.when.contains(|c: char| c.is_ascii_digit());
    soon(&f.when, sent)
        .or_else(|| {
            NaiveDate::parse_from_str(&f.due, "%Y-%m-%d")
                .ok()
                .filter(|_| dated)
        })
        // A date before the email or far after it is a misreading.
        .filter(|d| *d >= sent && *d <= sent + Days::new(400))
}

/// The day meant by words like "by Thursday morning". Small models often count these wrong. `None`
/// when the words give a date themselves, more than one day, or none.
fn soon(when: &str, sent: NaiveDate) -> Option<NaiveDate> {
    let when = when.to_lowercase();
    if when.contains(|c: char| c.is_ascii_digit()) || when.contains("next") {
        return None;
    }
    let words: Vec<&str> = when.split(|c: char| !c.is_alphabetic()).collect();
    let mut days = (0..8).filter_map(|n| {
        let day = sent + Days::new(n);
        let name = day.format("%A").to_string().to_lowercase();
        let said = match n {
            0 => words.contains(&"today") || words.contains(&"tonight"),
            1 => words.contains(&"tomorrow") || words.contains(&name.as_str()),
            // The email's own weekday means a week later.
            _ => words.contains(&name.as_str()),
        };
        said.then_some(day)
    });
    days.next().filter(|_| days.next().is_none())
}

/// A reply for the person to check. `say` is what they want said, or empty.
pub fn draft(
    ask: impl Fn(&Request) -> Result<String>,
    subject: &str,
    letters: &[Letter],
    say: &str,
) -> Result<String> {
    let say = match say.trim() {
        "" => "I have not said what to answer. Where it is my decision, leave a gap in square brackets, such as [yes or no].".into(),
        s => format!("What I want to say, in short: {}\nWrite that out as a full, polite reply.", s.chars().take(1000).collect::<String>()),
    };
    let name = letters
        .iter()
        .rfind(|l| !l.mine)
        .map_or("the sender", |l| &l.name);
    let raw = ask(&Request {
        prompt: include_str!("../prompts/reply.md")
            .replace("{{say}}", &say)
            .replace("{{name}}", name)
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
                0 => " (today)",
                1 => " (tomorrow)",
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
        let f = look(
            r#"{"kind":"request","task":"Sign the lease","when":"by Friday","due":"2027-01-09"}"#,
        );
        assert_eq!(
            f.unwrap(),
            Some(Finding {
                ask: "Sign the lease".into(),
                due: NaiveDate::from_ymd_opt(2027, 1, 8)
            })
        );
        let none = look(r#"{"kind":"newsletter","task":"Read it","due":""}"#);
        assert_eq!(none.unwrap(), None);
    }

    #[test]
    fn impossible_dates_are_dropped_and_bad_answers_are_only_about_that_email() {
        let email = "Sign by January 8. Or which day suits you?";
        for (when, due, right) in [
            ("by January 8", "2027-01-08", true),
            ("by January 8", "2026-01-08", false),
            ("by January 8", "2029-01-08", false),
            ("by January 8", "2027-13-39", false),
            ("by Monday", "2027-01-11", false),
            ("January 9", "2027-01-09", false),
            ("which day suits you?", "2027-01-05", false),
            ("", "", false),
        ] {
            let raw =
                format!(r#"{{"kind":"request","task":"Sign","when":"{when}","due":"{due}"}}"#);
            let f = find(|_| Ok(raw.clone()), "Hi", &[letter(false, email)]);
            assert_eq!(f.unwrap().unwrap().due.is_some(), right, "{when} {due}");
        }
        assert!(matches!(
            look(r#"{"kind":"request","task":"Si"#),
            Err(Error::Answer(_))
        ));
    }

    #[test]
    fn weekdays_are_worked_out_here_and_not_by_the_model() {
        let sent = NaiveDate::from_ymd_opt(2027, 1, 5).unwrap(); // a Tuesday
        let day = |w| soon(w, sent).map(|d| d.to_string());
        assert_eq!(day("by Thursday morning").as_deref(), Some("2027-01-07"));
        assert_eq!(day("tomorrow").as_deref(), Some("2027-01-06"));
        assert_eq!(day("Tuesday").as_deref(), Some("2027-01-12"));
        assert_eq!(day("tonight").as_deref(), Some("2027-01-05"));
        for unclear in [
            "January 20, 2027",
            "Friday the 15th",
            "next Friday",
            "Monday or Friday",
            "soon",
        ] {
            assert_eq!(day(unclear), None, "{unclear}");
        }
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
