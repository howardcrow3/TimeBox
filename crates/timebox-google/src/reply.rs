//! Answering a conversation: who a reply goes to, and the email itself.
use mail_builder::MessageBuilder;
use mail_parser::{Address, MessageParser};
use serde::Serialize;

use crate::{Error, Gmail, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Person {
    pub name: String,
    pub address: String,
}

/// The headers of a reply to the newest email someone else wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Letter {
    pub to: Vec<Person>,
    pub subject: String,
    thread: String,
    /// The emails before it, oldest first, which keep a conversation together in every mail app.
    before: Vec<String>,
}

fn people(a: Option<&Address>) -> Vec<Person> {
    a.into_iter()
        .flat_map(|a| a.iter())
        .filter_map(|a| {
            Some(Person {
                name: a.name().unwrap_or_default().into(),
                address: a.address()?.into(),
            })
        })
        .collect()
}

impl Letter {
    pub async fn answering(gmail: &Gmail, thread: &str) -> Result<Self> {
        let all = gmail.messages(thread).await?;
        // When only the person has written so far, it goes to whoever they wrote to.
        let (id, mine, _) = all
            .iter()
            .rfind(|m| !m.1)
            .or(all.last())
            .ok_or_else(|| Error::Mail("that conversation is not there any more".into()))?;
        let raw = gmail.raw(id).await?;
        let mail = MessageParser::default()
            .parse(&raw)
            .ok_or_else(|| Error::Mail("the email could not be read".into()))?;
        let to = if *mine {
            people(mail.to())
        } else {
            Some(people(mail.reply_to()))
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| people(mail.from()))
        };
        if to.is_empty() {
            return Err(Error::Mail("the email does not say who to answer".into()));
        }
        let mut before: Vec<String> = mail
            .references()
            .as_text_list()
            .unwrap_or_default()
            .iter()
            .map(|r| r.to_string())
            .collect();
        before.extend(mail.message_id().map(str::to_string));
        let subject = mail.subject().unwrap_or_default().trim();
        Ok(Self {
            to,
            subject: if subject.to_ascii_lowercase().starts_with("re:") {
                subject.into()
            } else {
                format!("Re: {subject}").trim_end().into()
            },
            thread: thread.into(),
            before,
        })
    }

    /// Sends it from the signed-in mailbox. Gmail adds the sender. Gives back the new email's id.
    pub async fn send(&self, gmail: &Gmail, body: &str) -> Result<String> {
        let to: Vec<(&str, &str)> = self
            .to
            .iter()
            .map(|p| (p.name.as_str(), p.address.as_str()))
            .collect();
        let mut mail = MessageBuilder::new()
            .to(to)
            .subject(self.subject.as_str())
            .text_body(body);
        if let Some(last) = self.before.last() {
            mail = mail
                .in_reply_to(last.as_str())
                .references(self.before.iter().map(String::as_str).collect::<Vec<_>>());
        }
        let raw = mail
            .write_to_vec()
            .map_err(|e| Error::Mail(e.to_string()))?;
        gmail.send(&self.thread, &raw).await
    }
}
