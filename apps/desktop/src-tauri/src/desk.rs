//! What TimeBox does on a computer on its own: it stays in the menu bar or tray while its window is
//! closed, says when a task is due, and shows what an AI app's connector changed.
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_notification::NotificationExt;
use timebox_core::reminders;

use crate::{text, Answer, Tasks};

/// How it is started when the person logs in: without showing the window.
pub const HIDDEN: &str = "--hidden";

const REMINDERS: &str = "reminders";
/// Up to when tasks have been looked at, so that nothing is missed while TimeBox is closed.
const REMINDED: &str = "reminded";
/// Between looks for changes from outside.
const BEAT: Duration = Duration::from_secs(2);
/// Beats between looks for tasks that came due.
const EVERY: u32 = 10;
/// More than this at once are said as one.
const MOST: usize = 3;

pub fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Not on Linux, where TimeBox only runs for tests and closing the window ends it.
#[cfg(any(windows, target_os = "macos"))]
pub fn stay(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    let open = MenuItem::with_id(app, "open", "Open TimeBox", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit TimeBox", true, None::<&str>)?;
    let mut tray = tauri::tray::TrayIconBuilder::new()
        .tooltip("TimeBox")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        // On Windows a click opens the window and a right click the menu, as other apps do.
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_tray_icon_event(|tray, event| {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
            let click = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            );
            if cfg!(windows) && click {
                show(tray.app_handle());
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show(app),
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    if let Some(w) = app.get_webview_window("main") {
        if std::env::args().any(|a| a == HIDDEN) {
            let _ = w.hide();
        }
        let window = w.clone();
        w.on_window_event(move |event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        });
    }
    Ok(())
}

pub fn say(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

/// Says what became due since the last look.
fn look(app: &AppHandle) -> Answer<()> {
    let tasks = app.state::<Tasks>();
    let due: Vec<(String, String)> = {
        let store = tasks.store()?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let since = store.setting(REMINDED).map_err(text)?;
        store
            .set_setting(REMINDED, &now.to_string())
            .map_err(text)?;
        // The first time there is nothing to catch up on.
        let Some(since) = since.and_then(|s| s.parse().ok()) else {
            return Ok(());
        };
        if store.setting(REMINDERS).map_err(text)?.as_deref() == Some("off") {
            return Ok(());
        }
        reminders(&store.items().map_err(text)?, since, now)
            .into_iter()
            .map(|i| {
                let why = match i.ask.as_str() {
                    "" if i.due.is_none() => "Back from snooze",
                    "" if i.all_day => "Due today",
                    "" => "Due now",
                    ask => ask,
                };
                (i.title.clone(), why.to_string())
            })
            .collect()
    };
    if due.len() > MOST {
        let names: Vec<_> = due.iter().map(|d| d.0.as_str()).collect();
        say(
            app,
            &format!("{} tasks need you", due.len()),
            &names.join(", "),
        );
    } else {
        for (title, why) in &due {
            say(app, title, why);
        }
    }
    Ok(())
}

pub fn start(app: &AppHandle) {
    let app = app.clone();
    let version = move |app: &AppHandle| app.state::<Tasks>().store().ok()?.version().ok();
    std::thread::spawn(move || {
        let mut was = version(&app);
        for beat in (0..EVERY).cycle() {
            if beat == 0 {
                let _ = look(&app);
            }
            std::thread::sleep(BEAT);
            let now = version(&app);
            if now != was {
                was = now;
                let _ = app.emit("changed", ());
            }
        }
    });
}

#[derive(Serialize)]
pub struct Desk {
    reminders: bool,
    login: bool,
}

#[tauri::command]
pub fn desk(app: AppHandle, tasks: State<Tasks>) -> Answer<Desk> {
    Ok(Desk {
        reminders: tasks.store()?.setting(REMINDERS).map_err(text)?.as_deref() != Some("off"),
        login: app.autolaunch().is_enabled().unwrap_or(false),
    })
}

#[tauri::command]
pub fn set_reminders(tasks: State<Tasks>, on: bool) -> Answer<()> {
    let value = if on { "on" } else { "off" };
    tasks.store()?.set_setting(REMINDERS, value).map_err(text)
}

#[tauri::command]
pub fn set_login(app: AppHandle, on: bool) -> Answer<()> {
    let auto = app.autolaunch();
    if on { auto.enable() } else { auto.disable() }.map_err(|e| e.to_string())
}
