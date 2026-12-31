//! Letting Claude on this computer use TimeBox: Claude's apps start TimeBox themselves, with `--mcp`,
//! and talk to `timebox-mcp`.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use timebox_core::Store;

use crate::Answer;

pub const FLAG: &str = "--mcp";
const NAME: &str = "timebox";

/// Runs as the connector, without a window, until the AI app hangs up.
pub fn serve() -> Result<(), String> {
    // The same folder the window uses.
    let dir = dirs::data_dir()
        .ok_or("no data folder")?
        .join("studio.turtlebox.timebox");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let store = Store::open(&dir.join("timebox.db")).map_err(|e| e.to_string())?;
    timebox_mcp::Server::new(store)
        .run(std::io::stdin().lock(), std::io::stdout().lock())
        .map_err(|e| e.to_string())
}

/// Claude Desktop's settings folders on this computer. On Windows the store version keeps its own,
/// and reads that one even when the usual one is there too.
fn folders() -> Vec<PathBuf> {
    let mut all: Vec<_> = dirs::config_dir()
        .map(|d| d.join("Claude"))
        .into_iter()
        .collect();
    if cfg!(windows) {
        let packages = dirs::data_local_dir().map(|d| d.join("Packages"));
        let packages = packages.and_then(|p| std::fs::read_dir(p).ok());
        all.extend(
            packages
                .into_iter()
                .flatten()
                .flatten()
                .filter(|p| p.file_name().to_string_lossy().starts_with("Claude_"))
                .map(|p| p.path().join("LocalCache").join("Roaming").join("Claude")),
        );
    }
    all.retain(|d| d.is_dir());
    all
}

/// The settings files of one of Claude's apps, if it is on this computer.
fn files(app: App) -> Vec<PathBuf> {
    match app {
        App::Desktop => folders().iter().map(|f| f.join(FILE)).collect(),
        // Made the first time Claude Code runs. The Code tab in Claude Desktop reads it too.
        App::Code => dirs::home_dir()
            .map(|h| h.join(".claude.json"))
            .filter(|f| f.is_file())
            .into_iter()
            .collect(),
    }
}

fn read(file: &Path) -> Answer<Map<String, Value>> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("Claude's settings could not be read: {e}")),
    };
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    serde_json::from_str(text).map_err(|_| {
        format!(
            "Claude's settings file is not in order, so TimeBox left it alone: {}",
            file.display()
        )
    })
}

/// In a folder of Claude Desktop.
const FILE: &str = "claude_desktop_config.json";

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum App {
    Desktop,
    Code,
}

/// Adds TimeBox to one settings file, or takes it out, and leaves everything else in it as it was.
fn change(file: &Path, program: Option<&str>) -> Answer<()> {
    // Some people keep their settings elsewhere and link to them.
    let file = &file.canonicalize().unwrap_or_else(|_| file.into());
    let mut all = read(file)?;
    let servers = all
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("Claude's settings file is not in order, so TimeBox left it alone.")?;
    match program {
        Some(p) => {
            let ours = json!({ "type": "stdio", "command": p, "args": [FLAG] });
            servers.insert(NAME.into(), ours);
        }
        None => {
            servers.remove(NAME);
        }
    }
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    // Written beside it first, so that a full disk can't leave half a file. Only then does it take the
    // file's place, and nobody can read it who could not read that one.
    let mut new = file.clone().into_os_string();
    new.push(".timebox");
    let replace = || {
        std::fs::write(&new, "")?;
        if let Ok(was) = std::fs::metadata(file) {
            std::fs::set_permissions(&new, was.permissions())?;
        }
        std::fs::write(&new, text + "\n")?;
        std::fs::rename(&new, file)
    };
    replace().map_err(|e| format!("Claude's settings could not be changed: {e}"))
}

fn program() -> Answer<String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy();
    // Opened from the disk image or straight from Downloads, macOS runs it from a place that goes away.
    if exe.starts_with("/Volumes/") || exe.contains("/AppTranslocation/") {
        return Err(
            "Move TimeBox to your Applications folder and open it from there first.".into(),
        );
    }
    Ok(exe.into())
}

/// Whether one of Claude's apps uses TimeBox, or nothing when it is not on this computer.
fn on(app: App) -> Option<bool> {
    let has = |f: &PathBuf| {
        read(f).is_ok_and(|all| all.get("mcpServers").and_then(|m| m.get(NAME)).is_some())
    };
    let files = files(app);
    (!files.is_empty()).then(|| files.iter().all(has))
}

#[derive(Serialize)]
pub struct Claude {
    desktop: Option<bool>,
    code: Option<bool>,
}

#[tauri::command]
pub fn claude() -> Claude {
    Claude {
        desktop: on(App::Desktop),
        code: on(App::Code),
    }
}

#[tauri::command]
pub fn set_claude(place: App, on: bool) -> Answer<()> {
    let program = if on { Some(program()?) } else { None };
    files(place)
        .iter()
        .try_for_each(|f| change(f, program.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claudes_other_settings_are_kept() {
        let dir = std::env::temp_dir().join(format!("timebox-claude-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        change(&file, Some("/a b/TimeBox")).unwrap();
        assert_eq!(read(&file).unwrap()["mcpServers"][NAME]["args"][0], FLAG);
        let theirs = r#"{"z":1,"mcpServers":{"other":{"command":"x"}},"a":[2]}"#;
        std::fs::write(&file, theirs).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, PermissionsExt::from_mode(0o600)).unwrap();
            change(&file, None).unwrap();
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        change(&file, Some("/a b/TimeBox")).unwrap();
        assert_eq!(
            read(&file).unwrap()["mcpServers"][NAME]["command"],
            "/a b/TimeBox"
        );
        change(&file, None).unwrap();
        let was: Map<String, Value> = serde_json::from_str(theirs).unwrap();
        assert_eq!(read(&file).unwrap(), was);
        std::fs::write(&file, "{ oops").unwrap();
        assert!(change(&file, None).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{ oops");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
