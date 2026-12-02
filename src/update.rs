//! Updates from this project's GitHub releases. Sill looks when it starts and twice a day (and when
//! asked, from its menu). A newer release's file is downloaded and checked against the SHA-256
//! GitHub publishes for it (a file that doesn't match is thrown away), then offered in a small
//! window, only while no device is connected, or installed without asking when the person turned
//! on "Update automatically". "Update now" puts it in place and starts Sill again: a single
//! SillHost.exe swaps itself; an installed copy runs the new installer. Test versions (GitHub
//! prereleases) are only for people who turned on "Get test versions". "Go back to the last
//! version" installs the newest one older than this, the same way, and that version isn't offered
//! again. `--no-update-check` turns all of it off.

use crate::server::Hub;
use std::sync::Arc;
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// What changed in this version, shown once after an update.
pub const NOTES: &str = include_str!("../RELEASE-NOTES.md");
#[cfg_attr(not(windows), allow(dead_code))]
const FEED: &str = "https://api.github.com/repos/TanookiStudios/sill-windows/releases?per_page=30";
#[cfg_attr(not(windows), allow(dead_code))]
const DOWNLOADS: &str = "https://github.com/TanookiStudios/sill-windows/releases/download/";

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub tag: String,
    pub version: Vec<u32>,
    pub prerelease: bool,
    /// The notes' first paragraph, plain.
    pub summary: String,
    pub assets: Vec<Asset>,
}

/// "v0.1.2" or "0.1.2" to [0, 1, 2]: two to four numbers, nothing else.
pub fn version(text: &str) -> Option<Vec<u32>> {
    let parts: Vec<u32> = text.strip_prefix('v').unwrap_or(text).split('.').map(|p| p.parse().ok().filter(|_| !p.is_empty() && p.len() <= 6)).collect::<Option<_>>()?;
    (2..=4).contains(&parts.len()).then_some(parts)
}

pub fn newer(release: &[u32], current: &[u32]) -> bool {
    let n = release.len().max(current.len());
    let get = |v: &[u32], i: usize| v.get(i).copied().unwrap_or(0);
    (0..n).map(|i| (get(release, i), get(current, i))).find(|(a, b)| a != b).is_some_and(|(a, b)| a > b)
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    if s.len() != 64 {
        return None;
    }
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn release(v: &serde_json::Value, allow_any_url: bool) -> Option<Release> {
    if v["draft"] == true {
        return None;
    }
    let tag = v["tag_name"].as_str()?.to_string();
    let version = version(&tag)?;
    let summary = v["body"].as_str().unwrap_or("").split("\n\n").next().unwrap_or("").replace("**", "").replace('`', "").trim().chars().take(400).collect();
    let assets = v["assets"]
        .as_array()?
        .iter()
        .filter_map(|a| {
            let name = a["name"].as_str()?.to_string();
            let url = a["browser_download_url"].as_str()?.to_string();
            let sha256 = unhex32(a["digest"].as_str()?.strip_prefix("sha256:")?)?;
            let ours = url == format!("{DOWNLOADS}{tag}/{name}");
            (ours || allow_any_url).then_some(Asset { name, url, sha256 })
        })
        .collect();
    Some(Release { tag, version, prerelease: v["prerelease"] == true, summary, assets })
}

/// GitHub's list of releases (or one release, as the tests' local feed gives it). Only assets with
/// a SHA-256 count, and (`allow_any_url` aside, for the tests' local files) only ones under this
/// project's own release downloads.
pub fn parse(json: &[u8], allow_any_url: bool) -> Vec<Release> {
    match serde_json::from_slice::<serde_json::Value>(json) {
        Ok(serde_json::Value::Array(list)) => list.iter().filter_map(|v| release(v, allow_any_url)).collect(),
        Ok(v) => release(&v, allow_any_url).into_iter().collect(),
        Err(_) => vec![],
    }
}

fn allowed<'a>(list: &'a [Release], beta: bool) -> impl Iterator<Item = &'a Release> {
    list.iter().filter(move |r| beta || !r.prerelease)
}

