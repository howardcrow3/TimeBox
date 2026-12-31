//! Mailboxes: signing in, looking for tasks in them every few minutes, and sending replies.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use timebox_core::{Account, Item, State as Is, Who};
use timebox_google::{
    Conversation, Gmail, Letter, OAuthClient, Person, GMAIL_READONLY, GMAIL_SEND, RECENT, SERVICE,
    SIGN_IN_SCOPES, SIGN_IN_WAIT, STARRED,
};
use tokio::sync::Notify;

use crate::{ai, problems, secrets, text, Answer, Tasks};

const EVERY: Duration = Duration::from_secs(300);

/// Keychain entry that remembers the person let TimeBox send, so signing in again asks for it too.
const SENDS: &str = "google sends";

/// The sign-in that is waiting for the browser, so it can be cancelled, and locks so that two
/// checks or two sends never run at once.
#[derive(Default)]
pub struct Mail {
    waiting: Mutex<Option<Arc<Notify>>>,
    checking: tokio::sync::Mutex<()>,
    sending: tokio::sync::Mutex<()>,
}

/// Google's client for this app, put in when it is built. A desktop client's secret is not
/// confidential. Without one there is no Google sign-in. On a phone Google needs another kind.
fn google() -> Option<OAuthClient> {
    let set = |built: Option<&str>, name| {
        built
            .map(str::to_string)
            .or_else(|| std::env::var(name).ok())
            .filter(|v| !v.trim().is_empty())
    };
    if cfg!(mobile) {
        return None;
    }
    let id = set(
        option_env!("TIMEBOX_GOOGLE_CLIENT_ID"),
        "TIMEBOX_GOOGLE_CLIENT_ID",
    )?;
    let secret = set(
        option_env!("TIMEBOX_GOOGLE_CLIENT_SECRET"),
        "TIMEBOX_GOOGLE_CLIENT_SECRET",
    );
    Some(OAuthClient::google(&id, secret.as_deref()))
}

#[tauri::command]
pub fn google_available() -> bool {
    google().is_some()
}

#[tauri::command]
pub fn accounts(tasks: State<Tasks>) -> Answer<Vec<Account>> {
    tasks.store()?.accounts().map_err(text)
}

/// Sign in with Google in the browser, then save the account and look for tasks in it.
#[tauri::command]
pub async fn connect_google(app: AppHandle, mail: State<'_, Mail>) -> Answer<()> {
    let tasks = app.state::<Tasks>();
    tasks.store()?.may_change().map_err(text)?;
    sign_in(&app, &mail, secrets::get(SENDS).is_some(), None).await?;
    // The sign-in is saved. How the first look goes shows with the account.
    let _ = check(&app).await;
    Ok(())
}

/// Signs in once more, to let TimeBox send from the mailbox a task came from.
#[tauri::command]
pub async fn allow_sending(app: AppHandle, mail: State<'_, Mail>, id: String) -> Answer<()> {
    let (address, _) = mailbox(&app.state::<Tasks>(), &id)?;
    sign_in(&app, &mail, true, Some(address)).await?;
    secrets::set(SENDS, "yes")
}

