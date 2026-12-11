//! Maddie's note, and now and then an ask for support. The note opens from the Start menu (and
//! `SillHost --about`). The ask is the same note with two more buttons: it comes after Sill has
//! been used a few times, only when Sill starts (never in the middle of a session, where it would
//! show on the iPad), and not again for a long while after any answer.

use crate::prefs::Prefs;

pub const SUPPORT_URL: &str = "https://tanookistudios.com/support";
/// Sessions before the first ask.
const FIRST_ASK: u32 = 5;
const DAY: u64 = 24 * 60 * 60;

/// Under the signature on the About Maddie window.
const THANKS: &str = "Also thanks to Fabian Haecker for all of the bug reports. Without his help, the Windows version of this app would be an absolute, unusable mess.";

pub fn note() -> Vec<String> {
    let t = crate::i18n::t;
    [
        "I already used Sill to reach my Mac from my iPad, and I loved it. My Windows PC had nothing like it, so I asked whether Sill could talk to Windows too. This is the answer.",
        "It’s free and open source, and it’ll stay that way. Your iPad talks straight to your PC, encrypted, with no account and no server in between. Sill itself is Noah Saffer’s work. I built the Windows end.",
        "Here’s the honest bit: nobody pays me to make this. Tips from the people who use my apps are my salary, and they’re what lets me spend my days fixing bugs and building the next thing. If it saves you a few trips to your desk, a tip of any size means a lot.",
        "Special thanks to Fabian Haecker, who tested it on a real PC from the very first version, found the second-monitor, HDR and sideways-screen bugs, and checked every fix.",
        "So, from me to you: thank you for giving it a try.",
    ]
    .map(t)
    .to_vec()
}

/// How someone answered the ask.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    Support,
    Later,
    Never,
}

pub fn ask_due(p: &Prefs, now: u64) -> bool {
    !p.never_ask && p.sessions >= FIRST_ASK && now >= p.ask_after
}

