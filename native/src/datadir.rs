//! Where the TV app keeps its data (the core takes the directory as an argument, `session::init`).

use std::path::PathBuf;

/// Where the app keeps its data: `JUSTIN_DR_DATA_DIR`, else `$HOME/.local/share/justin-dr-native`, else the temp dir
/// (which on the TV is a tmpfs: tokens would not survive a reboot there).
///
/// TODO(TV): not verified on the TV. The app's own directory (/media/developer/apps/usr/palm/applications/...)
/// is replaced by a reinstall and must not be used. A probe earlier showed the app runs as root with
/// HOME=/home/root, an ext4 partition mounted rw, so `$HOME` should persist; /media/developer
/// (world-writable, ext4, where other native apps keep `<appid>-data` dirs) is the alternative if it does not.
/// Check that a saved login survives an app restart and a TV reboot.
pub fn data_dir() -> PathBuf {
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::var_os("JUSTIN_DR_DATA_DIR").filter(|d| !d.is_empty()) {
        candidates.push(PathBuf::from(dir));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|d| !d.is_empty()) {
        candidates.push(PathBuf::from(home).join(".local/share/justin-dr-native"));
    }
    candidates.push(std::env::temp_dir().join("justin-dr-native"));
    justin_dr_core::api::store::pick_data_dir(&candidates)
}
