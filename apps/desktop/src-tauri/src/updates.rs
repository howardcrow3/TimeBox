//! In-app updates: looks for a newer release, and installs it when the person asks. Update files are
//! signed at release time, and the plugin refuses any that the public key in `tauri.conf.json` does
//! not match.
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tauri_plugin_updater::{Error, UpdaterExt};

/// After a check that worked.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// After a check that failed: offline, or the network is not up yet.
const RETRY: Duration = Duration::from_secs(5 * 60);
/// How often to look at the clock. A sleeping computer may not count a long wait, so the time of
/// day is compared instead.
const TICK: Duration = Duration::from_secs(60);

#[derive(Clone, PartialEq, Serialize)]
pub struct Update {
    version: String,
}

/// What the last check that worked found.
static FOUND: Mutex<Option<Update>> = Mutex::new(None);

fn due(last: Option<(SystemTime, bool)>, now: SystemTime) -> bool {
    let Some((at, worked)) = last else {
        return true;
    };
    // A clock that was set back counts as due, so a wrong clock never stops the checks.
    now.duration_since(at)
        .map_or(true, |d| d >= if worked { EVERY } else { RETRY })
}

/// Checks on opening and then every hour. Not in development builds.
pub fn start(app: &AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let mut last = None;
        loop {
            let now = SystemTime::now();
            if due(last, now) {
                let found = tauri::async_runtime::block_on(check_update(app.clone()));
                if let Err(why) = &found {
                    crate::problems::again(&app, "updates", why);
                }
                last = Some((now, found.is_ok()));
                if cfg!(feature = "update-test") {
                    println!("update check: {:?}", found.map(|u| u.map(|u| u.version)));
                    let done = tauri::async_runtime::block_on(install_update(app.clone()));
                    println!("update install: {done:?}");
                }
            }
            std::thread::sleep(TICK);
        }
    });
}

/// The update the last check found. Needs no network.
#[tauri::command]
pub fn pending_update() -> Option<Update> {
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

async fn find(app: &AppHandle) -> Result<Option<tauri_plugin_updater::Update>, String> {
    match app.updater().map_err(|e| e.to_string())?.check().await {
        Ok(update) => Ok(update),
        // The server answered, and nothing has been released yet.
        Err(Error::ReleaseNotFound) => Ok(None),
        Err(Error::Reqwest(_)) => Err(
            "TimeBox could not reach the update server. Check your internet connection and try again."
                .into(),
        ),
        Err(e) => Err(format!("TimeBox could not check for updates: {e}")),
    }
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<Update>, String> {
    let found = find(&app).await?.map(|u| Update { version: u.version });
    let mut last = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if *last != found {
        last.clone_from(&found);
        let _ = app.emit("changed", ());
    }
    Ok(found)
}

/// Downloads the newest release, checks its signature, installs it and restarts.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    let Some(update) = find(&app).await? else {
        return Ok(());
    };
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("The update did not install: {e}"))?;
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_at_once_then_hourly_and_sooner_after_a_failure() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let second = Duration::from_secs(1);
        assert!(due(None, at));
        assert!(!due(Some((at, true)), at + EVERY - second));
        assert!(due(Some((at, true)), at + EVERY));
        assert!(!due(Some((at, false)), at + RETRY - second));
        assert!(due(Some((at, false)), at + RETRY));
        assert!(due(Some((at, true)), at - second), "a clock set back");
    }
}
