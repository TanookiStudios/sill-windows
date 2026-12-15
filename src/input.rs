//! The device's input (kind 8) as Windows input, through SendInput.
//!
//! Mac → Windows keys (the one table; README.md repeats it in plain words):
//!
//! | On the iPad keyboard      | On Windows                                   |
//! |---------------------------|----------------------------------------------|
//! | Command (⌘)               | Ctrl                                         |
//! | Control (⌃)               | Ctrl                                         |
//! | Option (⌥)                | Alt                                          |
//! | Shift (⇧)                 | Shift                                        |
//! | Command-Space             | the Windows key (Start and search)           |
//! | Delete (⌫)                | Backspace                                    |
//! | Forward Delete (⌦)        | Delete                                       |
//! | Return, Tab, Esc, arrows, F1–F24, Home/End/Page Up/Page Down, number pad | the same keys |
//!
//! So ⌘C, ⌘V, ⌘Z, ⌘S, ⌘A, ⌘F and ⌘W do what Ctrl+C… do on Windows, and ⌥Tab is Alt+Tab.
//! Sill's settings can make ⌘ the Windows key instead, and ⌘Space open Search or nothing.
//! Typed text arrives as Unicode characters and is typed as they are, whatever the keyboard layout.
//! Keys go in by where they are on the keyboard (scan codes), as a real keyboard's do, so Windows'
//! own layout decides what they type: on a German PC, the key a US keyboard calls Y types z.
//!
//! Taps and the Pencil are a mouse by default; Sill's settings can make them Windows touch (for
//! touch apps and pinch-zoom) or a pen (for drawing apps, which then ignore the palm). With Pencil
//! Pressure and Tilt on in Sill's own settings (0.7 and later), the Pencil comes as kind 45 instead,
//! and is always a Windows pen with its real pressure and tilt, whatever taps are.
//!
//! Pointer positions are fractions of the streamed picture, mapped onto the captured monitor's
//! rectangle on the virtual desktop. Scrolls are fractions of the picture too, turned into wheel
//! units (120 per notch, about 50 pixels).

use crate::protocol::{self as p, InputEvent, PointerAction};

/// What ⌘Space does.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SpaceAction {
    /// The Windows key: Start and its search, Spotlight's place.
    #[default]
    Start,
    /// Windows' search (Win+S).
    Search,
    /// Nothing special: Ctrl+Space (or Win+Space).
    Keys,
}

/// How the device's keyboard maps onto Windows', from Sill's settings.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct KeyMap {
    /// ⌘ is the Windows key, not Ctrl.
    pub command_win: bool,
    pub space: SpaceAction,
}

impl KeyMap {
    pub fn from_prefs(p: &crate::prefs::Prefs) -> KeyMap {
        KeyMap {
            command_win: p.command_key == "win",
            space: match p.command_space.as_str() {
                "search" => SpaceAction::Search,
                "none" => SpaceAction::Keys,
                _ => SpaceAction::Start,
            },
        }
    }
}

/// What taps and the Pencil are on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum PointerMode {
    #[default]
    Mouse,
    Touch,
    Pen,
}

impl PointerMode {
    pub fn from_prefs(p: &crate::prefs::Prefs) -> PointerMode {
        match p.touch_mode.as_str() {
            "touch" => PointerMode::Touch,
            "pen" => PointerMode::Pen,
            _ => PointerMode::Mouse,
        }
    }
}

/// What a trackpad gesture can do: (setting value, words for the settings window).
pub const GESTURE_ACTIONS: &[(&str, &str)] = &[
    ("taskview", "Task View"),
    ("switch", "Switch to the last app"),
    ("desktop-right", "Next virtual desktop"),
    ("desktop-left", "Previous virtual desktop"),
    ("start", "Start"),
    ("desktop", "Show the desktop"),
    ("snap-left", "Snap the window left"),
    ("snap-right", "Snap the window right"),
    ("maximize", "Maximize the window"),
    ("minimize", "Minimize the window"),
    ("close", "Close the window"),
    ("screenshot", "Take a screenshot"),
    ("none", "Nothing"),
];

/// The gestures Sill sends: (name on the wire, words for the settings window).
pub const GESTURES: &[(&str, &str)] = &[
    ("swipeUp", "Three-finger swipe up"),
    ("swipeDown", "Three-finger swipe down"),
    ("swipeLeft", "Three-finger swipe left"),
    ("swipeRight", "Three-finger swipe right"),
    ("pinch", "Pinch in"),
    ("spread", "Spread out"),
];

/// Each gesture's action until someone changes it: Mission Control is Task View, a Space is a
/// virtual desktop, Apps is Start, Show Desktop is Show Desktop, and the front app's windows (no
/// Windows match) is the last app.
pub fn default_gesture_action(gesture: &str) -> &'static str {
    match gesture {
        "swipeUp" => "taskview",
        "swipeDown" => "switch",
        "swipeLeft" => "desktop-right",
        "swipeRight" => "desktop-left",
        "pinch" => "start",
        "spread" => "desktop",
        _ => "none",
    }
}

/// The captured monitor on the virtual desktop, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// A fraction of the picture as a pixel on the desktop.
    fn point(&self, x: f64, y: f64) -> (i32, i32) {
        let along = |start: i32, size: i32, f: f64| start + (f.clamp(0.0, 1.0) * (size - 1).max(0) as f64).round() as i32;
        (along(self.left, self.width, x), along(self.top, self.height, y))
    }
}

pub const SHIFT: u64 = 1 << 17;
pub const CONTROL: u64 = 1 << 18;
pub const OPTION: u64 = 1 << 19;
pub const COMMAND: u64 = 1 << 20;

const VK_LSHIFT: u16 = 0xA0;
const VK_LCONTROL: u16 = 0xA2;
const VK_LMENU: u16 = 0xA4;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RETURN: u16 = 0x0D;
pub const VK_TAB: u16 = 0x09;
pub const VK_BACK: u16 = 0x08;
/// Pixels of scroll per wheel notch (120 units).
const PIXELS_PER_NOTCH: f64 = 50.0;