/// The newest release after `current` (not `skip`, nor older than it), if any.
pub fn pick_newer<'a>(list: &'a [Release], current: &[u32], beta: bool, skip: Option<&[u32]>) -> Option<&'a Release> {
    allowed(list, beta)
        .filter(|r| newer(&r.version, current) && skip.is_none_or(|s| newer(&r.version, s)))
        .max_by(|a, b| if newer(&a.version, &b.version) { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less })
}

/// The newest release before `current`: where "go back" goes.
pub fn pick_previous<'a>(list: &'a [Release], current: &[u32], beta: bool) -> Option<&'a Release> {
    allowed(list, beta)
        .filter(|r| newer(current, &r.version))
        .max_by(|a, b| if newer(&a.version, &b.version) { std::cmp::Ordering::Greater } else { std::cmp::Ordering::Less })
}

/// The file this copy updates with: the installer when Sill was installed, else the program itself,
/// for this computer's kind of processor.
pub fn wanted_asset(installed: bool) -> &'static str {
    match (installed, cfg!(target_arch = "aarch64")) {
        (true, false) => "SillSetup.exe",
        (false, false) => "SillHost.exe",
        (true, true) => "SillSetup-arm64.exe",
        (false, true) => "SillHost-arm64.exe",
    }
}

/// The arguments the new copy starts with: these, without an older `--updated-from`, plus this one.
pub fn restart_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--updated-from" {
            it.next();
            continue;
        }
        out.push(a.clone());
    }
    out.extend(["--updated-from".to_string(), VERSION.to_string()]);
    out
}

/// The release notes as paragraphs for the "What's new" window: one per line, markup removed.
pub fn notes_paragraphs(notes: &str) -> Vec<String> {
    notes
        .lines()
        .map(|l| l.trim().trim_start_matches("- ").replace("**", "").replace('`', ""))
        .filter(|l| !l.is_empty() && !l.starts_with("Setup steps") && !l.starts_with("SillSetup") && !l.starts_with("SillHost"))
        .take(8)
        .collect()
}

fn test_feed() -> Option<String> {
    std::env::var("SILL_TEST_UPDATE_FEED").ok()
}

/// Looks now (after a moment), then every 12 hours.
pub fn start(hub: Arc<Hub>, args: Vec<String>) {
    std::thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(if test_feed().is_some() { 3 } else { 30 }));
            loop {
                if let Err(e) = platform::check(&hub, &args, false) {
                    crate::say!("Couldn't look for updates: {e}.");
                }
                std::thread::sleep(Duration::from_secs(12 * 60 * 60));
            }
        })
        .expect("update thread");
}

/// From the menu: look now, and say what was found.
pub fn check_now(hub: Arc<Hub>, args: Vec<String>) {
    std::thread::spawn(move || {
        let said = match platform::check(&hub, &args, true) {
            Ok(Some(words)) => words,
            Ok(None) => return,
            Err(e) => crate::i18n::t("Sill couldn’t look for updates: {why}.").replace("{why}", &e),
        };
        crate::notice::show(crate::notice::Notice {
            title: crate::i18n::t("Sill for Windows update"),
            heading: None,
            paragraphs: vec![said],
            signature: false,
            footer: None,
            buttons: vec![crate::i18n::t("OK")],
        });
    });
}

/// From the menu: go back to the newest version older than this one.
pub fn go_back(hub: Arc<Hub>, args: Vec<String>) {
    std::thread::spawn(move || {
        if let Err(e) = platform::go_back(&hub, &args) {
            crate::notice::show(crate::notice::Notice {
                title: crate::i18n::t("Sill for Windows update"),
                heading: None,
                paragraphs: vec![crate::i18n::t("Sill couldn’t go back: {why}.").replace("{why}", &e)],
                signature: false,
                footer: None,
                buttons: vec![crate::i18n::t("OK")],
            });
        }
    });
}

