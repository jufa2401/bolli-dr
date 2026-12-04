//! The OS keychain for DR's login tokens (bolli-core's `SecretStore`) through the `keyring` crate: the Secret Service
//! on Linux (GNOME Keyring, KWallet), the login keychain on macOS (generic password, service `org.bolli.dr.desktop`,
//! account `session`). Without one the core keeps the login in `store.json` and logs why.
//!
//! Used on Linux only for now. On macOS it works (checked: the login moved into the Keychain and out of the file),
//! but every *update* then asks "Bolli DR wants to access key org.bolli.dr.desktop in your keychain" with the login
//! keychain's password: an item's partition list names the code that made it, by Team ID when the signature has one,
//! else by the build's cdhash. The self-signed "Bolli DR Local Signing" identity keeps the designated requirement
//! stable but has no Team ID, so the partition is `cdhash:…` and changes every build. Signed with an Apple-issued
//! identity (Apple Development / Developer ID: `teamid:…`), macOS can join `for_this_os`.

use std::sync::Arc;

use bolli_core::api::store::SecretStore;
use keyring::{Entry, Error};

/// The secret store the app uses on this OS (None: the login stays in store.json)
pub fn for_this_os(service: &str) -> Option<Arc<dyn SecretStore>> {
    // macOS: the app is signed with an Apple-issued identity (Team ID), so the Keychain item's access survives updates
    if cfg!(any(target_os = "linux", target_os = "macos")) { Some(Arc::new(Keychain::new(service))) } else { None }
}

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