/// A USB HID usage (keyboard page) as a Windows virtual key, and whether it is an "extended" key.
pub fn virtual_key(usage: u16) -> Option<(u16, bool)> {
    let vk = match usage {
        0x04..=0x1D => 0x41 + (usage - 0x04),            // A–Z
        0x1E..=0x26 => 0x31 + (usage - 0x1E),            // 1–9
        0x27 => 0x30,                                    // 0
        0x28 => VK_RETURN,
        0x29 => 0x1B,                                    // Escape
        0x2A => VK_BACK,                                 // Delete (backspace)
        0x2B => VK_TAB,
        0x2C => 0x20,                                    // Space
        0x2D => 0xBD, 0x2E => 0xBB, 0x2F => 0xDB, 0x30 => 0xDD, 0x31 => 0xDC, 0x32 => 0xDC,
        0x33 => 0xBA, 0x34 => 0xDE, 0x35 => 0xC0, 0x36 => 0xBC, 0x37 => 0xBE, 0x38 => 0xBF,
        0x39 => 0x14,                                    // Caps Lock
        0x3A..=0x45 => 0x70 + (usage - 0x3A),            // F1–F12
        0x46 => 0x2C, 0x47 => 0x91, 0x48 => 0x13,        // Print Screen, Scroll Lock, Pause
        0x49 => return Some((0x2D, true)),               // Insert
        0x4A => return Some((0x24, true)),               // Home
        0x4B => return Some((0x21, true)),               // Page Up
        0x4C => return Some((0x2E, true)),               // Forward Delete
        0x4D => return Some((0x23, true)),               // End
        0x4E => return Some((0x22, true)),               // Page Down
        0x4F => return Some((0x27, true)),               // Right
        0x50 => return Some((0x25, true)),               // Left
        0x51 => return Some((0x28, true)),               // Down
        0x52 => return Some((0x26, true)),               // Up
        0x53 => 0x90,                                    // Num Lock
        0x54 => return Some((0x6F, true)),               // keypad /
        0x55 => 0x6A, 0x56 => 0x6D, 0x57 => 0x6B,        // keypad * - +
        0x58 => return Some((VK_RETURN, true)),          // keypad Enter
        0x59..=0x61 => 0x61 + (usage - 0x59),            // keypad 1–9
        0x62 => 0x60, 0x63 => 0x6E,                      // keypad 0 .
        0x64 => 0xE2,                                    // the key beside left Shift on ISO keyboards
        0x65 => return Some((0x5D, true)),               // Application (menu)
        0x68..=0x73 => 0x7C + (usage - 0x68),            // F13–F24
        0x7F => 0xAD, 0x80 => 0xAF, 0x81 => 0xAE,        // mute, volume up, volume down
        0xE0 | 0xE3 => VK_LCONTROL,                      // left Control, left Command
        0xE1 => VK_LSHIFT,
        0xE2 => VK_LMENU,                                // left Option
        0xE4 | 0xE7 => return Some((0xA3, true)),        // right Control, right Command
        0xE5 => 0xA1,
        0xE6 => return Some((0xA5, true)),               // right Option
        _ => return None,
    };
    Some((vk, false))
}

fn is_modifier_usage(usage: u16) -> bool {
    (0xE0..=0xE7).contains(&usage)
}

/// The modifier keys a device's flags ask for, as left-hand virtual keys (⌘ and ⌃ are both Ctrl,
/// unless ⌘ is set to be the Windows key).
pub fn modifier_keys(flags: u64, map: KeyMap) -> Vec<u16> {
    let mut v = Vec::new();
    let command_ctrl = flags & COMMAND != 0 && !map.command_win;
    if flags & CONTROL != 0 || command_ctrl {
        v.push(VK_LCONTROL);
    }
    if flags & COMMAND != 0 && map.command_win {
        v.push(VK_LWIN);
    }
    if flags & OPTION != 0 {
        v.push(VK_LMENU);
    }
    if flags & SHIFT != 0 {
        v.push(VK_LSHIFT);
    }
    v
}

/// One key going down or up: (virtual key, extended, down).
pub type Stroke = (u16, bool, bool);

/// Turns the device's keys into strokes, keeping track of which modifiers it holds and which this
/// host pressed for a shortcut, so every down gets its up and nothing is left held.
#[derive(Default)]
pub struct Keys {
    /// Modifier keys the device pressed itself (a hardware keyboard, or a latched modifier).
    held: Vec<u16>,
    /// For each key down: the modifiers pressed for it, let go again with its up.
    added: std::collections::HashMap<u16, Vec<u16>>,
    pub map: KeyMap,
}

/// A key's virtual key with Sill's settings applied (⌘ as the Windows key).
fn mapped_key(usage: u16, map: KeyMap) -> Option<(u16, bool)> {
    match usage {
        0xE3 if map.command_win => Some((VK_LWIN, true)),
        0xE7 if map.command_win => Some((0x5C, true)), // right Windows key
        _ => virtual_key(usage),
    }
}

impl Keys {
    pub fn key(&mut self, usage: u16, down: bool, flags: u64) -> Vec<Stroke> {
        let Some((vk, ext)) = mapped_key(usage, self.map) else { return vec![] };
        if is_modifier_usage(usage) {
            if down && !self.held.contains(&vk) {
                self.held.push(vk);
            } else if !down {
                self.held.retain(|&h| h != vk);
            }
            return vec![(vk, ext, down)];
        }
        // ⌘Space alone: the Windows key, which opens Start and its search (Spotlight's place), or
        // Windows' search, as set.
        if opens_start(usage, flags) && self.map.space != SpaceAction::Keys {
            if !down {
                return vec![];
            }
            let mut s: Vec<Stroke> = self.held.iter().rev().map(|&h| (h, extended_modifier(h), false)).collect();
            self.held.clear();
            s.extend([(VK_LWIN, true, true)]);
            if self.map.space == SpaceAction::Search {
                s.extend([(0x53, false, true), (0x53, false, false)]); // S
            }
            s.push((VK_LWIN, true, false));
            return s;
        }
        if down {
            let extra: Vec<u16> = modifier_keys(flags, self.map).into_iter().filter(|m| !self.held.contains(m)).collect();
            let mut s: Vec<Stroke> = extra.iter().map(|&m| (m, extended_modifier(m), true)).collect();
            s.push((vk, ext, true));
            if let Some(old) = self.added.insert(usage, extra) {
                s.extend(old.into_iter().rev().map(|m| (m, extended_modifier(m), false)));
            }
            s
        } else {
            let mut s = vec![(vk, ext, false)];
            if let Some(extra) = self.added.remove(&usage) {
                s.extend(extra.into_iter().rev().map(|m| (m, extended_modifier(m), false)));
            }
            s
        }
    }

    /// Lets go of everything still held (before typed text, and when a device leaves).
    pub fn release_all(&mut self) -> Vec<Stroke> {
        let mut s: Vec<Stroke> = Vec::new();
        for (usage, extra) in self.added.drain() {
            if let Some((vk, ext)) = mapped_key(usage, self.map) {
                s.push((vk, ext, false));
            }
            s.extend(extra.into_iter().map(|m| (m, extended_modifier(m), false)));
        }
        s.extend(self.held.drain(..).map(|h| (h, extended_modifier(h), false)));
        s
    }
}

fn opens_start(usage: u16, flags: u64) -> bool {
    usage == 0x2C && flags & (COMMAND | CONTROL | OPTION | SHIFT) == COMMAND
}

/// Right Ctrl, right Alt and the Windows keys are extended keys: letting one go has to say so too.
fn extended_modifier(vk: u16) -> bool {
    matches!(vk, 0xA3 | 0xA5 | VK_LWIN | 0x5C)
}

