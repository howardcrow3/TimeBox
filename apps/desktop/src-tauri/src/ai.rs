//! The local model: turning it on, letting it look for tasks in new mail, and having it draft replies.
use std::sync::Arc;

use chrono::{Local as Here, NaiveDate, NaiveTime, TimeZone};
use tauri::{AppHandle, Emitter, Manager, State};
use timebox_ai::mail::{draft, find, Letter};
use timebox_ai::{Error, Local, Status};
use timebox_core::{Account, Draft, Kind, Who};
use timebox_google::{Conversation, Need, SERVICE};
use tokio::sync::{Mutex, OwnedMutexGuard};

use crate::{mail, text, Answer, Tasks};

pub struct Ai {
    local: Arc<Local>,
    /// Held while it goes through new mail, so that only one round runs at a time.
    reading: Arc<Mutex<()>>,
}

pub fn open(app: &tauri::App) -> tauri::Result<Ai> {
    Ok(Ai {
        local: Arc::new(Local::new(&app.path().data_dir()?)),
        reading: Arc::default(),
    })
}

/// Answering takes seconds to minutes, so never on a thread that others wait for.
async fn away<T: Send + 'static>(
    ai: &Ai,
    work: impl FnOnce(&Local) -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    let local = ai.local.clone();
    tauri::async_runtime::spawn_blocking(move || work(&local))
        .await
        .unwrap_or_else(|_| Err(Error::Other("the local model stopped".into())))
}

#[tauri::command]
pub fn ai_status(ai: State<Ai>) -> Status {
    ai.local.status()
}

/// Returns when it is on, or when the download was stopped.
#[tauri::command]
pub async fn ai_turn_on(app: AppHandle, ai: State<'_, Ai>) -> Answer<()> {
    ai.local.turn_on().await.map_err(|e| e.to_string())?;
    if ai.local.on() {
        tauri::async_runtime::spawn(async move { mail::check(&app).await });
    }
    Ok(())
}

#[tauri::command]
pub fn ai_stop(ai: State<Ai>) {
    ai.local.stop();
}

#[tauri::command]
pub async fn ai_turn_off(ai: State<'_, Ai>) -> Answer<()> {
    away(&ai, Local::turn_off).await.map_err(|e| e.to_string())
}

pub fn rest(app: &AppHandle) {
    app.state::<Ai>().local.rest();
    #[cfg(desktop)]
    crate::voice::rest(app);
}

/// The right to go through new mail, when the model is on and not already doing so.
pub fn reader(app: &AppHandle) -> Option<OwnedMutexGuard<()>> {
    let ai = app.state::<Ai>();
    ai.local
        .on()
        .then(|| ai.reading.clone().try_lock_owned().ok())?
}

/// Goes through conversations in the background, making a task whenever one needs the person.
pub fn read(app: &AppHandle, reader: OwnedMutexGuard<()>, unread: Vec<(Account, Conversation)>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _reader = reader;
        for (a, c) in &unread {
            match look(&app, a, c).await {
                Ok(true) => drop(app.emit("changed", ())),
                Ok(false) => {}
                // The model or the database is not working. What is left comes round again.
                Err(_) => break,
            }
        }
    });
}

/// Whether there was something in it for the person.
async fn look(app: &AppHandle, a: &Account, c: &Conversation) -> Answer<bool> {
    let tasks = app.state::<Tasks>();
    let reference = timebox_google::reference(&a.address, &c.id);
    let Some(last) = c.messages.last() else {
        return Ok(false);
    };
    let judged = tasks.store()?.judged(SERVICE, &reference).map_err(text)?;
    // Nothing to do when the person had the last word, or when only a label changed.
    let need = if last.mine || judged == last.id {
        None
    } else {
        let subject = c.subject.clone();
        let letters: Vec<Letter> = c
            .messages
            .iter()
            .map(|m| Letter {
                mine: m.mine,
                name: m.name.clone(),
                text: m.text.clone(),
                at: m.at,
            })
            .collect();
        let ai = app.state::<Ai>();
        let found = away(&ai, move |local| find(|r| local.ask(r), &subject, &letters));
        match found.await {
            Ok(f) => f.map(|f| Need {
                ask: f.ask,
                due: f.due.and_then(end_of),
            }),
            Err(Error::Answer(_)) => None,
            Err(e) => return Err(e.to_string()),
        }
    };
    let store = tasks.store()?;
    if !store.accounts().map_err(text)?.iter().any(|b| b.id == a.id) {
        return Ok(false);
    }
    if let Some(need) = &need {
        timebox_google::save(&store, &a.address, c, Some(need)).map_err(text)?;
    }
    store
        .set_mark(SERVICE, &reference, &c.mark)
        .and_then(|()| store.set_judged(SERVICE, &reference, &last.id))
        .map_err(text)?;
    Ok(need.is_some())
}

/// The last moment of a day here, which is how a task without a time is due.
fn end_of(day: NaiveDate) -> Option<i64> {
    let last = day.and_time(NaiveTime::from_hms_milli_opt(23, 59, 59, 999)?);
    Some(Here.from_local_datetime(&last).latest()?.timestamp_millis())
}

/// Writes a reply to an email task and keeps it with the task. It is never sent.
#[tauri::command]
pub async fn draft_reply(
    tasks: State<'_, Tasks>,
    ai: State<'_, Ai>,
    id: String,
    say: String,
) -> Answer<()> {
    let (item, letters) = {
        let store = tasks.store()?;
        store.may_change().map_err(text)?;
        let letters: Vec<Letter> = store
            .history(&id)
            .map_err(text)?
            .into_iter()
            // The person's own notes are not part of the conversation.
            .filter(|e| e.imported)
            .map(|e| Letter {
                mine: e.who == Who::You,
                name: e.name,
                text: e.text,
                at: e.at,
            })
            .collect();
        (store.item(&id).map_err(text)?, letters)
    };
    if item.kind != Kind::Mail || letters.is_empty() {
        return Err("There is no email here to reply to.".into());
    }
    let subject = item.title.clone();
    let body = away(&ai, move |local| {
        draft(|r| local.ask(r), &subject, &letters, &say)
    })
    .await
    .map_err(|e| e.to_string())?;
    let draft = Draft {
        service: item.service,
        to: item.from,
        body,
    };
    tasks.store()?.set_draft(&id, Some(&draft)).map_err(text)
}

/// Keeps what the person wrote as a reply. An empty one is thrown away.
#[tauri::command]
pub fn save_draft(tasks: State<Tasks>, id: &str, body: &str) -> Answer<()> {
    let store = tasks.store()?;
    let item = store.item(id).map_err(text)?;
    let draft = (item.kind == Kind::Mail && !body.trim().is_empty()).then(|| Draft {
        service: item.service,
        to: item.from,
        body: body.into(),
    });
    store.set_draft(id, draft.as_ref()).map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_ends_just_before_the_next() {
        let day = NaiveDate::from_ymd_opt(2027, 1, 8).unwrap();
        let next = day.succ_opt().unwrap().and_time(NaiveTime::MIN);
        let next = Here.from_local_datetime(&next).unwrap().timestamp_millis();
        assert_eq!(end_of(day), Some(next - 1));
    }
}
