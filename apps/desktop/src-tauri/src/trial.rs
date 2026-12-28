//! The free trial's start is also kept in the keychain, so that a new database does not start it again.
use tauri::{AppHandle, Manager, State};
use timebox_core::Trial;

use crate::{secrets, text, Answer, Tasks};

const START: &str = "trial start";

/// Starts the trial the first time TimeBox runs.
pub fn start(tasks: &Tasks) -> Answer<()> {
    let kept = secrets::get(START).and_then(|t| t.parse().ok());
    let trial = tasks.store()?.trial(kept).map_err(text)?;
    if kept != Some(trial.start) {
        secrets::set(START, &trial.start.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn trial(tasks: State<Tasks>) -> Answer<Trial> {
    tasks.store()?.trial(None).map_err(text)
}

/// Writes every task to a new file and says where it is. A phone has no Downloads folder, but shows
/// the app's own one in Files (`Info.ios.plist`).
#[tauri::command]
pub fn export(app: AppHandle, tasks: State<Tasks>) -> Answer<String> {
    use std::io::Write;

    let table = tasks.store()?.export().map_err(text)?;
    let paths = app.path();
    let (dir, place) = if cfg!(mobile) {
        (paths.document_dir(), "in the Files app, under TimeBox,")
    } else {
        let dir = paths.download_dir().or_else(|_| paths.home_dir());
        (dir, "in your Downloads folder")
    };
    let dir = dir.map_err(|e| e.to_string())?;
    let day = chrono::Local::now().format("%Y-%m-%d");
    for n in 1.. {
        let again = if n > 1 {
            format!(" ({n})")
        } else {
            String::new()
        };
        let name = format!("TimeBox tasks {day}{again}.csv");
        let path = dir.join(&name);
        match std::fs::File::create_new(&path) {
            Ok(mut f) => {
                f.write_all(table.as_bytes()).map_err(|e| e.to_string())?;
                #[cfg(desktop)]
                let _ = tauri_plugin_opener::OpenerExt::opener(&app).reveal_item_in_dir(&path);
                return Ok(format!("Saved {place} as “{name}”."));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => {
                return Err(format!(
                    "The file could not be saved in {}: {e}",
                    dir.display()
                ))
            }
        }
    }
    unreachable!()
}
