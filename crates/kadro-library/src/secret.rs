//! Passwords, in the system's own store: Keychain, Credential Manager,
//! Secret Service, or Android's keystore.
//!
//! These calls wait for the system, which may ask the user to unlock it:
//! never make them on the UI thread.

use std::sync::{Arc, OnceLock};

use keyring_core::{CredentialStore, Entry, Error};

const SERVICE: &str = "app.kadro.player";

/// The store, or why there is none (a Linux desktop without Secret Service).
fn store() -> Result<&'static Arc<CredentialStore>, String> {
    static STORE: OnceLock<Arc<CredentialStore>> = OnceLock::new();
    if let Some(store) = STORE.get() {
        return Ok(store);
    }
    #[cfg(target_os = "macos")]
    let opened = apple_native_keyring_store::keychain::Store::new();
    #[cfg(target_os = "ios")]
    let opened = apple_native_keyring_store::protected::Store::new();
    #[cfg(target_os = "windows")]
    let opened = windows_native_keyring_store::Store::new();
    #[cfg(target_os = "android")]
    let opened = on_android();
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "ios", target_os = "android"))))]
    let opened = zbus_secret_service_keyring_store::Store::new();
    let opened = opened.map_err(|error| error.to_string())?;
    Ok(STORE.get_or_init(|| opened))
}

/// The one on Android. Its key never leaves the phone, and goes when the app goes. A backup
/// brings the passwords back without it, here or on another phone: nobody can read them any
/// more, and the store does not open as long as they are there. So they are deleted, and the
/// servers ask for them once more.
#[cfg(target_os = "android")]
fn on_android() -> Result<Arc<android_native_keyring_store::Store>, Error> {
    use std::collections::HashMap;

    use android_native_keyring_store::Store;

    match Store::new() {
        Err(Error::BadStoreFormat(why)) if Store::delete(&HashMap::new())? => {
            log::warn!("the passwords are lost: {why}");
            Store::new()
        }
        opened => opened,
    }
}

fn entry(name: &str) -> Result<Entry, String> {
    Entry::new_in_store(store()?, SERVICE, name).map_err(|error| error.to_string())
}

/// Keeps `password` under `name`.
pub fn save(name: &str, password: &str) -> Result<(), String> {
    let saved = entry(name)?.set_password(password);
    saved.map_err(|error| error.to_string())
}

/// The password under `name`, if there is one.
pub fn load(name: &str) -> Result<Option<String>, String> {
    match entry(name)?.get_password() {
        Ok(password) => Ok(Some(password)),
        Err(Error::NoEntry) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

pub fn delete(name: &str) -> Result<(), String> {
    match entry(name)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    /// It needs the system's store, unlocked: run it by hand.
    #[test]
    #[ignore = "writes to the system's password store"]
    fn keeps_a_password() {
        let name = format!("test-{}", std::process::id());
        assert_eq!(super::load(&name), Ok(None));
        super::save(&name, "sésame 芝麻").unwrap();
        assert_eq!(super::load(&name), Ok(Some("sésame 芝麻".into())));
        super::delete(&name).unwrap();
        super::delete(&name).unwrap();
        assert_eq!(super::load(&name), Ok(None));
    }
}
