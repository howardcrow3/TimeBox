//! What went wrong. The whole story goes to a log that stays on this device. Turtlebox is sent a code: what was being done and
//! why it failed, with the version and the system, and never a message, a task, an address or who it is.
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::{text, Answer, Tasks};

const SITE: &str = "https://feedback.turtlebox.studio";
/// "off", or "seen" once the person has read that problems are sent.
const SETTING: &str = "problems";
const FILE: &str = "timebox.log";
/// Holds the code of a crash until TimeBox is opened again.
const CRASH: &str = "crash.txt";
/// The log is put aside at this size, and the one put aside before it is thrown away.
const MOST: u64 = 512 * 1024;
/// What fails on its own, over and over, counts once in this time.
const AGAIN: Duration = Duration::from_secs(60 * 60);

/// Things a person chose or can see for themselves. They are no problems.
const FINE: [&str; 9] = [
    "sign-in cancelled",
    "You stopped signing in",
    "timed out waiting for you",
    "write something first",
    "Type the code first",
    "that code is not right",
    "trial has ended",
    "stopped",
    "Someone else has written since",
];

/// Parts of what TimeBox says, and the reason each stands for. The first that fits counts.
const WHY: [(&str, &str); 31] = [
    ("permission to read your mail", "no_mail_permission"),
    ("permission to send", "no_send_permission"),
    ("did not return a lasting sign-in", "no_refresh_token"),
    ("did not say which address", "no_address"),
    ("so choose that account", "other_account"),
    ("you chose not to allow access", "access_denied"),
    ("Google no longer lets TimeBox", "signed_out"),
    ("saved sign-in is missing", "no_saved_sign_in"),
    ("could not read back the sign-in", "keychain_read"),
    ("keychain did not save", "keychain_save"),
    ("keychain could not be used", "keychain"),
    ("sync keys are missing", "no_sync_keys"),
    ("keys TimeBox sync sent are not yours", "wrong_keys"),
    ("Sync was turned off for this device", "put_out"),
    ("devices changed a moment ago", "devices_changed"),
    ("not asking any more", "not_asking"),
    ("could not be unlocked", "not_unlocked"),
    ("needs a newer key", "newer_key"),
    ("there are newer changes", "newer_changes"),
    ("sync could not be reached", "unreachable"),
    ("could not reach the update server", "unreachable"),
    ("error sending request", "unreachable"),
    ("made by a newer version", "newer_database"),
    ("task database could not be used", "database"),
    ("task is not there any more", "no_task"),
    ("account is not there any more", "no_account"),
    ("is not connected any more", "not_connected"),
    ("microphone could not be used", "microphone"),
    ("microphone did not answer", "microphone_silent"),
    ("settings file is not in order", "claude_settings"),
    ("sign-in page could not be shown", "no_sheet"),
];

/// Words services use for what they refuse. They say nothing about a person.
const THEIRS: [&str; 12] = [
    "invalid_client",
    "invalid_grant",
    "invalid_request",
    "invalid_scope",
    "unauthorized_client",
    "redirect_uri_mismatch",
    "admin_policy_enforced",
    "org_internal",
    "disallowed_useragent",
    "accessNotConfigured",
    "insufficientPermissions",
    "rateLimitExceeded",
];

/// The reason in a code, or nothing when this was no problem.
fn why(said: &str) -> Option<String> {
    // A phone does not have every command, and the screen asks to find out.
    let missing = said.starts_with("Command ") && said.ends_with(" not found");
    if missing || FINE.iter().any(|f| said.contains(f)) {
        return None;
    }
    if let Some((_, code)) = WHY.iter().find(|(part, _)| said.contains(part)) {
        return Some((*code).into());
    }
    if let Some(word) = THEIRS.iter().find(|w| said.contains(*w)) {
        return Some(word.to_lowercase());
    }
    let status = said
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| w.len() == 3 && w.parse::<u16>().is_ok_and(|n| (400..600).contains(&n)));
    Some(status.map_or("other".into(), |n| format!("http_{n}")))
}

fn site() -> Option<String> {
    if cfg!(debug_assertions) {
        return std::env::var("TIMEBOX_PROBLEM_SITE").ok();
    }
    Some(SITE.into())
}

fn dir(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_log_dir().ok()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn write(app: &AppHandle, line: &str) -> Option<()> {
    let path = dir(app)?.join(FILE);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MOST) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    let at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S %z");
    writeln!(file, "{at} {} {line}", env!("CARGO_PKG_VERSION")).ok()
}

/// Something failed. `what` was being done, in the letters of a command's name, and `said` is what the person was told.
fn report(app: &AppHandle, what: &str, said: &str) {
    let Some(why) = why(said) else { return };
    let code = format!("{what}.{why}");
    let _ = write(app, &format!("{code}: {}", said.replace(['\n', '\r'], " ")));
    send(app, code);
}

