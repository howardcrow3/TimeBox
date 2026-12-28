//! Letting Claude on this computer use TimeBox: Claude's apps start TimeBox themselves, with `--mcp`,
//! and talk to `timebox-mcp`.
use std::path::{Path, PathBuf};

use serde::Serialize;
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

fn read(folder: &Path) -> Answer<Map<String, Value>> {
    let text = match std::fs::read_to_string(folder.join(FILE)) {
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
            folder.join(FILE).display()
        )
    })
}

const FILE: &str = "claude_desktop_config.json";

/// Adds TimeBox to one settings file, or takes it out, and leaves everything else in it as it was.
fn change(folder: &Path, program: Option<&str>) -> Answer<()> {
    let mut all = read(folder)?;
    let servers = all
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("Claude's settings file is not in order, so TimeBox left it alone.")?;
    match program {
        Some(p) => {
            servers.insert(NAME.into(), json!({ "command": p, "args": [FLAG] }));
        }
        None => {
            servers.remove(NAME);
        }
    }
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    // Written beside it first, so that a full disk can't leave half a file.
    let (new, file) = (folder.join(format!("{FILE}.timebox")), folder.join(FILE));
    std::fs::write(&new, text + "\n")
        .and_then(|()| std::fs::rename(&new, &file))
        .map_err(|e| format!("Claude's settings could not be changed: {e}"))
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

#[derive(Serialize)]
pub struct Claude {
    /// Claude Desktop is on this computer.
    desktop: bool,
    on: bool,
    /// Adds TimeBox to Claude Code.
    command: String,
}

#[tauri::command]
pub fn claude() -> Claude {
    let folders = folders();
    let has = |f: &PathBuf| {
        read(f).is_ok_and(|all| all.get("mcpServers").and_then(|m| m.get(NAME)).is_some())
    };
    Claude {
        desktop: !folders.is_empty(),
        on: !folders.is_empty() && folders.iter().all(has),
        command: program()
            .map(|p| format!("claude mcp add --scope user {NAME} -- \"{p}\" {FLAG}"))
            .unwrap_or_default(),
    }
}

#[tauri::command]
pub fn set_claude(on: bool) -> Answer<()> {
    let program = if on { Some(program()?) } else { None };
    folders()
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
        change(&dir, Some("/a b/TimeBox")).unwrap();
        assert_eq!(read(&dir).unwrap()["mcpServers"][NAME]["args"][0], FLAG);
        let theirs = r#"{"z":1,"mcpServers":{"other":{"command":"x"}},"a":[2]}"#;
        std::fs::write(dir.join(FILE), theirs).unwrap();
        change(&dir, Some("/a b/TimeBox")).unwrap();
        assert_eq!(
            read(&dir).unwrap()["mcpServers"][NAME]["command"],
            "/a b/TimeBox"
        );
        change(&dir, None).unwrap();
        let was: Map<String, Value> = serde_json::from_str(theirs).unwrap();
        assert_eq!(read(&dir).unwrap(), was);
        std::fs::write(dir.join(FILE), "{ oops").unwrap();
        assert!(change(&dir, None).is_err());
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{ oops");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
