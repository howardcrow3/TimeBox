//! Sign-ins live in the macOS and iOS Keychain or Windows Credential Manager, never in the database.
#[cfg(target_os = "linux")]
use for_tests::Entry;
#[cfg(not(target_os = "linux"))]
use keyring::Entry;

const SERVICE: &str = "studio.turtlebox.timebox";

fn entry(key: &str) -> Result<Entry, String> {
    Entry::new(SERVICE, key).map_err(|e| format!("The keychain could not be used: {e}"))
}

pub fn get(key: &str) -> Option<String> {
    entry(key).ok()?.get_password().ok()
}

/// Replaces what was there, and reads it back: a keychain that accepts a sign-in but does not
/// return it would otherwise look connected until the first check.
pub fn set(key: &str, value: &str) -> Result<(), String> {
    delete(key);
    entry(key)?
        .set_password(value)
        .map_err(|e| format!("The keychain did not save the sign-in: {e}"))?;
    if get(key).as_deref() != Some(value) {
        return Err("TimeBox could not read back the sign-in it saved to the keychain. If macOS asked, choose Always Allow and try again.".into());
    }
    Ok(())
}

pub fn delete(key: &str) {
    if let Ok(e) = entry(key) {
        let _ = e.delete_credential();
    }
}

/// TimeBox only runs on Linux for tests, where there is no keychain: a file in the test's own folder.
#[cfg(target_os = "linux")]
mod for_tests {
    use std::io::Result;
    use std::path::PathBuf;

    pub struct Entry(PathBuf);

    impl Entry {
        pub fn new(service: &str, key: &str) -> Result<Self> {
            let dir = dirs::data_dir().ok_or(std::io::ErrorKind::NotFound)?;
            let dir = dir.join(service).join("test-keychain");
            std::fs::create_dir_all(&dir)?;
            Ok(Self(dir.join(key.replace(['/', ':'], "_"))))
        }
        pub fn get_password(&self) -> Result<String> {
            std::fs::read_to_string(&self.0)
        }
        pub fn set_password(&self, value: &str) -> Result<()> {
            std::fs::write(&self.0, value)
        }
        pub fn delete_credential(&self) -> Result<()> {
            std::fs::remove_file(&self.0)
        }
    }
}
