//! Updates from this project's GitHub releases. Sill looks when it starts and twice a day. A newer
//! release's file is downloaded and checked against the SHA-256 GitHub publishes for it (a file
//! that doesn't match is thrown away), then offered in a small window, only while no device is
//! connected. "Update now" puts it in place and starts Sill again: a single SillHost.exe swaps
//! itself; an installed copy runs the new installer, which asks Windows' permission as installing
//! always does. `--no-update-check` turns all of it off.

use crate::server::Hub;
use std::sync::Arc;
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg_attr(not(windows), allow(dead_code))]
const FEED: &str = "https://api.github.com/repos/TanookiStudios/sill-windows/releases/latest";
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

/// GitHub's "latest release" answer. Only assets with a SHA-256 count, and (`allow_any_url` aside,
/// for the tests' local files) only ones under this project's own release downloads.
pub fn parse(json: &[u8], allow_any_url: bool) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    if v["draft"] == true || v["prerelease"] == true {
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
    Some(Release { tag, version, summary, assets })
}

/// The file this copy updates with: the installer when Sill was installed, else the program itself.
pub fn wanted_asset(installed: bool) -> &'static str {
    if installed { "SillSetup.exe" } else { "SillHost.exe" }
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

fn test_feed() -> Option<String> {
    std::env::var("SILL_TEST_UPDATE_FEED").ok()
}

/// Looks now, then every 12 hours.
pub fn start(hub: Arc<Hub>, args: Vec<String>) {
    std::thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(if test_feed().is_some() { 3 } else { 30 }));
            let mut declined: Option<String> = None;
            loop {
                if let Err(e) = platform::check(&hub, &args, &mut declined) {
                    crate::say!("Couldn't look for updates: {e}.");
                }
                std::thread::sleep(Duration::from_secs(12 * 60 * 60));
            }
        })
        .expect("update thread");
}

#[cfg(windows)]
mod platform {
    use super::*;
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

