//! The app window and the commands its screens call. All the rules live in `timebox-core`.
mod ai;
mod browser;
#[cfg(desktop)]
mod claude;
#[cfg(desktop)]
mod desk;
mod mail;
mod problems;
mod secrets;
mod sync;
mod trial;
#[cfg(desktop)]
mod updates;
#[cfg(desktop)]
mod voice;

#[cfg(desktop)]
pub use claude::{serve as connector, FLAG as CONNECTOR};

use std::sync::{Mutex, MutexGuard};

use tauri::{Manager, State};
use timebox_core::{Edit, Entry, Item, List, NewItem, Store};

/// The database, or why it could not be opened, so the window can say so instead of not appearing.
struct Tasks(Result<Mutex<Store>, String>);

type Answer<T> = Result<T, String>;

impl Tasks {
    fn store(&self) -> Answer<MutexGuard<'_, Store>> {
        let store = self.0.as_ref().map_err(Clone::clone)?;
        store.lock().map_err(|e| e.to_string())
    }
}

fn text(e: timebox_core::StoreError) -> String {
    e.to_string()
}

#[tauri::command]
fn items(tasks: State<Tasks>) -> Answer<Vec<Item>> {
    tasks.store()?.items().map_err(text)
}

#[tauri::command]
fn history(tasks: State<Tasks>, id: &str) -> Answer<Vec<Entry>> {
    tasks.store()?.history(id).map_err(text)
}

#[tauri::command]
fn add(tasks: State<Tasks>, title: &str) -> Answer<Item> {
    tasks.store()?.put(&NewItem::own(title)).map_err(text)
}

#[tauri::command]
fn note(tasks: State<Tasks>, id: &str, text: &str) -> Answer<()> {
    tasks.store()?.reply(id, text).map_err(self::text)
}

#[tauri::command]
fn finish(tasks: State<Tasks>, id: &str) -> Answer<()> {
    tasks.store()?.finish(id).map_err(text)
}

#[tauri::command]
fn reopen(tasks: State<Tasks>, id: &str) -> Answer<()> {
    tasks.store()?.reopen(id).map_err(text)
}

#[tauri::command]
fn snooze(tasks: State<Tasks>, id: &str, until: Option<i64>) -> Answer<()> {
    tasks.store()?.snooze(id, until).map_err(text)
}

#[tauri::command]
fn edit(tasks: State<Tasks>, id: &str, edit: Edit) -> Answer<()> {
    tasks.store()?.edit(id, &edit).map_err(text)
}

#[tauri::command]
fn delete(tasks: State<Tasks>, id: &str) -> Answer<()> {
    tasks.store()?.delete(id).map_err(text)
}

#[tauri::command]
fn add_step(tasks: State<Tasks>, id: &str, title: &str) -> Answer<()> {
    tasks.store()?.add_step(id, title).map_err(text)
}

#[tauri::command]
fn check_step(tasks: State<Tasks>, step: &str, done: bool) -> Answer<()> {
    tasks.store()?.check_step(step, done).map_err(text)
}

#[tauri::command]
fn delete_step(tasks: State<Tasks>, step: &str) -> Answer<()> {
    tasks.store()?.delete_step(step).map_err(text)
}

/// Lets AI services that were let in from elsewhere see a task, or stops that.
#[tauri::command]
fn share(tasks: State<Tasks>, id: &str, on: bool) -> Answer<()> {
    tasks.store()?.share(id, on).map_err(text)
}

#[tauri::command]
fn lists(tasks: State<Tasks>) -> Answer<Vec<List>> {
    tasks.store()?.lists().map_err(text)
}

#[tauri::command]
fn add_list(tasks: State<Tasks>, name: &str) -> Answer<List> {
    tasks.store()?.add_list(name).map_err(text)
}

#[tauri::command]
fn delete_list(tasks: State<Tasks>, id: &str) -> Answer<()> {
    tasks.store()?.delete_list(id).map_err(text)
}

fn open(app: &tauri::App) -> Answer<Mutex<Store>> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Store::open(&dir.join("timebox.db"))
        .map(Mutex::new)
        .map_err(text)
}

