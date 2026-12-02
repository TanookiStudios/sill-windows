//! What the person chose in Sill's settings, kept in the Sill folder (`prefs.json`) and read live:
//! a change takes effect at once, with no restart. Every field has a default, so an older file, a
//! newer one, or none at all reads fine.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    // The ask for support (support.rs).
    pub sessions: u32,
    pub ask_after: u64,
    pub never_ask: bool,
    /// Keep the PC awake while a device is connected.
    pub keep_awake: bool,
    /// A notification by the clock when a device connects.
    pub notify_connect: bool,
    /// Draw the PC's own pointer into the picture.
    pub show_pointer: bool,
    /// What taps and the Pencil are on Windows: "mouse", "touch" or "pen".
    pub touch_mode: String,
    /// What the iPad's Command key is on Windows: "ctrl" or "win".
    pub command_key: String,
    /// What Command-Space does: "start", "search" or "none".
    pub command_space: String,
    /// Each trackpad gesture's action, by gesture name (input.rs lists the actions).
    pub gestures: std::collections::BTreeMap<String, String>,
    /// Install updates without asking, while no device is connected.
    pub auto_update: bool,
    /// Offer test versions too.
    pub beta: bool,
    /// A version not to offer again (the one gone back from).
    pub skip_version: Option<String>,
    /// Show the lock screen and Windows' permission prompts on the device (needs the helper service).
    pub lock_screen: bool,
    /// The interface language: "auto", or a code such as "es".
    pub language: String,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            sessions: 0,
            ask_after: 0,
            never_ask: false,
            keep_awake: true,
            notify_connect: true,
            show_pointer: false,
            touch_mode: "mouse".into(),
            command_key: "ctrl".into(),
            command_space: "start".into(),
            gestures: Default::default(),
            auto_update: false,
            beta: false,
            skip_version: None,
            lock_screen: false,
            language: "auto".into(),
        }
    }
}

static CURRENT: Mutex<Option<Prefs>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    crate::identity::home().join("prefs.json")
}

/// The current choices (read from disk the first time).
pub fn get() -> Prefs {
    let mut c = CURRENT.lock().unwrap();
    if c.is_none() {
        *c = Some(std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default());
    }
    c.clone().unwrap()
}

/// Changes and saves them at once (through a temporary file, so a crash never leaves half a file).
pub fn update(f: impl FnOnce(&mut Prefs)) {
    let mut p = get();
    f(&mut p);
    let _ = std::fs::create_dir_all(crate::identity::home());
    let tmp = path().with_extension("json.tmp");
    if std::fs::write(&tmp, serde_json::to_vec_pretty(&p).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, path());
    }
    *CURRENT.lock().unwrap() = Some(p);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_and_partial_files_read_with_defaults() {
        let old: Prefs = serde_json::from_str(r#"{"sessions":5,"ask_after":0,"never_ask":false}"#).unwrap();
        assert_eq!(old.sessions, 5);
        assert!(old.keep_awake && old.notify_connect && !old.auto_update);
        assert_eq!((old.touch_mode.as_str(), old.command_key.as_str()), ("mouse", "ctrl"));
        let newer: Prefs = serde_json::from_str(r#"{"some_future_field":1,"beta":true}"#).unwrap();
        assert!(newer.beta, "unknown fields are skipped");
    }
}
