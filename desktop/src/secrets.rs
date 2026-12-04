//! The OS keychain for DR's login tokens (bolli-core's `SecretStore`): the macOS Keychain (the login keychain, a
//! generic password with service `org.bolli.dr.desktop`, account `session`), the Secret Service on Linux (GNOME
//! Keyring, KWallet), through the `keyring` crate. Without one the core keeps the login in `store.json` and logs why.
//!
//! macOS asks the user before an app reads an item that another *code signature* made. An ad-hoc signature
//! (`codesign -s -`) is a new one every build, so the packaged app is signed with the stable identity from
//! `scripts/signing-setup.sh` (see README › Building and packaging): updates then read the item without a dialog.

use bolli_core::api::store::SecretStore;
use keyring::{Entry, Error};

pub struct Keychain {
    service: String,
}

impl Keychain {
    pub fn new(service: &str) -> Keychain {
        Keychain { service: service.to_string() }
    }

    fn entry(&self, key: &str) -> Result<Entry, String> {
        Entry::new(&self.service, key).map_err(|e| e.to_string())
    }
}

impl SecretStore for Keychain {
    fn name(&self) -> String {
        // TODO(linux): Secret Service not tried yet (no Linux machine to run it on)
        if cfg!(target_os = "macos") { "the macOS Keychain".into() } else { "the Secret Service".into() }
    }

    fn get(&self, key: &str) -> Result<Option<String>, String> {
        match self.entry(key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.entry(key)?.set_password(value).map_err(|e| e.to_string())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}
