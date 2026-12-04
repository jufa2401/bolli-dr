//! Persistent key/value JSON store: the web app's versioned localStorage (src/core/store.ts) as one file.
//!
//! Keys are the web app's: `bolli.v1.<key>` (the prefix is the store's version; a change of format bumps it and
//! the old entries are left alone). The file is one JSON object of those full keys, i.e. a dump of the web
//! app's localStorage. Like store.ts it never fails: a missing, unreadable or corrupt file is an empty store
//! (a corrupt one is kept aside as `<file>.corrupt`), a failed write only means the next start has no cache.
//! Writes are atomic: a temp file in the same directory, flushed to disk, then renamed over the file.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// store.ts's PREFIX
pub const PREFIX: &str = "bolli.v1.";
pub const APP_ID: &str = "org.bolli.dr.native";

/// Keys the web app keeps (store.ts `load`/`save` callers), for the other modules
pub mod keys {
    /// auth::Session
    pub const SESSION: &str = "session";
    /// settings.ts: 'list' | 'guide'
    pub const LIVE_PAGE: &str = "livePage";
    /// settings.ts: 'gtv' | 'lg'
    pub const REMOTE: &str = "remote";
    /// settings.ts: bool
    pub const COLOUR_KEYS: &str = "colourKeys";
    /// choices.ts: 'off' | 'foreign' | 'all'
    pub const SUBTITLES: &str = "subtitles";
    /// choices.ts: 'off' | 'spoken' | 'described' | 'signed' | 'syn'
    pub const ACCESS: &str = "access";
    /// choices.ts: 'subtitles' | 'access'
    pub const CHOICE_LATEST: &str = "choiceLatest";
    /// choices.ts: 'auto' | '1080' | '720' | '540'
    pub const QUALITY: &str = "quality";
    /// settings.ts: 'play' | 'page' (OK on a single title: play at once, or open its page; the TV app's)
    pub const OK_ON_EPISODE: &str = "okOnEpisode";
    /// theme id
    pub const THEME: &str = "theme";
    /// main.ts: {channels, schedules, savedAt}, Live's last known state
    pub const LIVE: &str = "live";
    /// main.ts: Forside's kept page ({who, page, items}), drawn at once at the next start
    pub const FORSIDE: &str = "forside";
}

pub struct Store {
    /// None: in memory only (tests, or no writable directory)
    path: Option<PathBuf>,
    map: Mutex<BTreeMap<String, Value>>,
    write_error: Mutex<Option<String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Store {
    /// A store that lives in memory only
    pub fn in_memory() -> Store {
        Store { path: None, map: Mutex::new(BTreeMap::new()), write_error: Mutex::new(None) }
    }

    /// Opens (and reads) the store file; never fails
    pub fn open(path: impl Into<PathBuf>) -> Store {
        let path = path.into();
        let map = read_file(&path);
        Store { path: Some(path), map: Mutex::new(map), write_error: Mutex::new(None) }
    }

    /// store.ts `load`: None for a missing key, a stored null, or a value that is not a T
    pub fn load<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = lock(&self.map).get(&format!("{PREFIX}{key}")).cloned()?;
        serde_json::from_value(value).ok()
    }

    pub fn load_value(&self, key: &str) -> Option<Value> {
        lock(&self.map).get(&format!("{PREFIX}{key}")).filter(|v| !v.is_null()).cloned()
    }

    /// store.ts `save`: kept in memory and written to the file at once
    pub fn save<T: Serialize>(&self, key: &str, value: &T) {
        let Ok(value) = serde_json::to_value(value) else { return };
        let mut map = lock(&self.map);
        map.insert(format!("{PREFIX}{key}"), value);
        self.write(&map);
    }

    /// Forgets a key (store.ts has none; `save(key, null)` there)
    pub fn remove(&self, key: &str) {
        let mut map = lock(&self.map);
        if map.remove(&format!("{PREFIX}{key}")).is_some() {
            self.write(&map);
        }
    }

