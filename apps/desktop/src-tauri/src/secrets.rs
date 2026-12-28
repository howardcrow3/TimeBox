//! Sign-ins live in the macOS and iOS Keychain or Windows Credential Manager, never in the database.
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
