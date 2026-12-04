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

/// The keys a [`SecretStore`] holds once the host has set one (`Store::use_secrets`): DR's login tokens
pub const SECRET_KEYS: &[&str] = &[keys::SESSION];

/// Where the login's tokens live instead of the file when the host has something better: the desktop app's OS
/// keychain (macOS Keychain, Secret Service). The TV app sets none, so everything stays in `store.json`.
/// Values are the JSON text the file would hold.
pub trait SecretStore: Send + Sync {
    /// For the log ("macOS Keychain")
    fn name(&self) -> String;
    /// Ok(None): nothing saved under `key`. Err: the store cannot be used (none on this system, locked, refused)
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    /// Ok when there was nothing to delete
    fn delete(&self, key: &str) -> Result<(), String>;
}

struct Secrets {
    store: Arc<dyn SecretStore>,
    /// What the secret store holds, read once (a keychain lookup per `load` would be slow, and could prompt)
    values: BTreeMap<String, Value>,
}

pub struct Store {
    /// None: in memory only (tests, or no writable directory)
    path: Option<PathBuf>,
    map: Mutex<BTreeMap<String, Value>>,
    write_error: Mutex<Option<String>>,
    /// Set by `use_secrets`: SECRET_KEYS live there, not in the file. Never locked while `map` is held.
    secrets: Mutex<Option<Secrets>>,
}