    /// Keys of the current version, without the prefix
    pub fn keys(&self) -> Vec<String> {
        lock(&self.map).keys().filter_map(|k| k.strip_prefix(PREFIX).map(str::to_string)).collect()
    }

    /// Why the last write failed, for a log line
    pub fn last_write_error(&self) -> Option<String> {
        lock(&self.write_error).clone()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn write(&self, map: &BTreeMap<String, Value>) {
        let Some(path) = &self.path else { return };
        let result = write_atomic(path, &serde_json::to_string(map).unwrap_or_else(|_| "{}".into()));
        *lock(&self.write_error) = result.err().map(|e| format!("{}: {e}", path.display()));
    }
}

fn read_file(path: &Path) -> BTreeMap<String, Value> {
    let Ok(bytes) = fs::read(path) else { return BTreeMap::new() };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(o)) => o.into_iter().collect(),
        _ => {
            // Keep what is there for a look, start empty
            let mut aside = path.as_os_str().to_owned();
            aside.push(".corrupt");
            let _ = fs::rename(path, aside);
            BTreeMap::new()
        }
    }
}

/// Temp file next to the target, synced, then renamed over it (a power cut leaves the old or the new file)
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let result = (|| {
        // Owner-only: the store holds DR's login tokens (a file other users could read would leak the login)
        let mut f = {
            let mut o = fs::OpenOptions::new();
            o.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            o.open(&tmp)?
        };
        #[cfg(unix)]
        fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// The first directory of the candidates that can be created and written to; the last one when none can (the
/// store then simply fails to write)
pub fn pick_data_dir(candidates: &[PathBuf]) -> PathBuf {
    for dir in candidates {
        if fs::create_dir_all(dir).is_err() {
            continue;
        }
        let probe = dir.join(".probe");
        if fs::write(&probe, b"x").is_ok() {
            let _ = fs::remove_file(&probe);
            return dir.clone();
        }
    }
    candidates.last().cloned().unwrap_or_else(|| PathBuf::from("."))
}

static GLOBAL: OnceLock<Arc<Store>> = OnceLock::new();

/// Opens the app's store (`<data_dir>/store.json`) as the global one. The host decides where its data lives (the TV
/// app: its webOS directory; a desktop app: `dirs::data_dir()/bolli-dr`). The first call wins; later ones give the
/// same store whatever directory they pass. The directory is created on the first write.
pub fn init_global(data_dir: &Path) -> Arc<Store> {
    GLOBAL.get_or_init(|| Arc::new(Store::open(data_dir.join("store.json")))).clone()
}

/// The global store once `init_global` (or `session::init`) has run; before that a fresh in-memory one (host
/// tests: nothing touches a real file by accident)
pub fn global() -> Arc<Store> {
    GLOBAL.get().cloned().unwrap_or_else(|| Arc::new(Store::in_memory()))
}

#[cfg(any(test, feature = "test-util"))]
pub mod testutil {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fresh empty directory under the scratch temp dir
    pub fn tempdir(name: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("bolli-test-{}-{}-{name}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::tempdir;
    use super::*;

        #[cfg(unix)]
    #[test]
    fn the_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("bolli-store-mode-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("store.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, b"{}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic(&path, "{\"bolli.v1.quality\": \"1080\"}").unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saves_and_loads_across_a_reopen() {
        let dir = tempdir("reopen");
        let path = dir.join("store.json");
        let s = Store::open(&path);
        assert_eq!(s.load::<String>("quality"), None);
        s.save("quality", &"720");
        s.save("colourKeys", &false);
        s.save("live", &serde_json::json!({"channels": [1, 2], "savedAt": 5}));
        let s = Store::open(&path);
        assert_eq!(s.load::<String>("quality").as_deref(), Some("720"));
        // false is a value, not "nothing" (settings.ts colourKeys: !== false)
        assert_eq!(s.load::<bool>("colourKeys"), Some(false));
        assert_eq!(s.load_value("live").unwrap()["channels"][1], 2);
        let mut keys = s.keys();
        keys.sort();
        assert_eq!(keys, ["colourKeys", "live", "quality"]);
    }

    #[test]
    fn file_holds_the_web_apps_keys() {
        let dir = tempdir("keys");
        let path = dir.join("store.json");
        Store::open(&path).save("session", &serde_json::json!({"refreshToken": "r"}));
        let raw: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["bolli.v1.session"]["refreshToken"], "r");
    }

    #[test]
    fn corrupt_file_is_an_empty_store_and_kept_aside() {
        let dir = tempdir("corrupt");
        let path = dir.join("store.json");
        fs::write(&path, b"{\"bolli.v1.quality\": \"7").unwrap();
        let s = Store::open(&path);
        assert_eq!(s.load::<String>("quality"), None);
        assert!(dir.join("store.json.corrupt").exists());
        s.save("quality", &"540");
        assert_eq!(Store::open(&path).load::<String>("quality").as_deref(), Some("540"));
        // Valid JSON that is not an object is corrupt too
        fs::write(&path, b"[1,2,3]").unwrap();
        assert!(Store::open(&path).keys().is_empty());
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(Store::open(&path).keys().is_empty());
    }

    #[test]
    fn wrong_type_is_none_and_null_is_nothing() {
        let s = Store::in_memory();
        s.save("quality", &5);
        assert_eq!(s.load::<String>("quality"), None);
        s.save("session", &Value::Null);
        assert_eq!(s.load::<String>("session"), None);
        assert!(s.load_value("session").is_none());
    }

    #[test]
    fn other_versions_are_left_alone() {
        let dir = tempdir("versions");
        let path = dir.join("store.json");
        fs::write(&path, br#"{"bolli.v0.session": 1, "bolli.v1.quality": "1080"}"#).unwrap();
        let s = Store::open(&path);
        assert_eq!(s.keys(), ["quality"]);
        s.save("theme", &"bolli");
        let raw: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["bolli.v0.session"], 1);
    }

    #[test]
    fn remove_forgets_a_key() {
        let dir = tempdir("remove");
        let path = dir.join("store.json");
        let s = Store::open(&path);
        s.save("session", &"x");
        s.remove("session");
        assert_eq!(Store::open(&path).load::<String>("session"), None);
    }

    #[test]
    fn atomic_write_leaves_no_temp_file_and_creates_the_directory() {
        let dir = tempdir("atomic");
        let path = dir.join("deep/er/store.json");
        let s = Store::open(&path);
        s.save("a", &1);
        assert!(path.exists());
        assert!(!dir.join("deep/er/store.json.tmp").exists());
        assert!(s.last_write_error().is_none());
    }

    #[test]
    fn a_failed_write_never_panics_and_keeps_memory() {
        let dir = tempdir("fail");
        // The parent "directory" is a file: the write must fail quietly
        fs::write(dir.join("file"), b"x").unwrap();
        let s = Store::open(dir.join("file/store.json"));
        s.save("a", &1);
        assert_eq!(s.load::<i32>("a"), Some(1));
        assert!(s.last_write_error().is_some());
    }

    #[test]
    fn data_dir_picks_the_first_writable_candidate() {
        let dir = tempdir("dirs");
        fs::write(dir.join("file"), b"x").unwrap();
        let bad = dir.join("file/sub");
        let good = dir.join("good");
        assert_eq!(pick_data_dir(&[bad.clone(), good.clone()]), good);
        assert!(good.is_dir());
        // None works: the last candidate
        assert_eq!(pick_data_dir(&[bad.clone()]), bad);
    }

    #[test]
    fn many_threads_saving_keep_a_valid_file() {
        let dir = tempdir("threads");
        let path = dir.join("store.json");
        let s = Arc::new(Store::open(&path));
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let s = s.clone();
                std::thread::spawn(move || {
                    for i in 0..20 {
                        s.save(&format!("k{t}"), &i);
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let again = Store::open(&path);
        assert_eq!(again.keys().len(), 8);
        assert_eq!(again.load::<i32>("k3"), Some(19));
    }
}