/// `only` is the one address that will do.
async fn sign_in(app: &AppHandle, mail: &Mail, send: bool, only: Option<String>) -> Answer<()> {
    let client = google().ok_or("This build of TimeBox can't sign in to Google yet.")?;
    let mut scopes = SIGN_IN_SCOPES.to_vec();
    scopes.push(GMAIL_READONLY);
    if send {
        scopes.push(GMAIL_SEND);
    }
    let cancel = Arc::new(Notify::new());
    // A new attempt replaces a stuck one: the old wait ends and its port is freed.
    if let Some(old) = wait_on(mail, Some(cancel.clone())) {
        old.notify_one();
    }
    let (open, save) = (app.clone(), app.clone());
    client
        .sign_in(
            &scopes,
            |url| {
                let _ = open.opener().open_url(url, None::<&str>);
            },
            &cancel,
            SIGN_IN_WAIT,
            |t| async move {
                if !t.scopes.iter().any(|s| s == GMAIL_READONLY) {
                    return Err("Google did not give TimeBox permission to read your mail. Try again and tick the box that lets TimeBox see your Gmail messages.".to_string());
                }
                let refresh = t.refresh_token.ok_or("Google did not return a lasting sign-in. Remove TimeBox at myaccount.google.com/permissions and try again.")?;
                let address = t.email.ok_or("Google did not say which address you signed in with.")?;
                if let Some(only) = only {
                    if address != only {
                        return Err(format!("You signed in as {address}. This email is in {only}, so choose that account."));
                    }
                    if !t.scopes.iter().any(|s| s == GMAIL_SEND) {
                        return Err("Google did not give TimeBox permission to send. Try again and tick the box that lets TimeBox send email.".to_string());
                    }
                }
                secrets::set(&key(&address), &refresh)?;
                save.state::<Tasks>()
                    .store()?
                    .add_account(SERVICE, &address)
                    .map_err(text)
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    wait_on(mail, None);
    Ok(())
}

fn wait_on(mail: &Mail, next: Option<Arc<Notify>>) -> Option<Arc<Notify>> {
    let mut waiting = mail.waiting.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::replace(&mut *waiting, next)
}

#[tauri::command]
pub fn cancel_google(mail: State<Mail>) {
    if let Some(n) = wait_on(&mail, None) {
        n.notify_one();
    }
}

/// Forgets the account here first, then asks Google to end its access. Its tasks stay.
#[tauri::command]
pub async fn disconnect(tasks: State<'_, Tasks>, id: String) -> Answer<()> {
    let address = {
        let store = tasks.store()?;
        let all = store.accounts().map_err(text)?;
        let a = all.into_iter().find(|a| a.id == id);
        let a = a.ok_or("That account is not there any more.")?;
        store.delete_account(&id).map_err(text)?;
        a.address
    };
    let token = secrets::get(&key(&address));
    secrets::delete(&key(&address));
    if let (Some(client), Some(token)) = (google(), token) {
        client.revoke(&token).await.map_err(|e| {
            format!("TimeBox has forgotten this account, but {e}. You can also remove it at myaccount.google.com/permissions.")
        })?;
    }
    Ok(())
}

#[tauri::command]
pub async fn check_mail(app: AppHandle) -> Answer<()> {
    check(&app).await
}

pub async fn check(app: &AppHandle) -> Answer<()> {
    let mail = app.state::<Mail>();
    let _one = mail.checking.lock().await;
    let tasks = app.state::<Tasks>();
    let accounts = {
        let store = tasks.store()?;
        store.may_change().map_err(text)?;
        store.accounts().map_err(text)?
    };
    // While the local model is still going through the last emails, it gets no new ones.
    let reader = ai::reader(app);
    let mut unread = vec![];
    for a in &accounts {
        let read = read(&tasks, a, reader.is_some()).await;
        let problem = match read {
            Ok(found) => {
                unread.extend(found.into_iter().map(|c| (a.clone(), c)));
                String::new()
            }
            Err(e) => e,
        };
        problems::again(app, "mail", &problem);
        // It can have been disconnected while it was being read.
        let _ = tasks.store()?.checked(&a.id, &problem);
    }
    if !accounts.is_empty() {
        let _ = app.emit("changed", ());
    }
    if let Some(reader) = reader {
        ai::read(app, reader, unread);
    }
    Ok(())
}

/// Brings the tasks from one mailbox up to date. Gives back what the local model should look at.
async fn read(tasks: &Tasks, a: &Account, look: bool) -> Answer<Vec<Conversation>> {
    let (gmail, _) = gmail(&a.address).await?;
    let mut out = vec![];
    for query in [STARRED, RECENT].into_iter().take(1 + usize::from(look)) {
        let seen = tasks
            .store()?
            .marks(SERVICE, &format!("{}/", a.address))
            .map_err(text)?;
        let found = timebox_google::fetch(&gmail, query, &seen)
            .await
            .map_err(|e| e.to_string())?;
        let store = tasks.store()?;
        // Signed out while Gmail was answering: leave no new tasks behind.
        if !store.accounts().map_err(text)?.iter().any(|b| b.id == a.id) {
            return Ok(vec![]);
        }
        for c in found {
            let reference = timebox_google::reference(&a.address, &c.id);
            // Deleted on another device before it was ever read on this one.
            if !seen.contains_key(&c.id) && store.was_deleted(SERVICE, &reference).map_err(text)? {
                store.set_mark(SERVICE, &reference, &c.mark).map_err(text)?;
                continue;
            }
            let known = store.made_from(SERVICE, &reference).map_err(text)?;
            if query == STARRED || known.is_some() {
                timebox_google::save(&store, &a.address, &c, None).map_err(text)?;
            }
            out.push(c);
        }
    }
    Ok(out)
}

/// A mailbox ready to use, and what Google lets TimeBox do in it.
async fn gmail(address: &str) -> Answer<(Gmail, Vec<String>)> {
    let client = google().ok_or("This build of TimeBox can't use Gmail.")?;
    let refresh = secrets::get(&key(address))
        .ok_or("The saved sign-in is missing. Sign in with Google again.")?;
    let (access, scopes) = client.refresh(&refresh).await.map_err(|e| e.to_string())?;
    Ok((Gmail::new(&access), scopes))
}

/// The address and conversation a task came from.
fn mailbox(tasks: &Tasks, id: &str) -> Answer<(String, String)> {
    let store = tasks.store()?;
    let item = store.item(id).map_err(text)?;
    let (address, thread) = item
        .reference
        .rsplit_once('/')
        .filter(|_| item.service == SERVICE)
        .ok_or("There is no email here to reply to.")?;
    let accounts = store.accounts().map_err(text)?;
    if !accounts.iter().any(|a| a.address == address) {
        return Err(format!(
            "{address} is not connected any more. Sign in to it again under Connections."
        ));
    }
    Ok((address.into(), thread.into()))
}

#[derive(Serialize)]
pub struct Recipients {
    to: Vec<Person>,
    from: String,
    /// The person has let TimeBox send from this mailbox.
    allowed: bool,
}

/// Who a reply would go to, for the person to check before it is sent.
#[tauri::command]
pub async fn reply_to(tasks: State<'_, Tasks>, id: String) -> Answer<Recipients> {
    let (from, thread) = mailbox(&tasks, &id)?;
    let (gmail, scopes) = gmail(&from).await?;
    let letter = Letter::answering(&gmail, &thread)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Recipients {
        to: letter.to,
        from,
        allowed: scopes.iter().any(|s| s == GMAIL_SEND),
    })
}

/// Sends the task's draft to `to`, the addresses the person just saw, and finishes the task. An
/// answer brings it back.
#[tauri::command]
pub async fn send_reply(
    tasks: State<'_, Tasks>,
    mail: State<'_, Mail>,
    id: String,
    to: Vec<String>,
) -> Answer<Item> {
    let _one = mail.sending.lock().await;
    let (from, thread) = mailbox(&tasks, &id)?;
    let draft = {
        let store = tasks.store()?;
        // Before it is sent, not after.
        store.may_change().map_err(text)?;
        store.item(&id).map_err(text)?.draft
    };
    let draft = draft.ok_or("There is no reply to send.")?;
    let (gmail, _) = gmail(&from).await?;
    let letter = Letter::answering(&gmail, &thread)
        .await
        .map_err(|e| e.to_string())?;
    if !letter.to.iter().map(|p| &p.address).eq(&to) {
        return Err("Someone else has written since, so nothing was sent. Check who it goes to and send it again.".into());
    }
    let sent = letter
        .send(&gmail, &draft.body)
        .await
        .map_err(|e| e.to_string())?;
    let keep = || {
        let store = tasks.store()?;
        // Gone first: a draft that stays could be sent twice.
        store.set_draft(&id, None).map_err(text)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        store
            .import_entry(&id, &sent, now, Who::You, "You", draft.body.trim())
            .map_err(text)?;
        if store.item(&id).map_err(text)?.state != Is::Done {
            store.finish(&id).map_err(text)?;
        }
        store.item(&id).map_err(text)
    };
    keep().map_err(|e| format!("Your reply was sent, but {e}"))
}

fn key(address: &str) -> String {
    format!("google:{address}")
}

/// Looks now and then every few minutes for as long as the app is open.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let _ = check(&app).await;
            ai::rest(&app);
            tokio::time::sleep(EVERY).await;
        }
    });
}