/// Where a typing key is on a US keyboard, as its scan code: sent as a scan code, Windows' own
/// layout decides what it types, as with a real keyboard. Keys whose meaning doesn't move between
/// layouts (modifiers, arrows, F-keys) aren't here and go in as virtual keys.
pub fn us_scan_code(vk: u16) -> Option<u16> {
    const LETTERS: [u16; 26] = [0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C];
    Some(match vk {
        0x41..=0x5A => LETTERS[(vk - 0x41) as usize],
        0x31..=0x39 => vk - 0x31 + 0x02, // 1–9
        0x30 => 0x0B,                    // 0
        0xBD => 0x0C,                    // - _
        0xBB => 0x0D,                    // = +
        0xDB => 0x1A,                    // [ {
        0xDD => 0x1B,                    // ] }
        0xDC => 0x2B,                    // \ |
        0xBA => 0x27,                    // ; :
        0xDE => 0x28,                    // ' "
        0xC0 => 0x29,                    // ` ~
        0xBC => 0x33,                    // , <
        0xBE => 0x34,                    // . >
        0xBF => 0x35,                    // / ?
        0xE2 => 0x56,                    // the extra key beside left Shift on ISO keyboards
        _ => return None,
    })
}

/// Whether a held key repeats: not Caps Lock, Num Lock, the volume keys, or ⌘Space.
fn repeats(usage: u16, flags: u64) -> bool {
    !is_modifier_usage(usage) && !matches!(usage, 0x39 | 0x53 | 0x7F..=0x81) && !opens_start(usage, flags)
}

/// Scroll fractions as wheel units, keeping the remainder so slow drags still scroll.
#[derive(Default)]
pub struct Wheel {
    rest_x: f64,
    rest_y: f64,
}

impl Wheel {
    /// (vertical, horizontal) wheel units. Positive dy (content moves down) is a forward wheel turn;
    /// positive dx (content moves right) scrolls left, which is a negative horizontal wheel.
    pub fn units(&mut self, dx: f64, dy: f64, rect: Rect) -> (i32, i32) {
        let y = dy * rect.height as f64 * 120.0 / PIXELS_PER_NOTCH + self.rest_y;
        let x = -dx * rect.width as f64 * 120.0 / PIXELS_PER_NOTCH + self.rest_x;
        let (vy, vx) = (y.trunc(), x.trunc());
        self.rest_y = y - vy;
        self.rest_x = x - vx;
        (vy as i32, vx as i32)
    }
}

/// What the injector does with each event, as plain values (so the logic is tested anywhere).
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    MoveTo(i32, i32),
    Button { right: bool, down: bool },
    Wheel { vertical: i32, horizontal: i32 },
    Keys(Vec<Stroke>),
    Unicode(Vec<u16>),
    /// A finger or pen on the screen, in Windows touch or pen mode.
    Contact { pen: bool, x: i32, y: i32, phase: Phase },
    /// The Apple Pencil, as a Windows pen.
    Pen { x: i32, y: i32, phase: Phase, ink: Ink },
}

/// What a pen says besides its place, in Windows' units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    /// 0…1024.
    pub pressure: u32,
    /// Degrees from upright, -90…90: to the right, and toward the person.
    pub tilt: (i32, i32),
}

impl Ink {
    /// A pen upright at half pressure, for a Pencil whose pressure Sill doesn't send.
    #[cfg(windows)]
    const PLAIN: Ink = Ink { pressure: 512, tilt: (0, 0) };
    const LIFTED: Ink = Ink { pressure: 0, tilt: (0, 0) };

    fn of(s: &p::PenSample, touching: bool) -> Ink {
        // Never 0 while touching: some apps read that as no contact.
        let pressure = if touching { ((s.p.unwrap_or(0.5).clamp(0.0, 1.0) * 1024.0).round() as u32).max(1) } else { 0 };
        let tilt = match (s.alt, s.az) {
            (Some(alt), Some(az)) => {
                let lean = 1.0 / alt.clamp(0.001, std::f64::consts::FRAC_PI_2).tan();
                let degrees = |along: f64| (lean * along).atan().to_degrees().round() as i32;
                (degrees(az.cos()), degrees(az.sin()))
            }
            _ => (0, 0),
        };
        Ink { pressure, tilt }
    }
}

/// The Apple Pencil's strokes (kind 45). One for every device: Windows has one pen here, so while one
/// iPad draws, another's Pencil waits.
#[derive(Default)]
pub struct Pencil {
    owner: Option<u64>,
    at: (i32, i32),
    down: bool,
    hovering: bool,
}

impl Pencil {
    pub fn take(&mut self, input: &p::PenInput, device: u64, rect: Rect) -> Vec<Action> {
        if !input.usable() || ((self.down || self.hovering) && self.owner != Some(device)) {
            return vec![];
        }
        self.owner = Some(device);
        let samples = input.samples.as_deref().unwrap_or_default();
        let mut out = Vec::new();
        match input.phase.as_str() {
            "leave" => out = self.leave(),
            "up" | "cancel" => {
                if self.down {
                    self.place(samples.first(), rect);
                    out = self.leave();
                }
            }
            phase => {
                if phase == "hover" && self.down {
                    out = self.leave(); // its lift was lost
                }
                for s in samples {
                    self.place(Some(s), rect);
                    let phase = match phase {
                        "down" if !self.down => Phase::Down,
                        _ if self.down => Phase::Move,
                        _ => Phase::Hover,
                    };
                    self.down = phase != Phase::Hover;
                    self.hovering = phase == Phase::Hover;
                    out.push(Action::Pen { x: self.at.0, y: self.at.1, phase, ink: Ink::of(s, self.down) });
                }
            }
        }
        out
    }

    fn place(&mut self, s: Option<&p::PenSample>, rect: Rect) {
        if let Some(s) = s {
            self.at = rect.point(s.x, s.y);
        }
    }

    /// Lifts the pen, or ends its hover: nothing it held stays held.
    pub fn leave(&mut self) -> Vec<Action> {
        let phase = match (std::mem::take(&mut self.down), std::mem::take(&mut self.hovering)) {
            (true, _) => Phase::Up,
            (_, true) => Phase::Away,
            _ => return vec![],
        };
        vec![Action::Pen { x: self.at.0, y: self.at.1, phase, ink: Ink::LIFTED }]
    }

    pub fn left(&mut self, device: u64) -> Vec<Action> {
        if self.owner == Some(device) { self.leave() } else { vec![] }
    }
}

/// A touch or pen contact's step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Down,
    Move,
    Up,
    /// A pen above the screen, not touching it.
    Hover,
    /// A hovering pen going out of range.
    Away,
}

#[derive(Default)]
pub struct Translator {
    pub keys: Keys,
    wheel: Wheel,
    /// Mouse buttons a device holds down: (left, right).
    buttons: (bool, bool),
    pub mode: PointerMode,
    /// A touch or pen contact is down.
    touching: bool,
}