fn is_secret(key: &str) -> bool {
    SECRET_KEYS.contains(&key)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Store {
    /// A store that lives in memory only
    pub fn in_memory() -> Store {
        Store { path: None, map: Mutex::new(BTreeMap::new()), write_error: Mutex::new(None), secrets: Mutex::new(None) }
    }

    /// Opens (and reads) the store file; never fails
    pub fn open(path: impl Into<PathBuf>) -> Store {
        let path = path.into();
        let map = read_file(&path);
        Store { path: Some(path), map: Mutex::new(map), write_error: Mutex::new(None), secrets: Mutex::new(None) }
    }

    /// Keeps SECRET_KEYS (the login) in `secrets` from now on instead of the file. A login still in the file is
    /// moved there once (written, read back, then taken out of the file). Err when the secret store cannot be
    /// used: nothing changes and the login stays in the file (the caller logs it).
    pub fn use_secrets(&self, secrets: Arc<dyn SecretStore>) -> Result<(), String> {
        let name = secrets.name();
        let mut values = BTreeMap::new();
        for &key in SECRET_KEYS {
            let held = secrets.get(key).map_err(|e| format!("{name}: {e}"))?;
            let full = format!("{PREFIX}{key}");
            let in_file = lock(&self.map).get(&full).filter(|v| !v.is_null()).cloned();
            if let Some(value) = in_file {
                // Only a failed write to the secret store leaves one in the file, so the file's copy is the newer
                let text = serde_json::to_string(&value).map_err(|e| e.to_string())?;
                secrets.set(key, &text).map_err(|e| format!("{name}: {e}"))?;
                if secrets.get(key).map_err(|e| format!("{name}: {e}"))?.as_deref() != Some(text.as_str()) {
                    return Err(format!("{name}: '{key}' read back differs from what was written"));
                }
                let mut map = lock(&self.map);
                map.remove(&full);
                self.write(&map);
                drop(map);
                crate::log(&format!("store: '{key}' moved from the file to {name}"));
                values.insert(key.to_string(), value);
            } else if let Some(text) = held {
                match serde_json::from_str::<Value>(&text) {
                    Ok(v) => {
                        values.insert(key.to_string(), v);
                    }
                    Err(e) => crate::log(&format!("store: '{key}' in {name} is not JSON ({e}), ignored")),
                }
            }
        }
        *lock(&self.secrets) = Some(Secrets { store: secrets, values });
        Ok(())
    }

    /// The secret store's name once `use_secrets` succeeded
    pub fn secrets_name(&self) -> Option<String> {
        lock(&self.secrets).as_ref().map(|s| s.store.name())
    }

    /// What the secret store holds for a secret key (None: not a secret key, or no secret store)
    fn secret_value(&self, key: &str) -> Option<Option<Value>> {
        if !is_secret(key) {
            return None;
        }
        lock(&self.secrets).as_ref().map(|s| s.values.get(key).cloned())
    }

    /// store.ts `load`: None for a missing key, a stored null, or a value that is not a T
    pub fn load<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = match self.secret_value(key) {
            Some(v) => v?,
            None => lock(&self.map).get(&format!("{PREFIX}{key}")).cloned()?,
        };
        serde_json::from_value(value).ok()
    }

    pub fn load_value(&self, key: &str) -> Option<Value> {
        let value = match self.secret_value(key) {
            Some(v) => v,
            None => lock(&self.map).get(&format!("{PREFIX}{key}")).cloned(),
        };
        value.filter(|v| !v.is_null())
    }

    /// store.ts `save`: kept in memory and written to the file at once (a secret key with a secret store: written
    /// there, and to the file only when that fails)
    pub fn save<T: Serialize>(&self, key: &str, value: &T) {
        let Ok(value) = serde_json::to_value(value) else { return };
        if is_secret(key) {
            let mut guard = lock(&self.secrets);
            if let Some(s) = guard.as_mut() {
                s.values.insert(key.to_string(), value.clone());
                let text = serde_json::to_string(&value).unwrap_or_default();
                match s.store.set(key, &text) {
                    Ok(()) => {
                        drop(guard);
                        // No copy left behind in the file
                        let mut map = lock(&self.map);
                        if map.remove(&format!("{PREFIX}{key}")).is_some() {
                            self.write(&map);
                        }
                        return;
                    }
                    Err(e) => crate::log(&format!("store: cannot write '{key}' to {} ({e}), kept in the file", s.store.name())),
                }
            }
        }
        let mut map = lock(&self.map);
        map.insert(format!("{PREFIX}{key}"), value);
        self.write(&map);
    }

    /// Forgets a key (store.ts has none; `save(key, null)` there)
    pub fn remove(&self, key: &str) {
        if is_secret(key) {
            let mut guard = lock(&self.secrets);
            if let Some(s) = guard.as_mut() {
                s.values.remove(key);
                if let Err(e) = s.store.delete(key) {
                    crate::log(&format!("store: cannot delete '{key}' from {} ({e})", s.store.name()));
                }
            }
        }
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
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// A fresh empty directory under the scratch temp dir
    pub fn tempdir(name: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("bolli-test-{}-{}-{name}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A secret store in memory (a stand-in for the OS keychain) that can be told to fail
    #[derive(Default)]
    pub struct MemorySecrets {
        pub values: Mutex<BTreeMap<String, String>>,
        /// Every call fails (no keychain on this system)
        pub unavailable: AtomicBool,
        /// Writes fail (a locked or full keychain)
        pub refuse_writes: AtomicBool,
        /// Writes succeed but keep something else (a read-back check must catch it)
        pub garble_writes: AtomicBool,
    }

    impl MemorySecrets {
        pub fn value(&self, key: &str) -> Option<String> {
            self.values.lock().unwrap().get(key).cloned()
        }

        fn check(&self) -> Result<(), String> {
            if self.unavailable.load(Ordering::SeqCst) { Err("no keychain".into()) } else { Ok(()) }
        }
    }

    impl super::SecretStore for MemorySecrets {
        fn name(&self) -> String {
            "test keychain".into()
        }

        fn get(&self, key: &str) -> Result<Option<String>, String> {
            self.check()?;
            Ok(self.value(key))
        }

        fn set(&self, key: &str, value: &str) -> Result<(), String> {
            self.check()?;
            if self.refuse_writes.load(Ordering::SeqCst) {
                return Err("write refused".into());
            }
            let value = if self.garble_writes.load(Ordering::SeqCst) { "garbled".to_string() } else { value.to_string() };
            self.values.lock().unwrap().insert(key.into(), value);
            Ok(())
        }

        fn delete(&self, key: &str) -> Result<(), String> {
            self.check()?;
            self.values.lock().unwrap().remove(key);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::{MemorySecrets, tempdir};
    use super::*;
    use std::sync::atomic::Ordering;

    fn raw_file(path: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    fn session(refresh: &str) -> Value {
        serde_json::json!({"refreshToken": refresh, "account": null, "profile": null, "profileId": "p", "name": "N"})
    }

    #[test]
    fn without_a_secret_store_the_login_stays_in_the_file() {
        let dir = tempdir("secrets-none");
        let path = dir.join("store.json");
        let s = Store::open(&path);
        s.save(keys::SESSION, &session("r"));
        assert_eq!(raw_file(&path)["bolli.v1.session"]["refreshToken"], "r");
        assert_eq!(s.secrets_name(), None);
    }

    #[test]
    fn a_login_in_the_file_moves_to_the_secret_store_once() {
        let dir = tempdir("secrets-move");
        let path = dir.join("store.json");
        Store::open(&path).save(keys::SESSION, &session("old-file"));
        Store::open(&path).save(keys::QUALITY, &"720");
        let secrets = Arc::new(MemorySecrets::default());
        let s = Store::open(&path);
        s.use_secrets(secrets.clone()).unwrap();
        assert_eq!(s.secrets_name().as_deref(), Some("test keychain"));
        // In the secret store as the file had it, out of the file; the other keys stay in the file
        assert_eq!(serde_json::from_str::<Value>(&secrets.value(keys::SESSION).unwrap()).unwrap(), session("old-file"));
        let raw = raw_file(&path);
        assert!(raw.get("bolli.v1.session").is_none(), "{raw}");
        assert_eq!(raw["bolli.v1.quality"], "720");
        assert_eq!(s.load_value(keys::SESSION), Some(session("old-file")));
        assert_eq!(s.load::<String>(keys::QUALITY).as_deref(), Some("720"));
        // The next start reads it from the secret store (nothing left to move)
        let again = Store::open(&path);
        assert_eq!(again.load_value(keys::SESSION), None);
        again.use_secrets(secrets.clone()).unwrap();
        assert_eq!(again.load_value(keys::SESSION), Some(session("old-file")));
    }

    #[test]
    fn with_a_secret_store_saves_and_removes_never_touch_the_file() {
        let dir = tempdir("secrets-save");
        let path = dir.join("store.json");
        let secrets = Arc::new(MemorySecrets::default());
        let s = Store::open(&path);
        s.use_secrets(secrets.clone()).unwrap();
        s.save(keys::SESSION, &session("new"));
        s.save(keys::THEME, &"bolli");
        assert!(raw_file(&path).get("bolli.v1.session").is_none());
        assert_eq!(serde_json::from_str::<Value>(&secrets.value(keys::SESSION).unwrap()).unwrap(), session("new"));
        assert_eq!(s.load_value(keys::SESSION), Some(session("new")));
        s.remove(keys::SESSION);
        assert_eq!(secrets.value(keys::SESSION), None);
        assert_eq!(s.load_value(keys::SESSION), None);
        assert!(raw_file(&path).get("bolli.v1.session").is_none());
    }

    #[test]
    fn no_secret_store_on_the_system_keeps_the_file() {
        let dir = tempdir("secrets-unavailable");
        let path = dir.join("store.json");
        Store::open(&path).save(keys::SESSION, &session("r"));
        let secrets = Arc::new(MemorySecrets::default());
        secrets.unavailable.store(true, Ordering::SeqCst);
        let s = Store::open(&path);
        assert!(s.use_secrets(secrets.clone()).unwrap_err().contains("no keychain"));
        assert_eq!(s.secrets_name(), None);
        assert_eq!(s.load_value(keys::SESSION), Some(session("r")));
        s.save(keys::SESSION, &session("r2"));
        assert_eq!(raw_file(&path)["bolli.v1.session"]["refreshToken"], "r2");
    }

    #[test]
    fn a_failed_move_leaves_the_login_in_the_file() {
        for (refuse, garble) in [(true, false), (false, true)] {
            let dir = tempdir("secrets-failed-move");
            let path = dir.join("store.json");
            Store::open(&path).save(keys::SESSION, &session("r"));
            let secrets = Arc::new(MemorySecrets::default());
            secrets.refuse_writes.store(refuse, Ordering::SeqCst);
            secrets.garble_writes.store(garble, Ordering::SeqCst);
            let s = Store::open(&path);
            assert!(s.use_secrets(secrets.clone()).is_err());
            assert_eq!(raw_file(&path)["bolli.v1.session"]["refreshToken"], "r");
            assert_eq!(s.load_value(keys::SESSION), Some(session("r")));
        }
    }

    #[test]
    fn a_failed_secret_write_falls_back_to_the_file_and_moves_at_the_next_start() {
        let dir = tempdir("secrets-fallback");
        let path = dir.join("store.json");
        let secrets = Arc::new(MemorySecrets::default());
        let s = Store::open(&path);
        s.use_secrets(secrets.clone()).unwrap();
        s.save(keys::SESSION, &session("first"));
        secrets.refuse_writes.store(true, Ordering::SeqCst);
        s.save(keys::SESSION, &session("renewed"));
        // Kept: in memory and in the file (the secret store still has the older one)
        assert_eq!(s.load_value(keys::SESSION), Some(session("renewed")));
        assert_eq!(raw_file(&path)["bolli.v1.session"]["refreshToken"], "renewed");
        // Next start: the file's newer copy wins and moves
        secrets.refuse_writes.store(false, Ordering::SeqCst);
        let again = Store::open(&path);
        again.use_secrets(secrets.clone()).unwrap();
        assert_eq!(again.load_value(keys::SESSION), Some(session("renewed")));
        assert_eq!(serde_json::from_str::<Value>(&secrets.value(keys::SESSION).unwrap()).unwrap(), session("renewed"));
        assert!(raw_file(&path).get("bolli.v1.session").is_none());
    }

    #[test]
    fn a_secret_that_is_not_json_is_no_login() {
        let secrets = Arc::new(MemorySecrets::default());
        secrets.values.lock().unwrap().insert(keys::SESSION.into(), "{broken".into());
        let s = Store::in_memory();
        s.use_secrets(secrets).unwrap();
        assert_eq!(s.load_value(keys::SESSION), None);
    }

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
