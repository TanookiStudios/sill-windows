//! Maddie's note, and now and then an ask for support. The note opens from the Start menu (and
//! `SillHost --about`). The ask is the same note with two more buttons: it comes after Sill has
//! been used a few times, only when Sill starts (never in the middle of a session, where it would
//! show on the iPad), and not again for a long while after any answer.

use serde::{Deserialize, Serialize};

pub const SUPPORT_URL: &str = "https://tanookistudios.com/support";
/// Sessions before the first ask.
const FIRST_ASK: u32 = 5;
const DAY: u64 = 24 * 60 * 60;

pub fn note() -> Vec<String> {
    [
        "I’m Maddie, an autistic developer who cares, maybe a little too much, about getting the small things right.",
        "I’m a big believer in privacy. Sill for Windows connects your iPad or iPhone straight to your PC, encrypted. No account with me, no server in between, no ads and no tracking.",
        "Sill for Windows is free, and I want it to stay that way. Your support is what lets me keep making free privacy apps like this one. If Sill for Windows suits you, the rest might too — they’re at madilynthomas.com.",
        "So, from me to you: thank you. You’re not just using an app — you’re making this whole way of living possible.",
    ]
    .map(String::from)
    .to_vec()
}

/// What's remembered between runs, in the Sill folder.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    /// Times a device has connected.
    #[serde(default)]
    pub sessions: u32,
    /// Not before this time (seconds since 1970).
    #[serde(default)]
    pub ask_after: u64,
    #[serde(default)]
    pub never_ask: bool,
}

/// How someone answered the ask.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    Support,
    Later,
    Never,
}

impl Prefs {
    pub fn ask_due(&self, now: u64) -> bool {
        !self.never_ask && self.sessions >= FIRST_ASK && now >= self.ask_after
    }

    pub fn answered(&mut self, a: Answer, now: u64) {
        match a {
            // Thanked, and left alone for a year.
            Answer::Support => self.ask_after = now + 365 * DAY,
            // Closing the window counts as later too.
            Answer::Later => self.ask_after = now + 60 * DAY,
            Answer::Never => self.never_ask = true,
        }
    }
}

fn path() -> std::path::PathBuf {
    crate::identity::home().join("prefs.json")
}

fn load() -> Prefs {
    std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(p: &Prefs) {
    let _ = std::fs::create_dir_all(crate::identity::home());
    let _ = std::fs::write(path(), serde_json::to_vec_pretty(p).unwrap_or_default());
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A device connected.
pub fn note_session() {
    let mut p = load();
    p.sessions = p.sessions.saturating_add(1);
    save(&p);
}

/// Opens a web page in the default browser.
pub fn open(url: &str) {
    #[cfg(windows)]
    unsafe {
        use windows::core::{w, HSTRING, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
    #[cfg(not(windows))]
    crate::say!("(test) open {url}");
}

/// The note on its own, from the Start menu.
pub fn show_note() {
    let choice = crate::notice::show(crate::notice::Notice {
        title: "About Maddie".into(),
        heading: None,
        paragraphs: note(),
        signature: true,
        footer: Some("© 2026 Maddie".into()),
        buttons: vec!["Support my work".into(), "Close".into()],
    });
    if choice == Some(0) {
        open(SUPPORT_URL);
    }
}

/// At startup: the ask, when it's due. Runs on its own thread, so nothing waits on it.
pub fn ask_if_due() {
    if !load().ask_due(now()) {
        return;
    }
    std::thread::spawn(|| {
        let choice = crate::notice::show(crate::notice::Notice {
            title: "A note from Maddie".into(),
            heading: Some("Enjoying Sill for Windows?".into()),
            paragraphs: note(),
            signature: true,
            footer: None,
            buttons: vec!["Support my work".into(), "Maybe later".into(), "Don’t ask again".into()],
        });
        let answer = match choice {
            Some(0) => Answer::Support,
            Some(2) => Answer::Never,
            _ => Answer::Later,
        };
        if answer == Answer::Support {
            open(SUPPORT_URL);
        }
        let mut p = load();
        p.answered(answer, now());
        save(&p);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ask_comes_after_five_sessions_then_waits() {
        let mut p = Prefs::default();
        let t = 1_800_000_000;
        assert!(!p.ask_due(t), "not on the first run");
        p.sessions = 4;
        assert!(!p.ask_due(t));
        p.sessions = 5;
        assert!(p.ask_due(t), "after five sessions");
        p.answered(Answer::Later, t);
        assert!(!p.ask_due(t + 59 * DAY) && p.ask_due(t + 60 * DAY), "later is 60 days");
        p.answered(Answer::Support, t);
        assert!(!p.ask_due(t + 364 * DAY) && p.ask_due(t + 365 * DAY), "a supporter is left alone a year");
        p.answered(Answer::Never, t);
        assert!(!p.ask_due(t + 10_000 * DAY), "never means never");
        let old: Prefs = serde_json::from_str("{}").unwrap();
        assert_eq!(old, Prefs::default(), "a missing file or field reads as new");
    }

    #[test]
    fn the_note_keeps_maddies_closing() {
        let n = note();
        assert_eq!(n.len(), 4);
        assert!(n[3].starts_with("So, from me to you: thank you."));
        assert!(!n.iter().any(|p| p.contains("on my own")), "never \"on my own\"");
    }
}