impl Translator {
    /// Everything this device still holds, let go: when it leaves, a dropped Wi-Fi mid-drag mustn't
    /// leave a button or a modifier held on the PC.
    pub fn release(&mut self) -> Vec<Action> {
        let mut a = Vec::new();
        if std::mem::take(&mut self.touching) {
            a.push(Action::Contact { pen: self.mode == PointerMode::Pen, x: 0, y: 0, phase: Phase::Up });
        }
        if std::mem::take(&mut self.buttons.0) {
            a.push(Action::Button { right: false, down: false });
        }
        if std::mem::take(&mut self.buttons.1) {
            a.push(Action::Button { right: true, down: false });
        }
        let keys = self.keys.release_all();
        if !keys.is_empty() {
            a.push(Action::Keys(keys));
        }
        a
    }

    pub fn translate(&mut self, event: &InputEvent, rect: Rect) -> Vec<Action> {
        let point = |x: f64, y: f64| {
            let (px, py) = rect.point(x, y);
            Action::MoveTo(px, py)
        };
        match event {
            // Touch or pen mode: the left button is a contact; right clicks stay the mouse's.
            InputEvent::Pointer { action, x, y } if self.mode != PointerMode::Mouse && !matches!(action, PointerAction::RightDown | PointerAction::RightUp) => {
                let (px, py) = rect.point(*x, *y);
                let pen = self.mode == PointerMode::Pen;
                let phase = match action {
                    PointerAction::LeftDown => {
                        self.touching = true;
                        Phase::Down
                    }
                    PointerAction::LeftUp if self.touching => {
                        self.touching = false;
                        Phase::Up
                    }
                    PointerAction::Move if self.touching => Phase::Move,
                    PointerAction::Move if pen => Phase::Hover,
                    _ => return vec![Action::MoveTo(px, py)], // a finger has no hover: the pointer just follows
                };
                vec![Action::Contact { pen, x: px, y: py, phase }]
            }
            InputEvent::Pointer { action, x, y } => {
                let mut a = vec![point(*x, *y)];
                let press = match action {
                    PointerAction::Move => None,
                    PointerAction::LeftDown => Some((false, true)),
                    PointerAction::LeftUp => Some((false, false)),
                    PointerAction::RightDown => Some((true, true)),
                    PointerAction::RightUp => Some((true, false)),
                };
                if let Some((right, down)) = press {
                    if right { self.buttons.1 = down } else { self.buttons.0 = down }
                    a.push(Action::Button { right, down });
                }
                a
            }
            InputEvent::Scroll { x, y, dx, dy } => {
                let (vertical, horizontal) = self.wheel.units(*dx, *dy, rect);
                let mut a = vec![point(*x, *y)];
                if vertical != 0 || horizontal != 0 {
                    a.push(Action::Wheel { vertical, horizontal });
                }
                a
            }
            // Windows has no gesture phases for a wheel; the device makes its own momentum deltas.
            InputEvent::ScrollGesture { .. } => vec![],
            InputEvent::Key { hid_usage, down, modifiers } => {
                let s = self.keys.key(*hid_usage, *down, *modifiers);
                if s.is_empty() { vec![] } else { vec![Action::Keys(s)] }
            }
            InputEvent::Text { text } => {
                let mut a = Vec::new();
                let held = self.keys.release_all();
                if !held.is_empty() {
                    a.push(Action::Keys(held));
                }
                let mut run: Vec<u16> = Vec::new();
                for c in text.chars() {
                    let key = match c {
                        '\n' | '\r' => Some(VK_RETURN),
                        '\t' => Some(VK_TAB),
                        '\u{8}' => Some(VK_BACK),
                        _ => None,
                    };
                    match key {
                        Some(vk) => {
                            if !run.is_empty() {
                                a.push(Action::Unicode(std::mem::take(&mut run)));
                            }
                            a.push(Action::Keys(vec![(vk, false, true), (vk, false, false)]));
                        }
                        None => run.extend(c.encode_utf16(&mut [0; 2]).iter()),
                    }
                }
                if !run.is_empty() {
                    a.push(Action::Unicode(run));
                }
                a
            }
        }
    }
}

/// A device's trackpad gesture as Windows' nearest shortcut. Mission Control is Task View, a Space
/// is a virtual desktop, Apps is Start, Show Desktop is Show Desktop, and the front app's windows
/// (no Windows match) is the previous window.
pub fn gesture_strokes(name: &str) -> Vec<Stroke> {
    action_strokes(default_gesture_action(name))
}

/// A gesture's strokes with Sill's settings applied.
pub fn gesture_strokes_with(name: &str, chosen: &std::collections::BTreeMap<String, String>) -> Vec<Stroke> {
    action_strokes(chosen.get(name).map(String::as_str).unwrap_or_else(|| default_gesture_action(name)))
}

/// One of `GESTURE_ACTIONS` as key strokes.
pub fn action_strokes(action: &str) -> Vec<Stroke> {
    const CTRL: (u16, bool) = (VK_LCONTROL, false);
    const WIN: (u16, bool) = (VK_LWIN, true);
    const ALT: (u16, bool) = (VK_LMENU, false);
    const SHIFT_KEY: (u16, bool) = (VK_LSHIFT, false);
    let (mods, key): (&[(u16, bool)], Option<(u16, bool)>) = match action {
        "taskview" => (&[WIN], Some((VK_TAB, false))),
        "switch" => (&[ALT], Some((VK_TAB, false))),
        "desktop-right" => (&[CTRL, WIN], Some((0x27, true))),
        "desktop-left" => (&[CTRL, WIN], Some((0x25, true))),
        "start" => (&[WIN], None),
        "desktop" => (&[WIN], Some((0x44, false))), // Win+D
        "snap-left" => (&[WIN], Some((0x25, true))),
        "snap-right" => (&[WIN], Some((0x27, true))),
        "maximize" => (&[WIN], Some((0x26, true))),
        "minimize" => (&[WIN], Some((0x28, true))),
        "close" => (&[ALT], Some((0x73, false))), // Alt+F4
        "screenshot" => (&[WIN, SHIFT_KEY], Some((0x53, false))), // Win+Shift+S
        _ => return vec![],
    };
    let mut s: Vec<Stroke> = mods.iter().map(|&(v, e)| (v, e, true)).collect();
    if let Some((v, e)) = key {
        s.extend([(v, e, true), (v, e, false)]);
    }
    s.extend(mods.iter().rev().map(|&(v, e)| (v, e, false)));
    s
}

/// A held key, repeated as Windows' own keyboard would (an injected key never repeats by itself).
/// Only while its device is heard from: a network can hold a key's up back, and a key that repeats
/// until the connection dies types forever (KeyRepeat.swift's rule).
pub struct Repeat {
    delay: f64,
    interval: f64,
    held: Option<(u16, bool, f64)>,
    heard: f64,
    /// The device holding the key: only its silence stops it.
    owner: u64,
}