pub fn answered(p: &mut Prefs, a: Answer, now: u64) {
    match a {
        // Thanked, and left alone for a year.
        Answer::Support => p.ask_after = now + 365 * DAY,
        // Closing the window counts as later too.
        Answer::Later => p.ask_after = now + 60 * DAY,
        Answer::Never => p.never_ask = true,
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A device connected.
pub fn note_session() {
    crate::prefs::update(|p| p.sessions = p.sessions.saturating_add(1));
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

/// A value from the registry (HKEY_LOCAL_MACHINE or HKEY_CURRENT_USER), as text.
#[cfg(windows)]
pub fn registry(machine: bool, key: &str, value: &str) -> Option<String> {
    use windows::core::HSTRING;
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut buf = [0u16; 512];
        let mut size = (buf.len() * 2) as u32;
        let root = if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
        RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(value), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size)).ok().ok()?;
        Some(String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
    }
}

/// "Windows 11 24H2 (26100)".
pub fn windows_version() -> String {
    #[cfg(windows)]
    {
        let k = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
        let build: u32 = registry(true, k, "CurrentBuild").and_then(|b| b.parse().ok()).unwrap_or(0);
        let name = registry(true, k, "ProductName").unwrap_or_else(|| "Windows".into());
        // Windows 11 still calls itself Windows 10 here; its builds start at 22000.
        let name = if build >= 22000 { name.replace("Windows 10", "Windows 11") } else { name };
        let release = registry(true, k, "DisplayVersion").unwrap_or_default();
        return format!("{name} {release} ({build})").replace("  ", " ");
    }
    #[allow(unreachable_code)]
    std::env::consts::OS.to_string()
}

/// Percent-encodes text for a web address.
pub fn url_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The bug form for this copy, with what Sill knows filled in.
pub fn bug_form_url() -> String {
    let mut fields = vec![("template", "bug.yml".to_string()), ("sill-windows", crate::update::VERSION.to_string()), ("windows", windows_version())];
    if let Some(g) = crate::video::gpu_name() {
        fields.push(("gpu", g));
    }
    let q: Vec<String> = fields.iter().map(|(k, v)| format!("{k}={}", url_encode(v))).collect();
    format!("https://github.com/TanookiStudios/sill-windows/issues/new?{}", q.join("&"))
}

/// "Send my log": the bug form, filled in, and the log file shown in its folder to drag into it.
pub fn send_log() {
    open(&bug_form_url());
    let shown = crate::log::path().map(|p| {
        #[cfg(windows)]
        let _ = std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn();
        p
    });
    let t = crate::i18n::t;
    let mut words = vec![t("Your browser opened the bug form, with your Sill, Windows and graphics card details filled in. Say what happened.")];
    if shown.is_some() {
        words.push(t("A folder window opened with Sill-log.txt selected. Drag that file into the form's last box. It never contains your pairing code."));
    }
    crate::notice::show(crate::notice::Notice { title: t("Send my log"), heading: None, paragraphs: words, signature: false, footer: None, buttons: vec![t("OK")] });
}

/// The note on its own, from the Start menu.
pub fn show_note() {
    let choice = crate::notice::show(crate::notice::Notice {
        title: crate::i18n::t("About Maddie"),
        heading: None,
        paragraphs: note(),
        signature: true,
        footer: Some(format!("{}\n\n{}", crate::i18n::t(THANKS), crate::i18n::t("© 2026 Maddie"))),
        buttons: vec![crate::i18n::t("Support my work"), crate::i18n::t("Close")],
    });
    if choice == Some(0) {
        open(SUPPORT_URL);
    }
}

/// At startup: the ask, when it's due. Runs on its own thread, so nothing waits on it.
pub fn ask_if_due() {
    if !ask_due(&crate::prefs::get(), now()) {
        return;
    }
    std::thread::spawn(|| {
        let choice = crate::notice::show(crate::notice::Notice {
            title: crate::i18n::t("A note from Maddie"),
            heading: Some(crate::i18n::t("Enjoying Sill for Windows?")),
            paragraphs: note(),
            signature: true,
            footer: None,
            buttons: vec![crate::i18n::t("Support my work"), crate::i18n::t("Maybe later"), crate::i18n::t("Don’t ask again")],
        });
        let answer = match choice {
            Some(0) => Answer::Support,
            Some(2) => Answer::Never,
            _ => Answer::Later,
        };
        if answer == Answer::Support {
            open(SUPPORT_URL);
        }
        crate::prefs::update(|p| answered(p, answer, now()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ask_comes_after_five_sessions_then_waits() {
        let mut p = Prefs::default();
        let t = 1_800_000_000;
        assert!(!ask_due(&p, t), "not on the first run");
        p.sessions = 4;
        assert!(!ask_due(&p, t));
        p.sessions = 5;
        assert!(ask_due(&p, t), "after five sessions");
        answered(&mut p, Answer::Later, t);
        assert!(!ask_due(&p, t + 59 * DAY) && ask_due(&p, t + 60 * DAY), "later is 60 days");
        answered(&mut p, Answer::Support, t);
        assert!(!ask_due(&p, t + 364 * DAY) && ask_due(&p, t + 365 * DAY), "a supporter is left alone a year");
        answered(&mut p, Answer::Never, t);
        assert!(!ask_due(&p, t + 10_000 * DAY), "never means never");
    }

    #[test]
    fn bug_form_addresses() {
        assert_eq!(url_encode("Windows 11 24H2 (26100)"), "Windows%2011%2024H2%20%2826100%29");
        assert!(bug_form_url().starts_with("https://github.com/TanookiStudios/sill-windows/issues/new?template=bug.yml&sill-windows="));
    }

    #[test]
    fn the_note_keeps_maddies_closing() {
        let n = note();
        assert_eq!(n.len(), 5);
        assert!(n[3].starts_with("Special thanks to Fabian Haecker"));
        assert!(n[4].starts_with("So, from me to you: thank you"), "the closing stays last");
        assert!(!n.iter().any(|p| p.contains("on my own")), "never \"on my own\"");
        assert!(n[2].contains("my salary"), "says why tips matter");
        assert!(THANKS.contains("Fabian Haecker"));
    }
}