/// Without a connection it is only in the log.
fn send(app: &AppHandle, code: String) {
    let on = || app.state::<Tasks>().store()?.setting(SETTING).map_err(text);
    if on().ok().flatten().as_deref() == Some("off") {
        return;
    }
    let Some(site) = site() else { return };
    tauri::async_runtime::spawn(async move {
        let body = serde_json::json!({
            "app": "timebox",
            "version": env!("CARGO_PKG_VERSION"),
            "os": std::env::consts::OS,
            "code": code,
        });
        let _ = reqwest::Client::new()
            .post(format!("{site}/v1/problem"))
            .timeout(Duration::from_secs(20))
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await;
    });
}

/// The same, for work that TimeBox does and tries again by itself.
pub fn again(app: &AppHandle, what: &'static str, said: &str) {
    static LAST: Mutex<Option<HashMap<&str, (String, Instant)>>> = Mutex::new(None);
    if said.is_empty() {
        return;
    }
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let last = last.get_or_insert_default();
        if last
            .get(what)
            .is_some_and(|(was, at)| was == said && at.elapsed() < AGAIN)
        {
            return;
        }
        last.insert(what, (said.into(), Instant::now()));
    }
    report(app, what, said);
}

/// Keeps a crash for the next time TimeBox is opened, and says the last one now.
pub fn start(app: &AppHandle) {
    let Some(dir) = dir(app) else { return };
    let crash = dir.join(CRASH);
    if let Ok(code) = std::fs::read_to_string(&crash) {
        let _ = std::fs::remove_file(&crash);
        let _ = write(app, &code);
        send(app, code);
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Where in TimeBox's own code, or in a library's. What it was working on is left out.
        let at = info.location().map_or(String::new(), |l| {
            let file = l.file().rsplit(['/', '\\']).next().unwrap_or_default();
            format!("{}_{}", file.trim_end_matches(".rs"), l.line())
        });
        let _ = std::fs::write(
            &crash,
            format!("crash.{}", at.to_lowercase().replace('-', "_")),
        );
        before(info);
    }));
}

/// A command from the screen failed.
#[tauri::command]
pub fn problem(app: AppHandle, what: &str, said: &str) {
    if (1..=40).contains(&what.len()) && what.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
        report(&app, what, said);
    }
}

#[derive(Serialize)]
pub struct Problems {
    on: bool,
    /// The person knows that they are sent.
    seen: bool,
}

#[tauri::command]
pub fn problems(tasks: State<Tasks>) -> Answer<Problems> {
    let set = tasks.store()?.setting(SETTING).map_err(text)?;
    Ok(Problems {
        on: set.as_deref() != Some("off"),
        seen: set.is_some(),
    })
}

#[tauri::command]
pub fn set_problems(tasks: State<Tasks>, on: bool) -> Answer<()> {
    let value = if on { "seen" } else { "off" };
    tasks.store()?.set_setting(SETTING, value).map_err(text)
}

/// Shows the log in the Finder or Explorer.
#[cfg(desktop)]
#[tauri::command]
pub fn show_log(app: AppHandle) -> Answer<()> {
    use tauri_plugin_opener::OpenerExt;
    let path = dir(&app).ok_or("There is no place for a log.")?.join(FILE);
    if !path.exists() {
        std::fs::write(&path, "").map_err(|e| e.to_string())?;
    }
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_never_repeats_what_was_said() {
        assert_eq!(why("sign-in cancelled"), None);
        assert_eq!(why("Command desk not found"), None);
        for (said, code) in [
            ("Google did not give TimeBox permission to read your mail. Try again", "no_mail_permission"),
            ("You signed in as ann@example.com. This email is in b@example.com, so choose that account.", "other_account"),
            ("Google sign-in: invalid_client", "invalid_client"),
            ("Gmail: 403 Forbidden", "http_403"),
            ("Call Ann about 1999", "other"),
        ] {
            assert_eq!(why(said).as_deref(), Some(code), "{said}");
        }
    }

    /// A message that is changed must keep its reason.
    #[test]
    fn every_part_is_still_said_somewhere() {
        fn read(dir: &std::path::Path, all: &mut String) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    read(&path, all);
                } else if path.extension().is_some_and(|x| x == "rs")
                    && !path.ends_with("problems.rs")
                {
                    all.push_str(&std::fs::read_to_string(path).unwrap());
                }
            }
        }
        let mut all = String::new();
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        read(&here.join("src"), &mut all);
        read(&here.join("../../../crates"), &mut all);
        // This one is said by the library that makes the requests.
        for part in FINE.iter().chain(WHY.iter().map(|(p, _)| p)) {
            assert!(
                all.contains(part) || *part == "error sending request",
                "{part}"
            );
        }
    }
}