/// iOS keeps the page off the notch and the home indicator by itself once a keyboard has been open, which leaves a
/// blank strip. The page already does that (`safe-area-inset` in style.css), so iOS is told not to.
#[cfg(target_os = "ios")]
#[allow(unsafe_code)]
fn fill_screen(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use objc2::{msg_send, runtime::AnyObject};
    const NEVER: isize = 2; // UIScrollViewContentInsetAdjustmentNever
    window.with_webview(|webview| {
        let view = webview.inner().cast::<AnyObject>();
        // SAFETY: this runs on the main thread, and `view` is the window's WKWebView, which has a scroll view.
        unsafe {
            let scroll: *mut AnyObject = msg_send![view, scrollView];
            let () = msg_send![scroll, setContentInsetAdjustmentBehavior: NEVER];
        }
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default();
    // First, so a second launch shows the window that is already open and stops there.
    #[cfg(desktop)]
    let app = app
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            desk::show(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![desk::HIDDEN]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build());
    app.plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let tasks = Tasks(open(app));
            // Without a keychain the start is only in the database.
            let _ = trial::start(&tasks);
            app.manage(tasks);
            app.manage(ai::open(app)?);
            app.manage(mail::Mail::default());
            app.manage(sync::Sync::default());
            #[cfg(desktop)]
            app.manage(voice::open(app)?);
            // Only now, because its first questions need all of the above.
            for window in &app.config().app.windows {
                let window = tauri::WebviewWindowBuilder::from_config(app, window)?.build()?;
                #[cfg(target_os = "ios")]
                fill_screen(&window)?;
                #[cfg(not(target_os = "ios"))]
                drop(window);
            }
            problems::start(app.handle());
            mail::start(app.handle());
            sync::start(app.handle());
            #[cfg(any(windows, target_os = "macos"))]
            desk::stay(app)?;
            #[cfg(desktop)]
            {
                desk::start(app.handle());
                updates::start(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            items,
            history,
            add,
            note,
            finish,
            reopen,
            snooze,
            edit,
            delete,
            add_step,
            check_step,
            delete_step,
            lists,
            add_list,
            delete_list,
            share,
            trial::trial,
            trial::export,
            problems::problem,
            problems::problems,
            problems::set_problems,
            #[cfg(desktop)]
            problems::show_log,
            sync::sync_status,
            sync::sync_start,
            sync::sync_ask,
            sync::sync_stop_asking,
            sync::sync_ways,
            sync::sync_sign_in,
            sync::sync_cancel_sign_in,
            sync::sync_begin,
            sync::sync_same,
            sync::sync_allow,
            sync::sync_refuse,
            sync::sync_look,
            sync::sync_recover,
            sync::sync_add,
            sync::sync_remove,
            sync::sync_leave,
            sync::sync_end,
            sync::ai_asking,
            sync::ai_connect,
            sync::ai_disconnect,
            mail::google_available,
            mail::connect_google,
            mail::cancel_google,
            mail::accounts,
            mail::disconnect,
            mail::check_mail,
            mail::allow_sending,
            mail::reply_to,
            mail::send_reply,
            ai::ai_status,
            ai::ai_turn_on,
            ai::ai_stop,
            ai::ai_turn_off,
            ai::draft_reply,
            ai::save_draft,
            #[cfg(desktop)]
            claude::claude,
            #[cfg(desktop)]
            claude::set_claude,
            #[cfg(desktop)]
            desk::desk,
            #[cfg(desktop)]
            desk::set_reminders,
            #[cfg(desktop)]
            desk::set_login,
            #[cfg(desktop)]
            updates::pending_update,
            #[cfg(desktop)]
            updates::check_update,
            #[cfg(desktop)]
            updates::install_update,
            #[cfg(desktop)]
            voice::voice_status,
            #[cfg(desktop)]
            voice::voice_turn_on,
            #[cfg(desktop)]
            voice::voice_stop,
            #[cfg(desktop)]
            voice::voice_turn_off,
            #[cfg(desktop)]
            voice::listen,
            #[cfg(desktop)]
            voice::heard
        ])
        .build(tauri::generate_context!())
        .expect("TimeBox could not start")
        .run(|_app, _event| {
            // Its icon in the Dock was clicked while the window was closed.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                desk::show(_app);
            }
        });
}