/// How long a device may go unheard before its held key stops (it pings four times a second).
const SILENCE: f64 = 0.5;

impl Repeat {
    pub fn new(delay: f64, interval: f64) -> Repeat {
        Repeat { delay, interval, held: None, heard: 0.0, owner: 0 }
    }

    pub fn press(&mut self, stroke: Stroke, owner: u64, now: f64) {
        self.owner = owner;
        self.heard = now;
        self.held = Some((stroke.0, stroke.1, now + self.delay));
    }

    pub fn stop(&mut self) {
        self.held = None;
    }

    pub fn heard(&mut self, device: u64, now: f64) {
        if device == self.owner {
            self.heard = now;
        }
    }

    pub fn owner(&self) -> u64 {
        self.owner
    }

    /// When `tick` next has something to do.
    pub fn due(&self) -> Option<f64> {
        self.held.map(|h| h.2)
    }

    /// The key to press again, if it is due and its device was heard lately.
    pub fn tick(&mut self, now: f64) -> Option<Stroke> {
        let (vk, ext, due) = self.held?;
        if now < due {
            return None;
        }
        if now - self.heard > SILENCE {
            self.held = None;
            return None;
        }
        self.held = Some((vk, ext, now + self.interval));
        Some((vk, ext, true))
    }
}

/// Windows lifts a finger or pen it hasn't heard about for a moment, and a device says nothing while
/// one is held still. So what is down is said again until it lifts.
#[derive(Default)]
struct Held {
    /// The touch and the pen that are down, and when each was last posted.
    down: [Option<(Action, f64)>; 2],
}

impl Held {
    const AGAIN: f64 = 0.05;

    fn note(&mut self, a: &Action, now: f64) {
        let (slot, phase) = match a {
            Action::Contact { pen, phase, .. } => (*pen as usize, *phase),
            Action::Pen { phase, .. } => (1, *phase),
            _ => return,
        };
        self.down[slot] = matches!(phase, Phase::Down | Phase::Move).then(|| (a.clone(), now));
    }

    fn due(&self) -> Option<f64> {
        self.down.iter().flatten().map(|d| d.1 + Self::AGAIN).reduce(f64::min)
    }

    /// What to say again now.
    fn tick(&mut self, now: f64) -> Vec<Action> {
        let mut out = Vec::new();
        for (a, at) in self.down.iter_mut().flatten() {
            if now >= *at + Self::AGAIN {
                *at = now;
                let (Action::Contact { phase, .. } | Action::Pen { phase, .. }) = a else { continue };
                *phase = Phase::Move;
                out.push(a.clone());
            }
        }
        out
    }
}

/// What the input thread takes.
pub enum Command {
    Event(u64, InputEvent),
    /// The Apple Pencil, with its pressure and tilt.
    Pen(u64, p::PenInput),
    Gesture(String),
    /// A device was heard from: its held key may go on repeating.
    Heard(u64),
    /// A device left: nothing it held stays held.
    Left(u64),
    /// The program is quitting: nothing anyone holds stays held.
    Quit,
}

/// Windows' own keyboard settings: (delay, interval) in seconds.
fn keyboard_timing() -> (f64, f64) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let (mut delay, mut speed) = (1u32, 31u32);
        let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        let _ = SystemParametersInfoW(SPI_GETKEYBOARDDELAY, 0, Some(&mut delay as *mut _ as *mut _), flags);
        let _ = SystemParametersInfoW(SPI_GETKEYBOARDSPEED, 0, Some(&mut speed as *mut _ as *mut _), flags);
        // Delay 0–3 is 250 ms to 1 s; speed 0–31 is about 2.5 to 30 repeats a second.
        return ((delay.min(3) as f64 + 1.0) * 0.25, 1.0 / (2.5 + speed.min(31) as f64 * 27.5 / 31.0));
    }
    #[allow(unreachable_code)]
    (0.5, 1.0 / 30.0)
}

