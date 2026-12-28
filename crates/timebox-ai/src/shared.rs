//! The model folder every Turtlebox app shares (CeeVee, Golden, Backer), so a model is downloaded
//! once. See `docs/SHARED_MODELS.md` in the ceevee repository for the convention.
//!
//! Layout under the shared folder (`<data dir>/studio.turtlebox/models`):
//!   `<file>.gguf`        a verified model, named by its catalog file name
//!   `.users/<app>.json`  the model files that app uses, so no app deletes a model another one needs

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::Result;

/// The folder name under the platform data directory, the same in every Turtlebox app.
pub const VENDOR_DIR: &str = "studio.turtlebox";

/// `<data dir>/studio.turtlebox/models`. `data_dir` is the platform data directory
/// (`~/Library/Application Support` on Mac, `%APPDATA%` on Windows).
pub fn shared_models_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(VENDOR_DIR).join("models")
}

fn users_dir(models: &Path) -> PathBuf {
    models.join(".users")
}

/// Record that `app` uses these model files. Call after a model is installed or loaded.
pub fn register_use(models: &Path, app: &str, files: &[String]) -> Result<()> {
    let dir = users_dir(models);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{app}.json"));
    let mut set: BTreeSet<String> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    set.extend(files.iter().cloned());
    std::fs::write(&path, serde_json::to_string(&set).unwrap_or_default())?;
    Ok(())
}

/// Whether `app` has said it uses `file`.
pub fn uses(models: &Path, app: &str, file: &str) -> bool {
    std::fs::read_to_string(users_dir(models).join(format!("{app}.json")))
        .ok()
        .and_then(|s| serde_json::from_str::<BTreeSet<String>>(&s).ok())
        .is_some_and(|set| set.contains(file))
}

/// Whether `app` may delete `file`: only if no other app lists it. Apps must call this
/// before removing a model and never delete without it.
pub fn can_delete(models: &Path, app: &str, file: &str) -> bool {
    let Ok(read) = std::fs::read_dir(users_dir(models)) else {
        return true;
    };
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == format!("{app}.json") || !name.ends_with(".json") {
            continue;
        }
        let used: BTreeSet<String> = std::fs::read_to_string(entry.path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if used.contains(file) {
            return false;
        }
    }
    true
}

/// Delete `file` for `app`: drops this app's claim, and removes the file only if nobody else
/// still uses it. Returns whether the file was removed.
pub fn release(models: &Path, app: &str, file: &str) -> Result<bool> {
    let claim = users_dir(models).join(format!("{app}.json"));
    if let Some(mut set) = std::fs::read_to_string(&claim)
        .ok()
        .and_then(|s| serde_json::from_str::<BTreeSet<String>>(&s).ok())
    {
        set.remove(file);
        std::fs::write(&claim, serde_json::to_string(&set).unwrap_or_default())?;
    }
    if can_delete(models, app, file) {
        let p = models.join(file);
        if p.exists() {
            std::fs::remove_file(p)?;
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_is_vendor_models() {
        let p = shared_models_dir(Path::new("/d"));
        assert!(p.ends_with("studio.turtlebox/models"));
    }

    #[test]
    fn one_app_cannot_delete_what_another_uses() {
        let t = tempfile::tempdir().unwrap();
        let m = t.path();
        std::fs::write(m.join("m.gguf"), b"x").unwrap();
        register_use(m, "ceevee", &["m.gguf".into()]).unwrap();
        register_use(m, "golden", &["m.gguf".into()]).unwrap();
        assert!(!release(m, "ceevee", "m.gguf").unwrap());
        assert!(m.join("m.gguf").exists());
        assert!(release(m, "golden", "m.gguf").unwrap());
        assert!(!m.join("m.gguf").exists());
    }
}