    /// Installed by SillSetup.exe: its uninstaller sits beside the program.
    fn installed() -> bool {
        std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("unins000.exe").exists())).unwrap_or(false)
    }

    pub fn check(hub: &Hub, args: &[String], declined: &mut Option<String>) -> Result<(), String> {
        let dir = std::env::temp_dir().join("SillUpdate");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let feed = match test_feed() {
            Some(f) => f,
            None => format!("{FEED}?t={}", crate::protocol::now() as u64), // never an old cached answer
        };
        let release = parse(&download(&feed, &dir.join("latest.json"))?, test_feed().is_some()).ok_or("GitHub's answer didn't read as a release")?;
        if !newer(&release.version, &version(VERSION).unwrap_or_default()) || declined.as_deref() == Some(release.tag.as_str()) {
            return Ok(());
        }
        let installed = installed();
        let asset = release.assets.iter().find(|a| a.name == wanted_asset(installed)).ok_or("the release has no checked file for this copy")?;
        let file = dir.join(format!("{}-{}", release.tag, asset.name));
        let bytes = download(&asset.url, &file)?;
        if ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref() != asset.sha256 {
            let _ = std::fs::remove_file(&file);
            return Err(format!("the download of {} didn't match GitHub's SHA-256, so it was thrown away", release.tag));
        }
        crate::say!("Sill for Windows {} is out and downloaded. It's offered once no device is connected.", release.tag.trim_start_matches('v'));
        while hub.client_count() > 0 {
            std::thread::sleep(Duration::from_secs(10));
        }
        let v = release.tag.trim_start_matches('v');
        let mut paragraphs = vec![if release.summary.is_empty() { format!("You have {VERSION}.") } else { release.summary.clone() }];
        paragraphs.push(if installed {
            "Updating takes a few seconds, and Sill starts again by itself. Windows will ask for permission first, because Sill is installed for everyone on this PC.".into()
        } else {
            "Updating takes a few seconds, and Sill starts again by itself. Your paired devices stay paired.".into()
        });
        let choice = if std::env::var("SILL_TEST_UPDATE_ANSWER").as_deref() == Ok("now") {
            Some(0)
        } else {
            show(Notice {
                title: "Sill for Windows update".into(),
                heading: Some(format!("Sill for Windows {v} is ready")),
                paragraphs,
                signature: false,
                footer: Some(format!("You have {VERSION}. The download was checked against GitHub’s fingerprint for it.")),
                buttons: vec!["Update now".into(), "Later".into()],
            })
        };
        if choice != Some(0) {
            crate::say!("Update to {v} skipped for now. It's offered again next time Sill starts.");
            *declined = Some(release.tag.clone());
            return Ok(());
        }
        if installed {
            let params = HSTRING::from(format!("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /FROM={VERSION}"));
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
            if let Err(e) = std::fs::copy(&file, &exe) {
                let _ = std::fs::rename(&old, &exe);
                return Err(format!("couldn't put the new copy in place ({e})"));
            }
            std::process::Command::new(&exe).args(restart_args(args)).spawn().map_err(|e| {
                let _ = std::fs::rename(&old, &exe);
                format!("the new copy didn't start ({e})")
            })?;
            crate::say!("Updated to {v}. The new copy is starting.");
        }
        std::thread::sleep(Duration::from_millis(300));
        std::process::exit(0);
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub fn check(_: &Hub, _: &[String], _: &mut Option<String>) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0a57acfbb64eb35e26fafce55f3d0c016d79af1379f2751e956f812f3863eec2";

    fn feed(tag: &str, url: &str, digest: &str) -> String {
        serde_json::json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "body": "Sill for Windows 0.9.0 adds **menus**.\n\nMore words.",
            "assets": [{"name": "SillHost.exe", "browser_download_url": url, "digest": digest}]
        })
        .to_string()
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
        let ours = format!("{DOWNLOADS}v0.9.0/SillHost.exe");
        let r = parse(feed("v0.9.0", &ours, &format!("sha256:{SHA}")).as_bytes(), false).unwrap();
        assert_eq!((r.version.clone(), r.assets.len()), (vec![0, 9, 0], 1));
        assert_eq!(r.summary, "Sill for Windows 0.9.0 adds menus.");
        assert_eq!(r.assets[0].sha256[0], 0x0a);
        // Another project's file, a file from another tag, or one with no fingerprint is never offered.
        for url in ["https://example.com/SillHost.exe", "https://github.com/someone/else/releases/download/v0.9.0/SillHost.exe", &format!("{DOWNLOADS}v0.8.0/SillHost.exe")] {
            assert!(parse(feed("v0.9.0", url, &format!("sha256:{SHA}")).as_bytes(), false).unwrap().assets.is_empty(), "{url}");
        }
        assert!(parse(feed("v0.9.0", &ours, "").as_bytes(), false).unwrap().assets.is_empty(), "no digest");
        assert!(parse(feed("v0.9.0", &ours, "sha1:abc").as_bytes(), false).unwrap().assets.is_empty(), "not SHA-256");
        assert!(parse(feed("nightly", &ours, &format!("sha256:{SHA}")).as_bytes(), false).is_none(), "not a version");
        let pre = feed("v0.9.0", &ours, &format!("sha256:{SHA}")).replace("\"prerelease\":false", "\"prerelease\":true");
        assert!(parse(pre.as_bytes(), false).is_none(), "a prerelease is never offered");
    }

    #[test]
    fn restart_keeps_options() {
        let a: Vec<String> = ["--port", "7000", "--updated-from", "0.0.9", "--name", "PC"].map(String::from).to_vec();
        assert_eq!(restart_args(&a), ["--port", "7000", "--name", "PC", "--updated-from", VERSION]);
        assert_eq!(wanted_asset(true), "SillSetup.exe");
    }
}
