//! Mailboxes: signing in, and looking for tasks in them every few minutes.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use timebox_core::Account;
use timebox_google::{Gmail, OAuthClient, GMAIL_READONLY, SERVICE, SIGN_IN_SCOPES, SIGN_IN_WAIT};
use tokio::sync::Notify;

use crate::{secrets, text, Answer, Tasks};

const EVERY: Duration = Duration::from_secs(300);

/// The sign-in that is waiting for the browser, so it can be cancelled, and a lock so that two
/// checks never run at once.
#[derive(Default)]
pub struct Mail {
    waiting: Mutex<Option<Arc<Notify>>>,
    checking: tokio::sync::Mutex<()>,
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
    let client = google().ok_or("This build of TimeBox can't sign in to Google yet.")?;
    let mut scopes = SIGN_IN_SCOPES.to_vec();
    scopes.push(GMAIL_READONLY);
    let cancel = Arc::new(Notify::new());
    // A new attempt replaces a stuck one: the old wait ends and its port is freed.
    if let Some(old) = wait_on(&mail, Some(cancel.clone())) {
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
                secrets::set(&key(&address), &refresh)?;
                save.state::<Tasks>()
                    .store()?
                    .add_account(SERVICE, &address)
                    .map_err(text)
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    wait_on(&mail, None);
    // The sign-in is saved. How the first look goes shows with the account.
    let _ = check(&app).await;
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

async fn check(app: &AppHandle) -> Answer<()> {
    let mail = app.state::<Mail>();
    let _one = mail.checking.lock().await;
    let tasks = app.state::<Tasks>();
    let accounts = tasks.store()?.accounts().map_err(text)?;
    for a in &accounts {
        let problem = read(&tasks, a).await.err().unwrap_or_default();
        // It can have been disconnected while it was being read.
        let _ = tasks.store()?.checked(&a.id, &problem);
    }
    if !accounts.is_empty() {
        let _ = app.emit("changed", ());
    }
    Ok(())
}

async fn read(tasks: &Tasks, a: &Account) -> Answer<()> {
    let client = google().ok_or("This build of TimeBox can't read Gmail.")?;
    let refresh = secrets::get(&key(&a.address))
        .ok_or("The saved sign-in is missing. Sign in with Google again.")?;
    let access = client.refresh(&refresh).await.map_err(|e| e.to_string())?;
    let seen = tasks
        .store()?
        .marks(SERVICE, &format!("{}/", a.address))
        .map_err(text)?;
    let found = timebox_google::fetch(&Gmail::new(&access), &seen)
        .await
        .map_err(|e| e.to_string())?;
    let store = tasks.store()?;
    // Signed out while Gmail was answering: leave no new tasks behind.
    if !store.accounts().map_err(text)?.iter().any(|b| b.id == a.id) {
        return Ok(());
    }
    for c in &found {
        timebox_google::save(&store, &a.address, c).map_err(text)?;
    }
    Ok(())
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
            tokio::time::sleep(EVERY).await;
        }
    });
}
