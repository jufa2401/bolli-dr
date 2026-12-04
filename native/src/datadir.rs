//! Where the TV app keeps its data (the core takes the directory as an argument, `session::init`).

use std::ffi::OsString;
use std::path::PathBuf;

use justin_dr_core::api::store;

/// Where the app kept its data while it was called Bolli DR (app id org.bolli.dr.native), under `$HOME`
const LEGACY_DIR: &str = ".local/share/bolli-dr-native";

/// Where the app keeps its data: `JUSTIN_DR_DATA_DIR`, else `$HOME/.local/share/justin-dr-native`, else the temp dir
/// (which on the TV is a tmpfs: tokens would not survive a reboot there). The first time, Bolli DR's data
/// (`$HOME/.local/share/bolli-dr-native`: the login, settings, resume positions) is copied there (`store::adopt_legacy_dir`).
///
/// TODO(TV): not verified on the TV. The app's own directory (/media/developer/apps/usr/palm/applications/...)
/// is replaced by a reinstall and must not be used. A probe earlier showed the app runs as root with
/// HOME=/home/root, an ext4 partition mounted rw, so `$HOME` should persist; /media/developer
/// (world-writable, ext4, where other native apps keep `<appid>-data` dirs) is the alternative if it does not.
/// Check that a saved login survives an app restart and a TV reboot.
pub fn data_dir() -> PathBuf {
    data_dir_from(std::env::var_os("JUSTIN_DR_DATA_DIR"), std::env::var_os("HOME"))
}

fn data_dir_from(env_dir: Option<OsString>, home: Option<OsString>) -> PathBuf {
    let home = home.filter(|d| !d.is_empty()).map(PathBuf::from);
    let mut candidates = Vec::new();
    if let Some(dir) = env_dir.filter(|d| !d.is_empty()) {
        candidates.push(PathBuf::from(dir));
    }
    if let Some(home) = &home {
        candidates.push(home.join(".local/share/justin-dr-native"));
    }
    candidates.push(std::env::temp_dir().join("justin-dr-native"));
    let dir = store::pick_data_dir(&candidates);
    if let Some(home) = &home
        && let Err(e) = store::adopt_legacy_dir(&dir, &home.join(LEGACY_DIR))
    {
        crate::log(&format!("store: cannot copy Bolli DR's data from {}: {e}", home.join(LEGACY_DIR).display()));
    }
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use justin_dr_core::api::store::keys;
    use justin_dr_core::api::store::testutil::tempdir;
    use justin_dr_core::api::store::{PREFIX, Store};
    use std::fs;

    #[test]
    fn bolli_dr_login_and_settings_move_to_the_new_dir() {
        let home = tempdir("tv-home");
        let old = home.join(LEGACY_DIR);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("store.json"), r#"{"bolli.v1.session": {"refreshToken": "tv-r", "profileId": "p"}, "bolli.v1.remote": "gtv"}"#).unwrap();
        fs::write(old.join("keys.json"), r#"{"1": "red"}"#).unwrap();
        let dir = data_dir_from(None, Some(home.clone().into()));
        assert_eq!(dir, home.join(".local/share/justin-dr-native"));
        assert_eq!(fs::read(dir.join("keys.json")).unwrap(), fs::read(old.join("keys.json")).unwrap());
        let s = Store::open(dir.join("store.json"));
        assert_eq!(s.load_value(keys::SESSION).unwrap()["refreshToken"], "tv-r");
        assert_eq!(s.load::<String>(keys::REMOTE).as_deref(), Some("gtv"));
        let raw = fs::read_to_string(dir.join("store.json")).unwrap();
        assert!(raw.contains(&format!("{PREFIX}session")) && !raw.contains("bolli.v1."), "{raw}");
        // The old directory is left as it was
        assert!(fs::read_to_string(old.join("store.json")).unwrap().contains("bolli.v1.session"));
        // Later starts keep the new store (a logout there is not undone by the old copy)
        s.remove(keys::SESSION);
        assert_eq!(data_dir_from(None, Some(home.clone().into())), dir);
        assert!(Store::open(dir.join("store.json")).load_value(keys::SESSION).is_none());
    }

    #[test]
    fn the_env_dir_wins_and_also_gets_the_old_data() {
        let home = tempdir("tv-home-env");
        let old = home.join(LEGACY_DIR);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("store.json"), r#"{"bolli.v1.quality": "720"}"#).unwrap();
        let env = home.join("elsewhere");
        let dir = data_dir_from(Some(env.clone().into()), Some(home.clone().into()));
        assert_eq!(dir, env);
        assert_eq!(Store::open(dir.join("store.json")).load::<String>(keys::QUALITY).as_deref(), Some("720"));
    }

    #[test]
    fn a_fresh_install_starts_empty() {
        let home = tempdir("tv-home-fresh");
        let dir = data_dir_from(None, Some(home.clone().into()));
        assert_eq!(dir, home.join(".local/share/justin-dr-native"));
        assert!(!dir.join("store.json").exists());
    }
}