/// After an update (`--updated-from`): what's new in this version, once.
pub fn whats_new(from: &str) {
    let (Some(old), Some(now)) = (version(from), version(VERSION)) else { return };
    if !newer(&now, &old) {
        return; // gone back, or the same version again: nothing new to tell
    }
    std::thread::spawn(|| {
        crate::notice::show(crate::notice::Notice {
            title: crate::i18n::t("What's new"),
            heading: Some(crate::i18n::t("What's new in Sill for Windows {v}").replace("{v}", VERSION)),
            paragraphs: notes_paragraphs(NOTES),
            signature: false,
            footer: None,
            buttons: vec![crate::i18n::t("OK")],
        });
    });
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::i18n::t;
    use crate::notice::{show, Notice};
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn download(url: &str, to: &std::path::Path) -> Result<Vec<u8>, String> {
        let _ = std::fs::remove_file(to);
        unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(to.as_os_str()), 0, None) }.map_err(|e| format!("the download failed ({e})"))?;
        std::fs::read(to).map_err(|e| e.to_string())
    }

    fn dir() -> Result<std::path::PathBuf, String> {
        let d = std::env::temp_dir().join("SillUpdate");
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        Ok(d)
    }

    fn releases() -> Result<Vec<Release>, String> {
        let feed = match test_feed() {
            Some(f) => f,
            None => format!("{FEED}&t={}", crate::protocol::now() as u64), // never an old cached answer
        };
        let list = parse(&download(&feed, &dir()?.join("releases.json"))?, test_feed().is_some());
        if list.is_empty() {
            return Err("GitHub's answer didn't read as a list of releases".into());
        }
        Ok(list)
    }

    /// Installed by SillSetup.exe: its uninstaller sits beside the program.
    fn installed() -> bool {
        std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("unins000.exe").exists())).unwrap_or(false)
    }

    /// Installed for everyone (in Program Files): installing again asks Windows' permission.
    fn installed_for_everyone() -> bool {
        let exe = std::env::current_exe().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().filter_map(|v| std::env::var(v).ok()).any(|p| exe.starts_with(&p.to_lowercase()))
    }

    /// The release's file for this copy, downloaded and checked.
    fn fetch(r: &Release, installed: bool) -> Result<std::path::PathBuf, String> {
        let asset = r.assets.iter().find(|a| a.name == wanted_asset(installed)).ok_or("the release has no checked file for this copy")?;
        let file = dir()?.join(format!("{}-{}", r.tag, asset.name));
        let bytes = download(&asset.url, &file)?;
        if ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref() != asset.sha256 {
            let _ = std::fs::remove_file(&file);
            return Err(format!("the download of {} didn't match GitHub's SHA-256, so it was thrown away", r.tag));
        }
        Ok(file)
    }

    /// Puts the file in place and starts Sill again. Doesn't return when it worked.
    fn apply(installed: bool, file: &std::path::Path, args: &[String], v: &str) -> Result<(), String> {
        if installed {
            let scope = if installed_for_everyone() { "/ALLUSERS" } else { "/CURRENTUSER" };
            let params = HSTRING::from(format!("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS {scope} /FROM={VERSION}"));
            let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(file.as_os_str()), &params, None, SW_SHOWNORMAL) };
            if r.0 as isize <= 32 {
                return Err("the installer didn't start (Windows' permission may have been declined)".into());
            }
            crate::say!("Installing {v}. Sill starts again by itself when it's done.");
        } else {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let old = exe.with_file_name("SillHost.old.exe");
            let _ = std::fs::remove_file(&old);
            // A running program can be renamed but not overwritten: move it aside, put the new one in its place.
            std::fs::rename(&exe, &old).map_err(|e| format!("couldn't move the running copy aside ({e})"))?;
            if let Err(e) = std::fs::copy(file, &exe) {
                let _ = std::fs::rename(&old, &exe);
                return Err(format!("couldn't put the new copy in place ({e})"));
            }
            std::process::Command::new(&exe).args(restart_args(args)).spawn().map_err(|e| {
                let _ = std::fs::rename(&old, &exe);
                format!("the new copy didn't start ({e})")
            })?;
            crate::say!("Updated to {v}. The new copy is starting.");
        }
        crate::tray::remove_icon();
        std::thread::sleep(Duration::from_millis(300));
        std::process::exit(0);
    }

    /// Ok(None): something was offered or installed; Ok(Some(words)): nothing to do, said for the menu.
    pub fn check(hub: &Hub, args: &[String], asked: bool) -> Result<Option<String>, String> {
        let prefs = crate::prefs::get();
        let list = releases()?;
        let skip = prefs.skip_version.as_deref().and_then(version);
        let Some(r) = pick_newer(&list, &version(VERSION).unwrap_or_default(), prefs.beta, skip.as_deref()) else {
            return Ok(Some(t("You have the newest version of Sill for Windows ({v}).").replace("{v}", VERSION)));
        };
        let installed = installed();
        let file = fetch(r, installed)?;
        let v = r.tag.trim_start_matches('v').to_string();
        crate::say!("Sill for Windows {v} is out and downloaded. It's offered once no device is connected.");
        let quietly = prefs.auto_update && !(installed && installed_for_everyone());
        while hub.client_count() > 0 && !asked {
            std::thread::sleep(Duration::from_secs(10));
        }
        if quietly && !asked {
            crate::say!("Updating to {v} by itself, as set in Sill's settings.");
            return apply(installed, &file, args, &v).map(|_| None);
        }
        let mut paragraphs = vec![if r.summary.is_empty() { t("You have {v}.").replace("{v}", VERSION) } else { r.summary.clone() }];
        if r.prerelease {
            paragraphs.push(t("This is a test version, offered because you turned on test versions."));
        }
        paragraphs.push(if installed && installed_for_everyone() {
            t("Updating takes a few seconds, and Sill starts again by itself. Windows will ask for permission first, because Sill is installed for everyone on this PC.")
        } else {
            t("Updating takes a few seconds, and Sill starts again by itself. Your paired devices stay paired.")
        });
        let choice = if std::env::var("SILL_TEST_UPDATE_ANSWER").as_deref() == Ok("now") {
            Some(0)
        } else {
            show(Notice {
                title: t("Sill for Windows update"),
                heading: Some(t("Sill for Windows {v} is ready").replace("{v}", &v)),
                paragraphs,
                signature: false,
                footer: Some(format!("{} {}", t("You have {v}.").replace("{v}", VERSION), t("The download was checked against GitHub’s fingerprint for it."))),
                buttons: vec![t("Update now"), t("Later")],
            })
        };
        if choice != Some(0) {
            crate::say!("Update to {v} skipped for now. It's offered again at the next look.");
            return Ok(None);
        }
        apply(installed, &file, args, &v).map(|_| None)
    }

    pub fn go_back(_hub: &Hub, args: &[String]) -> Result<(), String> {
        let prefs = crate::prefs::get();
        let list = releases()?;
        let r = pick_previous(&list, &version(VERSION).unwrap_or_default(), prefs.beta).ok_or("there's no older version to go back to")?;
        let v = r.tag.trim_start_matches('v').to_string();
        let choice = show(Notice {
            title: t("Sill for Windows update"),
            heading: Some(t("Go back to version {v}?").replace("{v}", &v)),
            paragraphs: vec![t("Sill goes from {now} back to {v}. It won’t offer {now} again until a newer version comes out.").replace("{now}", VERSION).replace("{v}", &v)],
            signature: false,
            footer: None,
            buttons: vec![t("Go back"), t("Cancel")],
        });
        if choice != Some(0) {
            return Ok(());
        }
        let installed = installed();
        let file = fetch(r, installed)?;
        crate::prefs::update(|p| p.skip_version = Some(format!("v{VERSION}")));
        apply(installed, &file, args, &v)
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub fn check(_: &Hub, _: &[String], _: bool) -> Result<Option<String>, String> {
        Ok(Some("Updates are only for Windows.".into()))
    }
    pub fn go_back(_: &Hub, _: &[String]) -> Result<(), String> {
        Err("updates are only for Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0a57acfbb64eb35e26fafce55f3d0c016d79af1379f2751e956f812f3863eec2";

    fn one(tag: &str, url: &str, digest: &str, pre: bool) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag, "draft": false, "prerelease": pre,
            "body": "Sill for Windows 0.9.0 adds **menus**.\n\nMore words.",
            "assets": [{"name": "SillHost.exe", "browser_download_url": url, "digest": digest}]
        })
    }
    fn ours(tag: &str) -> serde_json::Value {
        one(tag, &format!("{DOWNLOADS}{tag}/SillHost.exe"), &format!("sha256:{SHA}"), false)
    }

    #[test]
    fn versions() {
        assert_eq!(version("v0.1.2"), Some(vec![0, 1, 2]));
        assert_eq!(version("1.0"), Some(vec![1, 0]));
        for bad in ["", "v", "1", "1.2.3.4.5", "1.x", "1..2", "v1.2-beta"] {
            assert_eq!(version(bad), None, "{bad}");
        }
        assert!(newer(&[0, 1, 2], &[0, 1, 1]));
        assert!(newer(&[0, 2], &[0, 1, 9]));
        assert!(newer(&[0, 1, 10], &[0, 1, 9]), "10 is after 9, not before");
        assert!(!newer(&[0, 1, 1], &[0, 1, 1]), "the same version is no update");
        assert!(!newer(&[0, 1], &[0, 1, 0]));
        assert!(!newer(&[0, 1, 0], &[0, 1, 1]), "never a downgrade");
    }

    #[test]
    fn only_this_projects_checked_files() {
        let list = parse(serde_json::json!([ours("v0.9.0")]).to_string().as_bytes(), false);
        assert_eq!((list[0].version.clone(), list[0].assets.len()), (vec![0, 9, 0], 1));
        assert_eq!(list[0].summary, "Sill for Windows 0.9.0 adds menus.");
        // Another project's file, a file from another tag, or one with no fingerprint is never offered.
        for url in ["https://example.com/SillHost.exe", "https://github.com/someone/else/releases/download/v0.9.0/SillHost.exe", &format!("{DOWNLOADS}v0.8.0/SillHost.exe")] {
            assert!(parse(one("v0.9.0", url, &format!("sha256:{SHA}"), false).to_string().as_bytes(), false)[0].assets.is_empty(), "{url}");
        }
        let url = format!("{DOWNLOADS}v0.9.0/SillHost.exe");
        assert!(parse(one("v0.9.0", &url, "", false).to_string().as_bytes(), false)[0].assets.is_empty(), "no digest");
        assert!(parse(one("v0.9.0", &url, "sha1:abc", false).to_string().as_bytes(), false)[0].assets.is_empty(), "not SHA-256");
        assert!(parse(one("nightly", &url, &format!("sha256:{SHA}"), false).to_string().as_bytes(), false).is_empty(), "not a version");
        assert!(parse(b"not json", false).is_empty());
    }

    #[test]
    fn channels_skips_and_going_back() {
        let mut beta = ours("v0.3.0");
        beta["prerelease"] = true.into();
        let list = parse(serde_json::json!([ours("v0.1.3"), ours("v0.2.0"), beta, ours("v0.1.2")]).to_string().as_bytes(), false);
        let now = [0, 1, 3];
        let tag = |r: Option<&Release>| r.map(|r| r.tag.clone());
        assert_eq!(tag(pick_newer(&list, &now, false, None)), Some("v0.2.0".into()), "stable: the newest stable");
        assert_eq!(tag(pick_newer(&list, &now, true, None)), Some("v0.3.0".into()), "beta: test versions too");
        assert_eq!(tag(pick_newer(&list, &now, false, Some(&[0, 2, 0]))), None, "the skipped version isn't offered");
        assert_eq!(tag(pick_newer(&list, &now, true, Some(&[0, 2, 0]))), Some("v0.3.0".into()), "a version newer than the skipped one is");
        assert_eq!(tag(pick_previous(&list, &[0, 2, 0], false)), Some("v0.1.3".into()), "go back: the newest older one");
        assert_eq!(tag(pick_previous(&list, &[0, 1, 2], false)), None, "nothing older");
        assert_eq!(tag(pick_newer(&list, &[0, 3, 0], true, None)), None, "up to date");
    }

    #[test]
    fn restart_notes_and_assets() {
        let a: Vec<String> = ["--port", "7000", "--updated-from", "0.0.9", "--name", "PC"].map(String::from).to_vec();
        assert_eq!(restart_args(&a), ["--port", "7000", "--name", "PC", "--updated-from", VERSION]);
        assert_eq!(wanted_asset(true), if cfg!(target_arch = "aarch64") { "SillSetup-arm64.exe" } else { "SillSetup.exe" });
        let p = notes_paragraphs("Sill 1 adds x.\n\n- **Menus:** they work.\n\n- **SillSetup.exe** is the installer.\n\nSetup steps are at x");
        assert_eq!(p, ["Sill 1 adds x.", "Menus: they work."]);
    }
}