/// Runs the injector on its own thread: events in order, never blocking the network.
pub fn start(rect: std::sync::Arc<std::sync::Mutex<Rect>>) -> std::sync::mpsc::Sender<Command> {
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::{Duration, Instant};
    let (tx, rx) = std::sync::mpsc::channel::<Command>();
    std::thread::Builder::new()
        .name("input".into())
        .spawn(move || {
            // Each device's own keys and buttons, so one leaving lets go of only what it held.
            let mut devices: std::collections::HashMap<u64, Translator> = Default::default();
            let mut pencil = Pencil::default();
            let (delay, interval) = keyboard_timing();
            let mut repeat = Repeat::new(delay, interval);
            let clock = Instant::now();
            let now = || clock.elapsed().as_secs_f64();
            let mut held = Held::default();
            loop {
                held.tick(now()).into_iter().for_each(post);
                let wait = [repeat.due(), held.due()].into_iter().flatten().reduce(f64::min).map(|d| (d - now()).max(0.0)).unwrap_or(3600.0);
                let mut post = |a: Action| {
                    held.note(&a, now());
                    post(a)
                };
                match rx.recv_timeout(Duration::from_secs_f64(wait)) {
                    Ok(Command::Event(device, e)) => {
                        let prefs = crate::prefs::get();
                        let t = devices.entry(device).or_default();
                        t.keys.map = KeyMap::from_prefs(&prefs);
                        let mode = PointerMode::from_prefs(&prefs);
                        if t.mode != mode {
                            t.release().into_iter().for_each(&mut post); // nothing held across a change of mode
                            t.mode = mode;
                        }
                        match &e {
                            InputEvent::Key { hid_usage, down, .. } if is_modifier_usage(*hid_usage) => {
                                let _ = (hid_usage, down);
                            }
                            InputEvent::Key { hid_usage, down, modifiers } => match (*down && repeats(*hid_usage, *modifiers), mapped_key(*hid_usage, KeyMap::from_prefs(&prefs))) {
                                (true, Some((vk, ext))) => repeat.press((vk, ext, true), device, now()),
                                _ => repeat.stop(),
                            },
                            InputEvent::Text { .. } => repeat.stop(),
                            _ => {}
                        }
                        let r = *rect.lock().unwrap();
                        for a in devices.entry(device).or_default().translate(&e, r) {
                            post(a);
                        }
                    }
                    Ok(Command::Pen(device, e)) => {
                        let r = *rect.lock().unwrap();
                        pencil.take(&e, device, r).into_iter().for_each(&mut post);
                    }
                    Ok(Command::Gesture(name)) => {
                        repeat.stop();
                        post(Action::Keys(gesture_strokes_with(&name, &crate::prefs::get().gestures)));
                    }
                    Ok(Command::Heard(device)) => repeat.heard(device, now()),
                    Ok(Command::Left(device)) => {
                        if repeat.owner() == device {
                            repeat.stop();
                        }
                        pencil.left(device).into_iter().for_each(&mut post);
                        if let Some(mut t) = devices.remove(&device) {
                            t.release().into_iter().for_each(&mut post);
                        }
                    }
                    Ok(Command::Quit) => {
                        repeat.stop();
                        pencil.leave().into_iter().for_each(&mut post);
                        devices.values_mut().flat_map(|t| t.release()).for_each(&mut post);
                        devices.clear();
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        if let Some(s) = repeat.tick(now()) {
                            post(Action::Keys(vec![s]));
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .expect("input thread");
    tx
}

/// A finger or pen on the screen, through Windows' synthetic pointer devices (one of each, made
/// the first time they're needed).
#[cfg(windows)]
fn contact(pen: bool, x: i32, y: i32, phase: Phase, ink: Ink) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Controls::*;
    use windows::Win32::UI::Input::Pointer::*;
    use windows::Win32::UI::WindowsAndMessaging::{PEN_MASK_PRESSURE, PEN_MASK_TILT_X, PEN_MASK_TILT_Y, PT_PEN, PT_TOUCH, TOUCH_MASK_CONTACTAREA};
    static DEVICES: std::sync::Mutex<[isize; 2]> = std::sync::Mutex::new([0, 0]);
    let mut d = DEVICES.lock().unwrap();
    let slot = pen as usize;
    if d[slot] == 0 {
        let made = unsafe { CreateSyntheticPointerDevice(if pen { PT_PEN } else { PT_TOUCH }, 1, POINTER_FEEDBACK_DEFAULT) };
        match made {
            Ok(h) => d[slot] = h.0 as isize,
            Err(e) => {
                crate::warn!("Windows couldn't make a {} device ({e}); taps stay mouse clicks.", if pen { "pen" } else { "touch" });
                return;
            }
        }
    }
    let flags = match phase {
        Phase::Down => POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
        Phase::Move => POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT,
        Phase::Up => POINTER_FLAG_UP,
        Phase::Hover => POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE,
        Phase::Away => POINTER_FLAG_UPDATE,
    };
    let info = POINTER_INFO {
        pointerType: if pen { PT_PEN } else { PT_TOUCH },
        pointerId: 0,
        pointerFlags: flags,
        ptPixelLocation: POINT { x, y },
        ..Default::default()
    };
    let one = if pen {
        POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 { penInfo: POINTER_PEN_INFO { pointerInfo: info, penMask: PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y, pressure: if matches!(phase, Phase::Down | Phase::Move) { ink.pressure } else { 0 }, tiltX: ink.tilt.0, tiltY: ink.tilt.1, ..Default::default() } },
        }
    } else {
        let r = windows::Win32::Foundation::RECT { left: x - 2, top: y - 2, right: x + 2, bottom: y + 2 };
        POINTER_TYPE_INFO {
            r#type: PT_TOUCH,
            Anonymous: POINTER_TYPE_INFO_0 { touchInfo: POINTER_TOUCH_INFO { pointerInfo: info, touchMask: TOUCH_MASK_CONTACTAREA, rcContact: r, ..Default::default() } },
        }
    };
    let device = HSYNTHETICPOINTERDEVICE(d[slot] as *mut _);
    if let Err(e) = unsafe { InjectSyntheticPointerInput(device, &[one]) } {
        crate::warn!("Windows didn't take the {} input: {e}.", if pen { "pen" } else { "touch" });
    }
}

#[cfg(windows)]
fn post(action: Action) {
    crate::secure::attach_to_input_desktop();
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};
    let mouse = |dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    let key = |vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    let inputs: Vec<INPUT> = unsafe {
        match action {
            Action::MoveTo(x, y) => {
                // Absolute positions are 0…65535 across the whole virtual desktop.
                let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
                let (vw, vh) = (GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2));
                let nx = ((x - vx) as i64 * 65535 / (vw - 1) as i64) as i32;
                let ny = ((y - vy) as i64 * 65535 / (vh - 1) as i64) as i32;
                vec![mouse(nx, ny, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)]
            }
            Action::Button { right, down } => {
                let f = match (right, down) {
                    (false, true) => MOUSEEVENTF_LEFTDOWN,
                    (false, false) => MOUSEEVENTF_LEFTUP,
                    (true, true) => MOUSEEVENTF_RIGHTDOWN,
                    (true, false) => MOUSEEVENTF_RIGHTUP,
                };
                vec![mouse(0, 0, 0, f)]
            }
            Action::Wheel { vertical, horizontal } => {
                let mut v = Vec::new();
                if vertical != 0 {
                    v.push(mouse(0, 0, vertical, MOUSEEVENTF_WHEEL));
                }
                if horizontal != 0 {
                    v.push(mouse(0, 0, horizontal, MOUSEEVENTF_HWHEEL));
                }
                v
            }
            Action::Keys(strokes) => strokes
                .into_iter()
                .map(|(vk, ext, down)| {
                    let mut f = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
                    if ext {
                        f |= KEYEVENTF_EXTENDEDKEY;
                    }
                    match us_scan_code(vk) {
                        // A typing key by where it is: Windows' layout decides what it types.
                        Some(scan) => key(0, scan, f | KEYEVENTF_SCANCODE),
                        None => key(vk, MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16, f),
                    }
                })
                .collect(),
            Action::Contact { pen, x, y, phase } => {
                contact(pen, x, y, phase, Ink::PLAIN);
                vec![]
            }
            Action::Pen { x, y, phase, ink } => {
                contact(true, x, y, phase, ink);
                vec![]
            }
            Action::Unicode(units) => units
                .into_iter()
                .flat_map(|u| [key(0, u, KEYEVENTF_UNICODE), key(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)])
                .collect(),
        }
    };
    if !inputs.is_empty() {
        let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        if sent as usize != inputs.len() {
            crate::warn!("Windows took {sent} of {} input events (another program's window may be running as administrator).", inputs.len());
        }
    }
}

#[cfg(not(windows))]
fn post(action: Action) {
    if std::env::var_os("SILL_LOG_INPUT").is_some() {
        crate::say!("input: {action:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const R: Rect = Rect { left: 0, top: 0, width: 1920, height: 1080 };

    #[test]
    fn command_c_is_ctrl_c() {
        let mut k = Keys::default();
        assert_eq!(k.key(0x06, true, COMMAND), vec![(VK_LCONTROL, false, true), (0x43, false, true)]);
        assert_eq!(k.key(0x06, false, 0), vec![(0x43, false, false), (VK_LCONTROL, false, false)]);
        assert!(k.release_all().is_empty(), "nothing left held");
    }

    #[test]
    fn hardware_modifier_is_not_pressed_twice() {
        let mut k = Keys::default();
        assert_eq!(k.key(0xE3, true, COMMAND), vec![(VK_LCONTROL, false, true)]);
        assert_eq!(k.key(0x19, true, COMMAND), vec![(0x56, false, true)], "⌘ already down: just V");
        assert_eq!(k.key(0x19, false, COMMAND), vec![(0x56, false, false)]);
        assert_eq!(k.key(0xE3, false, 0), vec![(VK_LCONTROL, false, false)]);
        assert!(k.release_all().is_empty());
    }

    #[test]
    fn command_space_is_the_windows_key() {
        let mut k = Keys::default();
        assert_eq!(k.key(0x2C, true, COMMAND), vec![(VK_LWIN, true, true), (VK_LWIN, true, false)]);
        assert!(k.key(0x2C, false, COMMAND).is_empty());
        assert_eq!(k.key(0x2C, true, 0), vec![(0x20, false, true)], "plain Space types a space");
    }

    #[test]
    fn gestures_are_shortcuts() {
        assert_eq!(gesture_strokes("swipeUp"), vec![(VK_LWIN, true, true), (VK_TAB, false, true), (VK_TAB, false, false), (VK_LWIN, true, false)]);
        assert_eq!(gesture_strokes("pinch"), vec![(VK_LWIN, true, true), (VK_LWIN, true, false)]);
        for g in ["swipeDown", "swipeLeft", "swipeRight", "spread"] {
            let s = gesture_strokes(g);
            assert_eq!(s.iter().filter(|k| k.2).count(), s.iter().filter(|k| !k.2).count(), "{g}: every down has its up");
        }
        assert!(gesture_strokes("somethingNew").is_empty());
    }

    #[test]
    fn held_key_repeats_while_heard() {
        let mut r = Repeat::new(0.5, 0.1);
        r.press((0x41, false, true), 1, 0.0);
        assert_eq!(r.tick(0.4), None, "not before the delay");
        r.heard(2, 0.45);
        r.heard(1, 0.45);
        assert_eq!(r.tick(0.5), Some((0x41, false, true)));
        assert_eq!(r.due(), Some(0.6));
        assert_eq!(r.tick(0.55), None);
        assert_eq!(r.tick(1.5), None, "its device went quiet: it stops");
        assert_eq!(r.due(), None);
        r.press((0x41, false, true), 1, 2.0);
        r.heard(2, 2.4);
        assert_eq!(r.tick(2.6), None, "another device being heard doesn't keep it going");
        r.press((0x41, false, true), 1, 2.0);
        r.stop();
        assert_eq!(r.tick(9.0), None, "the key's up ends it");
    }

    #[test]
    fn nothing_stays_held() {
        let mut t = Translator::default();
        t.translate(&InputEvent::Pointer { action: PointerAction::LeftDown, x: 0.5, y: 0.5 }, R);
        t.translate(&InputEvent::Key { hid_usage: 0xE7, down: true, modifiers: COMMAND }, R);
        assert_eq!(t.release(), vec![Action::Button { right: false, down: false }, Action::Keys(vec![(0xA3, true, false)])]);
        assert!(t.release().is_empty());
    }

    #[test]
    fn what_repeats() {
        assert!(repeats(0x04, 0));
        assert!(!repeats(0xE0, 0), "a modifier");
        assert!(!repeats(0x39, 0), "Caps Lock");
        assert!(!repeats(0x80, 0), "volume");
        assert!(!repeats(0x2C, COMMAND), "⌘Space opens Start once");
        assert!(repeats(0x2C, 0));
    }

    #[test]
    fn arrows_are_extended() {
        assert_eq!(virtual_key(0x50), Some((0x25, true)));
        assert_eq!(virtual_key(0x04), Some((0x41, false)));
        assert_eq!(virtual_key(0x27), Some((0x30, false)));
        assert_eq!(virtual_key(0x45), Some((0x7B, false)), "F12");
        assert_eq!(virtual_key(0x02), None);
    }

    #[test]
    fn pointer_and_scroll() {
        let mut t = Translator::default();
        let r = Rect { left: -1920, top: 0, width: 1920, height: 1080 };
        let e = InputEvent::Pointer { action: PointerAction::LeftDown, x: 1.0, y: 0.5 };
        assert_eq!(t.translate(&e, r), vec![Action::MoveTo(-1, 540), Action::Button { right: false, down: true }]);
        // Content dragged down by 50 px: one notch forward.
        let s = InputEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy: 50.0 / 1080.0 };
        assert_eq!(t.translate(&s, R)[1], Action::Wheel { vertical: 120, horizontal: 0 });
        // Tiny steps add up instead of being lost.
        let tiny = InputEvent::Scroll { x: 0.5, y: 0.5, dx: 0.0, dy: 0.1 / 1080.0 };
        let total: i32 = (0..1000)
            .flat_map(|_| t.translate(&tiny, R))
            .map(|a| if let Action::Wheel { vertical, .. } = a { vertical } else { 0 })
            .sum();
        assert!((239..=240).contains(&total), "{total}");
    }

    #[test]
    fn text_with_return_and_backspace() {
        let mut t = Translator::default();
        let a = t.translate(&InputEvent::Text { text: "Hé\n\u{8}😀".into() }, R);
        assert_eq!(a, vec![
            Action::Unicode(vec![0x48, 0xE9]),
            Action::Keys(vec![(VK_RETURN, false, true), (VK_RETURN, false, false)]),
            Action::Keys(vec![(VK_BACK, false, true), (VK_BACK, false, false)]),
            Action::Unicode(vec![0xD83D, 0xDE00]),
        ]);
    }

    #[test]
    fn command_can_be_the_windows_key_and_space_can_search() {
        let mut k = Keys { map: KeyMap { command_win: true, space: SpaceAction::Search }, ..Default::default() };
        assert_eq!(k.key(0x06, true, COMMAND), vec![(VK_LWIN, true, true), (0x43, false, true)], "⌘C is Win+C");
        assert_eq!(k.key(0x06, false, COMMAND), vec![(0x43, false, false), (VK_LWIN, true, false)], "and lets go");
        assert_eq!(k.key(0x2C, true, COMMAND), vec![(VK_LWIN, true, true), (0x53, false, true), (0x53, false, false), (VK_LWIN, true, false)], "⌘Space is Win+S");
        let mut plain = Keys { map: KeyMap { command_win: false, space: SpaceAction::Keys }, ..Default::default() };
        assert_eq!(plain.key(0x2C, true, COMMAND), vec![(VK_LCONTROL, false, true), (0x20, false, true)], "⌘Space as plain keys: Ctrl+Space");
    }

    #[test]
    fn typing_keys_go_by_position() {
        assert_eq!(us_scan_code(0x59), Some(0x15), "Y on a US keyboard");
        assert_eq!(us_scan_code(0x5A), Some(0x2C), "Z");
        assert_eq!(us_scan_code(0x31), Some(0x02));
        assert_eq!(us_scan_code(0x30), Some(0x0B));
        assert_eq!(us_scan_code(VK_LCONTROL), None, "modifiers go by meaning");
        assert_eq!(us_scan_code(0x26), None, "arrows too");
    }

    #[test]
    fn touch_and_pen_modes() {
        const R: Rect = Rect { left: 0, top: 0, width: 1001, height: 1001 };
        let p = |a: PointerAction| InputEvent::Pointer { action: a, x: 0.5, y: 0.25 };
        let mut t = Translator { mode: PointerMode::Touch, ..Default::default() };
        assert_eq!(t.translate(&p(PointerAction::Move), R), vec![Action::MoveTo(500, 250)], "a finger has no hover");
        assert_eq!(t.translate(&p(PointerAction::LeftDown), R), vec![Action::Contact { pen: false, x: 500, y: 250, phase: Phase::Down }]);
        assert_eq!(t.translate(&p(PointerAction::Move), R), vec![Action::Contact { pen: false, x: 500, y: 250, phase: Phase::Move }]);
        assert_eq!(t.release(), vec![Action::Contact { pen: false, x: 0, y: 0, phase: Phase::Up }], "a device leaving lifts the finger");
        assert_eq!(t.translate(&p(PointerAction::RightDown), R)[1], Action::Button { right: true, down: true }, "right clicks stay the mouse's");
        let mut pen = Translator { mode: PointerMode::Pen, ..Default::default() };
        assert_eq!(pen.translate(&p(PointerAction::Move), R), vec![Action::Contact { pen: true, x: 500, y: 250, phase: Phase::Hover }], "a pen hovers");
        pen.translate(&p(PointerAction::LeftDown), R);
        assert_eq!(pen.translate(&p(PointerAction::LeftUp), R), vec![Action::Contact { pen: true, x: 500, y: 250, phase: Phase::Up }]);
    }

    #[test]
    fn the_pencil_draws_with_pressure_and_tilt() {
        const R: Rect = Rect { left: 100, top: 0, width: 1001, height: 1001 };
        let msg = |json: &str| serde_json::from_str::<p::PenInput>(json).unwrap();
        let pen = |x, y, phase, pressure, tilt| Action::Pen { x, y, phase, ink: Ink { pressure, tilt } };
        let mut pencil = Pencil::default();
        // Upright, then leaning 45° to the right, then 45° toward the person.
        assert_eq!(pencil.take(&msg(r#"{"phase":"hover","samples":[{"x":0.5,"y":0.5,"alt":1.5708,"az":0}]}"#), 1, R), vec![pen(600, 500, Phase::Hover, 0, (0, 0))]);
        assert_eq!(pencil.take(&msg(r#"{"phase":"down","samples":[{"x":0.5,"y":0.5,"p":0,"alt":0.7854,"az":0}]}"#), 1, R), vec![pen(600, 500, Phase::Down, 1, (45, 0))], "touching is never 0");
        let moved = pencil.take(&msg(r#"{"phase":"move","samples":[{"x":0.6,"y":0.5,"p":0.25,"alt":0.7854,"az":1.5708,"t":4.2},{"x":0.7,"y":0.5,"p":1,"alt":0,"az":3.1416,"t":8.4}]}"#), 1, R);
        assert_eq!(moved, vec![pen(700, 500, Phase::Move, 256, (0, 45)), pen(800, 500, Phase::Move, 1024, (-90, 0))], "every sample, in order");
        assert!(pencil.take(&msg(r#"{"phase":"down","samples":[{"x":0,"y":0}]}"#), 2, R).is_empty(), "another iPad waits its turn");
        assert_eq!(pencil.take(&msg(r#"{"phase":"up","samples":[{"x":0.7,"y":0.6}]}"#), 1, R), vec![pen(800, 600, Phase::Up, 0, (0, 0))]);
        assert!(pencil.take(&msg(r#"{"phase":"leave"}"#), 1, R).is_empty(), "already gone");
        // Nothing stays held: a device leaving mid-stroke, a lost lift, a hover that ends.
        let down = msg(r#"{"phase":"down","samples":[{"x":0,"y":0,"p":0.5}]}"#);
        pencil.take(&down, 1, R);
        assert_eq!(pencil.left(1), vec![pen(100, 0, Phase::Up, 0, (0, 0))]);
        pencil.take(&down, 1, R);
        let hover = msg(r#"{"phase":"hover","samples":[{"x":0,"y":0}]}"#);
        assert_eq!(pencil.take(&hover, 1, R), vec![pen(100, 0, Phase::Up, 0, (0, 0)), pen(100, 0, Phase::Hover, 0, (0, 0))]);
        assert_eq!(pencil.leave(), vec![pen(100, 0, Phase::Away, 0, (0, 0))]);
        assert!(pencil.leave().is_empty());
        // Messages Sill says to skip.
        for bad in [r#"{"phase":"squeeze"}"#, r#"{"phase":"move","samples":[]}"#, r#"{"phase":"down"}"#] {
            assert!(pencil.take(&msg(bad), 1, R).is_empty(), "{bad}");
        }
        let lock: InputEvent = serde_json::from_slice(&down.as_pointer().unwrap()).unwrap();
        assert_eq!(lock, InputEvent::Pointer { action: PointerAction::LeftDown, x: 0.0, y: 0.0 }, "a plain click for the lock screen");
    }

    #[test]
    fn a_finger_or_pen_held_still_stays_down() {
        let touch = |phase| Action::Contact { pen: false, x: 5, y: 6, phase };
        let mut h = Held::default();
        assert_eq!(h.due(), None, "nothing down, nothing to say");
        h.note(&touch(Phase::Down), 1.0);
        assert!(h.tick(1.01).is_empty(), "not yet");
        assert_eq!(h.tick(1.06), vec![touch(Phase::Move)], "said again, as a move, never a second press");
        assert!(h.tick(1.07).is_empty());
        assert_eq!(h.tick(1.2), vec![touch(Phase::Move)]);
        h.note(&Action::MoveTo(1, 1), 1.2);
        assert!(h.due().is_some(), "the mouse doesn't lift it");
        h.note(&touch(Phase::Up), 1.3);
        assert_eq!((h.due(), h.tick(9.0)), (None, vec![]), "lifted: quiet");
    }

    #[test]
    fn gestures_follow_settings() {
        let mut chosen = std::collections::BTreeMap::new();
        assert_eq!(gesture_strokes_with("pinch", &chosen), gesture_strokes("pinch"), "unchanged: the default");
        chosen.insert("pinch".to_string(), "screenshot".to_string());
        assert_eq!(gesture_strokes_with("pinch", &chosen), vec![(VK_LWIN, true, true), (VK_LSHIFT, false, true), (0x53, false, true), (0x53, false, false), (VK_LSHIFT, false, false), (VK_LWIN, true, false)]);
        chosen.insert("pinch".to_string(), "none".to_string());
        assert!(gesture_strokes_with("pinch", &chosen).is_empty());
        for (a, _) in GESTURE_ACTIONS {
            assert!(*a == "none" || !action_strokes(a).is_empty(), "{a} does something");
        }
    }

}
