//! The picture: capture the desktop, encode HEVC, hand each access unit to the hub in the layout
//! VideoToolbox gives the Mac host (HEVCEncoder.swift): parameter sets (VPS, SPS, PPS, raw NALs)
//! with each keyframe, and frames as 4-byte length-prefixed NALs without them.

use crate::server::Hub;
use std::sync::{Arc, Mutex};

#[cfg(windows)]
mod hdr;
pub mod soft;
#[cfg_attr(not(windows), allow(dead_code))]
mod plain;
#[cfg(windows)]
mod windows;

#[cfg_attr(not(windows), allow(dead_code))]
pub struct Settings {
    /// The picture's longer side is scaled down to at most this many pixels (half at Standard).
    pub max_side: u32,
}

/// One Annex B access unit (start codes, as Media Foundation encoders write it) in the Mac's layout.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, PartialEq)]
pub struct AccessUnit {
    /// Length-prefixed NALs (4 bytes, big endian), parameter sets and delimiters left out.
    pub frame: Vec<u8>,
    /// VPS, SPS and PPS in that order, when the unit carried all three.
    pub parameter_sets: Option<Vec<Vec<u8>>>,
    /// An IDR, CRA or BLA picture: a frame a decoder can start from.
    pub is_keyframe: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
/// Splits Annex B on 3- or 4-byte start codes.
pub fn nal_units(data: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (n, &s) in starts.iter().enumerate() {
        let mut end = if n + 1 < starts.len() { starts[n + 1] - 3 } else { data.len() };
        while end > s && data[end - 1] == 0 {
            end -= 1; // the leading zero of a 4-byte start code, or trailing zero bytes
        }
        if end > s {
            out.push(&data[s..end]);
        }
    }
    out
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn access_unit(annex_b: &[u8]) -> AccessUnit {
    let (mut vps, mut sps, mut pps) = (None, None, None);
    let mut frame = Vec::with_capacity(annex_b.len());
    let mut is_keyframe = false;
    for nal in nal_units(annex_b) {
        match (nal[0] >> 1) & 0x3f {
            32 => vps = Some(nal.to_vec()),
            33 => sps = Some(nal.to_vec()),
            34 => pps = Some(nal.to_vec()),
            35 => {} // access unit delimiter
            t => {
                if (16..=21).contains(&t) {
                    is_keyframe = true;
                }
                frame.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                frame.extend_from_slice(nal);
            }
        }
    }
    let parameter_sets = match (vps, sps, pps) {
        (Some(v), Some(s), Some(p)) => Some(vec![v, s, p]),
        _ => None,
    };
    AccessUnit { frame, parameter_sets, is_keyframe }
}

/// Says whether the screen can be captured at all, apart from the encoder, so a failed picture
/// check tells which half failed.
pub fn check_capture() {
    #[cfg(windows)]
    windows::check_capture();
}

/// The picture's quality against the network: when the device falls behind (frames dropped here
/// for a slow link, frames shown well under what was sent, or the picture lagging), the encoder's
/// bitrate goes down step by step, to a quarter at most; when all is well for a while, it climbs
/// back. Pure, so it's tested anywhere; the pipeline applies what it says.
#[derive(Debug, Clone)]
pub struct Adapt {
    /// The share of the chosen bitrate in use: 0.25 to 1.
    pub scale: f64,
    bad: u32,
    good: u32,
    drops: u32,
    shown: Option<(i64, i64)>,
}

impl Default for Adapt {
    fn default() -> Adapt {
        Adapt { scale: 1.0, bad: 0, good: 0, drops: 0, shown: None }
    }
}

impl Adapt {
    /// A frame wasn't sent: the device's link had too many waiting.
    pub fn note_drop(&mut self) {
        self.drops += 1;
    }

    /// What the device said it shows: frames a second, and how far behind the PC.
    pub fn observe(&mut self, fps: i64, age_ms: i64) {
        self.shown = Some((fps, age_ms));
    }

    /// Once a second, with how many frames were sent in that second: the new scale when it changes.
    pub fn tick(&mut self, sent_fps: i64) -> Option<f64> {
        let behind = self.shown.take().is_some_and(|(fps, age)| (sent_fps >= 10 && fps * 4 < sent_fps * 3) || age > 150);
        let struggling = std::mem::take(&mut self.drops) > 0 || behind;
        if struggling {
            self.bad += 1;
            self.good = 0;
        } else {
            self.good += 1;
            self.bad = 0;
        }
        if self.bad >= 2 && self.scale > 0.25 {
            self.bad = 0;
            self.scale = (self.scale * 0.7).max(0.25);
            return Some(self.scale);
        }
        if self.good >= 5 && self.scale < 1.0 {
            self.good = 0;
            self.scale = (self.scale * 1.15).min(1.0);
            return Some(self.scale);
        }
        None
    }
}

/// Runs the picture for a moment (whether or not a device is connected) and says, in plain words,
/// whether frames come out of the encoder: (passed, the words).
pub fn check_picture(hub: &Hub) -> (bool, String) {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};
    let base = hub.keyframes.load(Ordering::SeqCst);
    let wait_for = |count: u64, limit: u64| {
        let end = Instant::now() + Duration::from_secs(limit);
        while Instant::now() < end {
            if hub.keyframes.load(Ordering::SeqCst) >= base + count {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    };
    crate::say!("Checking the screen capture and video encoder…");
    let started = Instant::now();
    hub.checking.store(true, Ordering::SeqCst);
    hub.request_keyframe();
    let first = wait_for(1, 8);
    let took = started.elapsed().as_millis();
    hub.request_keyframe();
    let second = first && wait_for(2, 3);
    hub.checking.store(false, Ordering::SeqCst);
    let t = crate::i18n::t;
    let (ok, words, log) = match (first, second) {
        (true, true) => (true, t("The picture works: this PC captured its screen and made the video. The first frame took {ms} ms.").replace("{ms}", &took.to_string()), format!("Picture check passed: first frame in {took} ms, and a fresh one on request.")),
        (true, false) => (true, t("The picture works, but the video encoder was slow to send a fresh frame, so a device may wait a few seconds for its picture."), "Picture check: video works, but the encoder ignored a request for a fresh frame. A device joining a still screen may wait up to 4 seconds for its picture.".to_string()),
        _ => {
            let why = hub.video_error.lock().unwrap().clone().unwrap_or_else(|| "nothing came out of the encoder in 8 seconds".into());
            (false, t("The picture doesn’t work yet: {why}.").replace("{why}", &why), format!("Picture check FAILED: {why}"))
        }
    };
    if ok { crate::say!("{log}") } else { crate::warn!("{log}") }
    (ok, words)
}

/// The graphics chip's name, for bug reports.
pub fn gpu_name() -> Option<String> {
    #[cfg(windows)]
    return windows::gpu_name();
    #[allow(unreachable_code)]
    None
}

/// Starts the capture and encoder thread. `rect` is kept up to date with the captured monitor's
/// place on the virtual desktop, for the input mapping.
pub fn start(hub: Arc<Hub>, settings: Settings, rect: Arc<Mutex<crate::input::Rect>>) {
    #[cfg(windows)]
    windows::start(hub, settings, rect);
    #[cfg(not(windows))]
    synthetic(hub, settings, rect);
}

/// Outside Windows (development and tests): no capture. `SILL_TEST_VIDEO` names an Annex B HEVC
/// file with an access unit delimiter before each picture, played in a loop at 30 fps through the
/// same conversion and fan-out as the real encoder's output, so a real Sill app decodes real
/// video. Without it, a stand-in: the Swift fixtures' parameter sets and one tiny keyframe on request.
#[cfg(not(windows))]
fn synthetic(hub: Arc<Hub>, settings: Settings, _rect: Arc<Mutex<crate::input::Rect>>) {
    let _ = settings;
    std::thread::spawn(move || {
        if let Some(path) = std::env::var_os("SILL_TEST_VIDEO") {
            let data = std::fs::read(&path).expect("SILL_TEST_VIDEO");
            let starts = aud_positions(&data);
            assert!(starts.len() > 1, "SILL_TEST_VIDEO needs access unit delimiters");
            let mut last_ps = None;
            loop {
                for (i, &s) in starts.iter().enumerate() {
                    let end = starts.get(i + 1).copied().unwrap_or(data.len());
                    let au = access_unit(&data[s..end]);
                    if au.parameter_sets.is_some() {
                        last_ps = au.parameter_sets.clone();
                    }
                    let ps = if au.is_keyframe { last_ps.as_ref().map(|p| crate::protocol::encode_parameter_sets(4, p)) } else { None };
                    if hub.wanted() {
                        hub.broadcast_frame(&au.frame, au.is_keyframe, ps);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(33));
                }
            }
        }
        let ps = crate::protocol::encode_parameter_sets(4, &[
            hex("40010c01ffff016000000300b0000003000003005dac09"),
            hex("420101016000000300b0000003000003005da00280802d16"),
            hex("4401c172b46240"),
        ]);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if hub.wanted() && hub.take_keyframe_request() {
                hub.broadcast_frame(&[0, 0, 0, 3, 0x26, 0x01, 0xaf], true, Some(ps.clone()));
            }
        }
    });
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }
    fn aud_positions(d: &[u8]) -> Vec<usize> {
        (0..d.len().saturating_sub(4)).filter(|&i| d[i..i + 3] == [0, 0, 1] && (d[i + 3] >> 1) & 0x3f == 35).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annex_b_to_length_prefixed() {
        // AUD, VPS, SPS, PPS, SEI, IDR (4-byte start codes), then a trailing-zero-padded end.
        let au = [
            &[0, 0, 0, 1, 0x46, 0x01, 0x50][..],
            &[0, 0, 0, 1, 0x40, 0x01, 0x0c][..],
            &[0, 0, 1, 0x42, 0x01, 0x01][..],
            &[0, 0, 1, 0x44, 0x01, 0xc1][..],
            &[0, 0, 1, 0x4e, 0x01, 0x05, 0x80][..],
            &[0, 0, 0, 1, 0x26, 0x01, 0xaf, 0x00, 0x00, 0x03, 0x01, 0x00][..],
        ]
        .concat();
        let a = access_unit(&au);
        assert!(a.is_keyframe);
        assert_eq!(a.parameter_sets, Some(vec![vec![0x40, 0x01, 0x0c], vec![0x42, 0x01, 0x01], vec![0x44, 0x01, 0xc1]]));
        assert_eq!(a.frame, [&[0, 0, 0, 4, 0x4e, 0x01, 0x05, 0x80][..], &[0, 0, 0, 7, 0x26, 0x01, 0xaf, 0x00, 0x00, 0x03, 0x01][..]].concat());
        // A delta (TRAIL_R, type 1) is no keyframe and carries no parameter sets.
        let d = access_unit(&[0, 0, 0, 1, 0x02, 0x01, 0xd0, 0x09]);
        assert!(!d.is_keyframe);
        assert_eq!(d.parameter_sets, None);
        assert_eq!(d.frame, vec![0, 0, 0, 4, 0x02, 0x01, 0xd0, 0x09]);
    }

    #[test]
    fn quality_follows_the_network() {
        let mut a = super::Adapt::default();
        assert_eq!(a.tick(60), None, "all well: nothing changes");
        a.note_drop();
        assert_eq!(a.tick(60), None, "one bad second isn't enough");
        a.observe(30, 40);
        assert_eq!(a.tick(60), Some(0.7), "two in a row: down to 70%");
        for _ in 0..10 {
            a.note_drop();
            a.tick(60);
        }
        assert_eq!(a.scale, 0.25, "never below a quarter");
        a.observe(8, 40);
        assert_eq!(a.tick(8), None, "a still screen sends few frames: showing few isn't falling behind");
        let mut up = None;
        for _ in 0..5 {
            up = a.tick(60).or(up);
        }
        assert!(up.is_some_and(|s| s > 0.25 && s < 0.3), "five good seconds: a step back up, {up:?}");
        a.observe(60, 400);
        a.tick(60);
        a.observe(60, 400);
        assert!(a.tick(60).is_some(), "a picture lagging 400 ms behind counts too");
    }
}

