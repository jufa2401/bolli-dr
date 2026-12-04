//! Where the store (login, settings, resume positions) lives: ~/Library/Application Support/org.justin.dr.desktop on
//! macOS, ~/.local/share/org.justin.dr.desktop on Linux. Bolli DR's directory (org.bolli.dr.desktop) is copied
//! there the first time (`store::adopt_legacy_dir`, the old one left in place), and its keys are renamed when the
//! store opens.
//!
//! Its login does not come along on macOS: Bolli DR sealed it with a key in its own Keychain item (service
//! org.bolli.dr.desktop), and the Keychain asks for the login password before another app (a new bundle id, same
//! Team ID) may read that item (checked on the mini: SecurityAgent's "… wants to use your confidential information
//! stored in "org.bolli.dr.desktop""). The app never reads it: that login counts as none (one log line), and
//! Justin logs in once more.

use std::path::{Path, PathBuf};

use justin_dr_core::api::store::{self, LEGACY_PREFIX, SEALED_SUFFIX, keys};

/// Bolli DR's bundle id: its data directory's name
pub const LEGACY_APP_ID: &str = "org.bolli.dr.desktop";

pub fn data_dir() -> PathBuf {
    data_dir_in(&dirs::data_dir().unwrap_or_else(std::env::temp_dir))
}

/// `<base>/org.justin.dr.desktop`, with Bolli DR's data copied in the first time
pub fn data_dir_in(base: &Path) -> PathBuf {
    let dir = base.join(crate::APP_ID);
    match store::adopt_legacy_dir(&dir, &base.join(LEGACY_APP_ID)) {
        Ok(true) if has_sealed_legacy_login(&dir) => justin_dr_core::log(&format!(
            "store: Bolli DR's login is sealed with the key in its own Keychain item ({LEGACY_APP_ID}), which this app \
             may not read without a Keychain password prompt: not read, no login (log in again once under Konto)"
        )),
        Ok(_) => {}
        Err(e) => justin_dr_core::log(&format!("store: cannot copy Bolli DR's data from {}: {e}", base.join(LEGACY_APP_ID).display())),
    }
    dir
}

/// The copied store holds Bolli DR's sealed login (`bolli.v1.session_enc`)
fn has_sealed_legacy_login(dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(dir.join("store.json")) else { return false };
    serde_json::from_str::<serde_json::Value>(&text)
        .is_ok_and(|v| v.get(format!("{LEGACY_PREFIX}{}{SEALED_SUFFIX}", keys::SESSION)).is_some())
}

#[cfg(test)]
mod tests {
    use super::{LEGACY_APP_ID, data_dir_in, has_sealed_legacy_login};
    use justin_dr_core::api::store::testutil::tempdir;
    use justin_dr_core::api::store::{Store, keys};
    use std::fs;

    #[test]
    fn bolli_dr_data_moves_under_the_new_bundle_id() {
        let base = tempdir("desk-base");
        let old = base.join(LEGACY_APP_ID);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("store.json"), r#"{"bolli.v1.quality": "720", "bolli.v1.okOnEpisode": "page", "bolli.v1.session_enc": "v1:00"}"#).unwrap();
        let dir = data_dir_in(&base);
        assert_eq!(dir, base.join("org.justin.dr.desktop"));
        assert!(has_sealed_legacy_login(&dir));
        let s = Store::open(dir.join("store.json"));
        assert_eq!(s.load::<String>(keys::QUALITY).as_deref(), Some("720"));
        assert_eq!(s.load::<String>(keys::OK_ON_EPISODE).as_deref(), Some("page"));
        let raw = fs::read_to_string(dir.join("store.json")).unwrap();
        assert!(raw.contains("justindr.v1.quality") && !raw.contains("bolli.v1."), "{raw}");
        // The old directory stays as it was; a second start copies nothing
        assert!(fs::read_to_string(old.join("store.json")).unwrap().contains("bolli.v1.quality"));
        s.save(keys::QUALITY, &"1080");
        data_dir_in(&base);
        assert_eq!(Store::open(dir.join("store.json")).load::<String>(keys::QUALITY).as_deref(), Some("1080"));
    }

    #[test]
    fn a_fresh_install_starts_empty() {
        let base = tempdir("desk-fresh");
        let dir = data_dir_in(&base);
        assert!(!dir.join("store.json").exists());
        assert!(!has_sealed_legacy_login(&dir));
    }
}
