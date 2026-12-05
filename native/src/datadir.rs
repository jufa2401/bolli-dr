//! Where the TV app keeps its data (the core takes the directory as an argument, `session::init`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use justin_dr_core::api::store;

/// Where the app kept its data while it was called Bolli DR (app id org.bolli.dr.native), under `$HOME`
const LEGACY_DIR: &str = ".local/share/bolli-dr-native";

/// Where the app keeps its data: `JUSTIN_DR_DATA_DIR`, else `/media/developer/org.justin.dr.native-data` (the TV's
/// persistent, world-writable ext4 partition where other homebrew apps keep their `<appid>-data` dirs), else
/// `$HOME/.local/share/justin-dr-native`, else the temp dir. On the TV the app runs as a jailed user that cannot write
/// `$HOME`, so before 0.10.1 everything landed in /tmp (a tmpfs): the login and resume positions were lost at every
/// reboot. The first time, the data is copied from there (`/tmp/justin-dr-native`), and Bolli DR's
/// (`$HOME/.local/share/bolli-dr-native`) if the TV still has it (`store::adopt_legacy_dir`, the old dirs are left).
pub fn data_dir() -> PathBuf {
    data_dir_from(std::env::var_os("JUSTIN_DR_DATA_DIR"), std::env::var_os("HOME"), Path::new(MEDIA_DEVELOPER), &std::env::temp_dir())
}

/// The TV's persistent partition for homebrew apps
const MEDIA_DEVELOPER: &str = "/media/developer";
/// The data dir there
const MEDIA_DIR: &str = "org.justin.dr.native-data";

fn data_dir_from(env_dir: Option<OsString>, home: Option<OsString>, media: &Path, temp: &Path) -> PathBuf {
    let home = home.filter(|d| !d.is_empty()).map(PathBuf::from);
    let mut candidates = Vec::new();
    if let Some(dir) = env_dir.filter(|d| !d.is_empty()) {
        candidates.push(PathBuf::from(dir));
    }
    // Only on the TV (the partition exists there): never create it on a host
    if media.is_dir() {
        candidates.push(media.join(MEDIA_DIR));
    }
    if let Some(home) = &home {
        candidates.push(home.join(".local/share/justin-dr-native"));
    }
    let tmp_dir = temp.join("justin-dr-native");
    candidates.push(tmp_dir.clone());
    let dir = store::pick_data_dir(&candidates);
    // Earlier homes of the data, newest first: the first one with a store.json is copied (once, while `dir` has none)
    let mut old: Vec<PathBuf> = vec![tmp_dir];
    if let Some(home) = &home {
        old.push(home.join(".local/share/justin-dr-native"));
        old.push(home.join(LEGACY_DIR));
    }
    for from in old.iter().filter(|o| **o != dir) {
        match store::adopt_legacy_dir(&dir, from) {
            Ok(true) => break,
            Ok(false) => {}
            Err(e) => crate::log(&format!("store: cannot copy the data from {}: {e}", from.display())),
        }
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
        let dir = data_dir_from(None, Some(home.clone().into()), &home.join("no-media"), &home.join("tmp"));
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
        assert_eq!(data_dir_from(None, Some(home.clone().into()), &home.join("no-media"), &home.join("tmp")), dir);
        assert!(Store::open(dir.join("store.json")).load_value(keys::SESSION).is_none());
    }

    #[test]
    fn the_env_dir_wins_and_also_gets_the_old_data() {
        let home = tempdir("tv-home-env");
        let old = home.join(LEGACY_DIR);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("store.json"), r#"{"bolli.v1.quality": "720"}"#).unwrap();
        let env = home.join("elsewhere");
        let dir = data_dir_from(Some(env.clone().into()), Some(home.clone().into()), &home.join("no-media"), &home.join("tmp"));
        assert_eq!(dir, env);
        assert_eq!(Store::open(dir.join("store.json")).load::<String>(keys::QUALITY).as_deref(), Some("720"));
    }

    #[test]
    fn a_fresh_install_starts_empty() {
        let home = tempdir("tv-home-fresh");
        let dir = data_dir_from(None, Some(home.clone().into()), &home.join("no-media"), &home.join("tmp"));
        assert_eq!(dir, home.join(".local/share/justin-dr-native"));
        assert!(!dir.join("store.json").exists());
    }

    #[test]
    fn on_the_tv_the_data_moves_from_tmp_to_the_persistent_partition() {
        let home = tempdir("tv-home-media");
        let (media, temp) = (home.join("media-developer"), home.join("tmp"));
        fs::create_dir_all(&media).unwrap();
        // Before 0.10.1 the jailed app could not write $HOME and kept everything in /tmp/justin-dr-native
        let tmp_dir = temp.join("justin-dr-native");
        fs::create_dir_all(&tmp_dir).unwrap();
        fs::write(tmp_dir.join("store.json"), format!(r#"{{"{PREFIX}session": {{"refreshToken": "tv-r", "profileId": "p"}}}}"#)).unwrap();
        let dir = data_dir_from(None, Some(home.clone().into()), &media, &temp);
        assert_eq!(dir, media.join(MEDIA_DIR));
        assert_eq!(Store::open(dir.join("store.json")).load_value(keys::SESSION).unwrap()["refreshToken"], "tv-r");
        // A later start keeps the persistent copy (a logout there is not undone by /tmp)
        Store::open(dir.join("store.json")).remove(keys::SESSION);
        assert_eq!(data_dir_from(None, Some(home.clone().into()), &media, &temp), dir);
        assert!(Store::open(dir.join("store.json")).load_value(keys::SESSION).is_none());
    }
}
