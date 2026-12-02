//! Sill's settings window, from its menu: the choices that live on this PC (the iPad's own Settings
//! panel has the picture's quality and frame rate). Each change is saved when Save is pressed and
//! takes effect at once.

use crate::i18n::t;

#[cfg_attr(not(windows), allow(dead_code))]
/// One line of the window.
enum Row {
    Heading(String),
    Check { key: &'static str, label: String, on: bool },
    Choice { key: String, label: String, options: Vec<(String, String)>, current: String },
    Note(String),
}

#[cfg_attr(not(windows), allow(dead_code))]
fn rows() -> (Vec<Row>, Vec<Row>) {
    let p = crate::prefs::get();
    let opt = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), t(b))).collect::<Vec<_>>();
    let mut languages = vec![("auto".to_string(), t("The same as Windows"))];
    languages.extend(crate::i18n::LANGUAGES.iter().map(|(c, n)| (c.to_string(), n.to_string())));
    let left = vec![
        Row::Heading(t("General")),
        Row::Check { key: "startup", label: t("Start Sill when I sign in to Windows"), on: startup::enabled() },
        Row::Check { key: "keep_awake", label: t("Keep the PC awake while a device is connected"), on: p.keep_awake },
        Row::Check { key: "notify_connect", label: t("Show a notification when a device connects"), on: p.notify_connect },
        Row::Choice { key: "language".into(), label: t("Language"), options: languages, current: p.language.clone() },
        Row::Heading(t("Picture")),
        Row::Check { key: "show_pointer", label: t("Show the PC's mouse pointer in the picture"), on: p.show_pointer },
        Row::Note(t("Quality and frame rate are in Sill’s Settings on the iPad.")),
        Row::Heading(t("Updates")),
        Row::Check { key: "auto_update", label: t("Update automatically while no device is connected"), on: p.auto_update },
        Row::Check { key: "beta", label: t("Get test versions before everyone else"), on: p.beta },
        Row::Heading(t("Lock screen")),
        Row::Check { key: "lock_screen", label: t("Show the lock screen and Windows' permission prompts"), on: p.lock_screen },
        Row::Note(t("Needs Windows' permission once, to install Sill's helper.")),
    ];
    let mut right = vec![
        Row::Heading(t("Controls")),
        Row::Choice { key: "touch_mode".into(), label: t("Taps and Apple Pencil act as"), options: opt(&[("mouse", "A mouse"), ("touch", "Touch"), ("pen", "A pen")]), current: p.touch_mode.clone() },
        Row::Choice { key: "command_key".into(), label: t("The Command key acts as"), options: opt(&[("ctrl", "Ctrl"), ("win", "The Windows key")]), current: p.command_key.clone() },
        Row::Choice { key: "command_space".into(), label: t("Command-Space opens"), options: opt(&[("start", "Start"), ("search", "Search"), ("none", "Nothing (Ctrl+Space)")]), current: p.command_space.clone() },
        Row::Heading(t("Trackpad gestures")),
    ];
    for (g, label) in crate::input::GESTURES {
        let current = p.gestures.get(*g).cloned().unwrap_or_else(|| crate::input::default_gesture_action(g).to_string());
        right.push(Row::Choice { key: format!("gesture:{g}"), label: t(label), options: opt(crate::input::GESTURE_ACTIONS), current });
    }
    (left, right)
}

#[cfg_attr(not(windows), allow(dead_code))]
/// What Save does with one row's value.
fn apply(key: &str, value: &str) {
    let on = value == "1";
    if key == "startup" {
        if let Err(e) = startup::set(on) {
            crate::warn!("Couldn't change starting with Windows: {e}");
        }
        return;
    }
    // The helper needs Windows' permission to go in or out: the setting changes only if it did.
    if key == "lock_screen" && on != crate::prefs::get().lock_screen && !crate::secure::set_enabled(on) {
        return;
    }
    crate::prefs::update(|p| match key {
        "keep_awake" => p.keep_awake = on,
        "notify_connect" => p.notify_connect = on,
        "show_pointer" => p.show_pointer = on,
        "auto_update" => p.auto_update = on,
        "beta" => p.beta = on,
        "lock_screen" => p.lock_screen = on,
        "language" => p.language = value.into(),
        "touch_mode" => p.touch_mode = value.into(),
        "command_key" => p.command_key = value.into(),
        "command_space" => p.command_space = value.into(),
        k => {
            if let Some(g) = k.strip_prefix("gesture:") {
                p.gestures.insert(g.into(), value.into());
            }
        }
    });
}

/// Starting with Windows: the person's own Run entry, which the installer's option writes too.
pub mod startup {
    #[cfg(windows)]
    const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    #[cfg(windows)]
    const NAME: &str = "Sill for Windows";

    pub fn enabled() -> bool {
        #[cfg(windows)]
        return crate::support::registry(false, KEY, NAME).is_some();
        #[allow(unreachable_code)]
        false
    }

    pub fn set(on: bool) -> Result<(), String> {
        #[cfg(windows)]
        unsafe {
            use windows::core::HSTRING;
            use windows::Win32::System::Registry::*;
            if on {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                let value: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
                let bytes = std::slice::from_raw_parts(value.as_ptr() as *const u8, value.len() * 2);
                return RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(KEY), &HSTRING::from(NAME), REG_SZ.0, Some(bytes.as_ptr() as *const _), bytes.len() as u32).ok().map_err(|e| e.to_string());
            }
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(KEY), &HSTRING::from(NAME));
            return if r.is_ok() || r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(format!("{r:?}")) };
        }
        #[allow(unreachable_code)]
        {
            let _ = on;
            Err("only on Windows".into())
        }
    }
}

#[cfg(windows)]
pub fn show() {
    imp::show();
}

#[cfg(not(windows))]
pub fn show() {}

#[cfg(windows)]
mod imp {
    use super::{apply, rows, t, Row};
    use std::sync::Mutex;
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const COLUMN: i32 = 400;
    const ROW: i32 = 30;
    const FIRST_ID: i32 = 1000;
    /// The window's controls: (id, row key, is a check box, the choices' values).
    static CONTROLS: Mutex<Vec<(i32, String, bool, Vec<String>)>> = Mutex::new(Vec::new());
    static OPEN: Mutex<bool> = Mutex::new(false);

    fn scale(v: i32) -> i32 {
        v * unsafe { GetDpiForSystem() } as i32 / 96
    }

    unsafe fn font(bold: bool) -> HFONT {
        CreateFontW(-scale(15), 0, 0, 0, if bold { 600 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, 0, w!("Segoe UI"))
    }

    unsafe fn save(h: HWND) {
        for (id, key, check, values) in CONTROLS.lock().unwrap().iter() {
            let Ok(c) = GetDlgItem(h, *id) else { continue };
            let value = if *check {
                if SendMessageW(c, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 { "1".to_string() } else { "0".to_string() }
            } else {
                let i = SendMessageW(c, CB_GETCURSEL, WPARAM(0), LPARAM(0)).0;
                match values.get(i.max(0) as usize) {
                    Some(v) => v.clone(),
                    None => continue,
                }
            };
            apply(key, &value);
        }
        crate::say!("Settings saved.");
    }

    unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_COMMAND => {
                let id = (wp.0 & 0xFFFF) as i32;
                if id == IDOK.0 {
                    save(h);
                    let _ = DestroyWindow(h);
                } else if id == IDCANCEL.0 {
                    let _ = DestroyWindow(h);
                }
                LRESULT(0)
            }
            WM_CTLCOLORSTATIC => LRESULT(GetStockObject(WHITE_BRUSH).0 as isize),
            WM_CLOSE => {
                let _ = DestroyWindow(h);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }

    pub fn show() {
        {
            let mut open = OPEN.lock().unwrap();
            if *open {
                return; // already open
            }
            *open = true;
        }
        unsafe { run() };
        *OPEN.lock().unwrap() = false;
    }

    unsafe fn run() {
        let Ok(module) = GetModuleHandleW(PCWSTR::null()) else { return };
        let instance: HINSTANCE = module.into();
        let class = w!("SillSettings");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: class, hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        let _ = RegisterClassW(&wc);
        let (left, right) = rows();
        let tall = left.len().max(right.len()) as i32;
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        let mut r = RECT { left: 0, top: 0, right: scale(COLUMN * 2 + 72), bottom: scale(24 + tall * ROW + 70) };
        let _ = AdjustWindowRect(&mut r, style, false);
        let (w, ht) = (r.right - r.left, r.bottom - r.top);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), class, &HSTRING::from(t("Sill for Windows settings")), style, (sw - w) / 2, ((sh - ht) / 3).max(0), w, ht, None, None, instance, None) else { return };
        let (normal, bold) = (font(false), font(true));
        let mut controls = Vec::new();
        let mut id = FIRST_ID;
        let make = |class: PCWSTR, text: &str, style: WINDOW_STYLE, x: i32, y: i32, cw: i32, ch: i32, cid: i32, f: HFONT| {
            let c = CreateWindowExW(WINDOW_EX_STYLE(0), class, &HSTRING::from(text), WS_CHILD | WS_VISIBLE | style, scale(x), scale(y), scale(cw), scale(ch), h, HMENU(cid as isize as *mut _), instance, None).unwrap_or_default();
            SendMessageW(c, WM_SETFONT, WPARAM(f.0 as usize), LPARAM(1));
            c
        };
        for (col, list) in [(0, &left), (1, &right)] {
            let x = 24 + col * (COLUMN + 24);
            for (i, row) in list.iter().enumerate() {
                let y = 16 + i as i32 * ROW;
                match row {
                    Row::Heading(text) => {
                        make(w!("STATIC"), text, WINDOW_STYLE(0), x, y + 6, COLUMN, 22, 0, bold);
                    }
                    Row::Note(text) => {
                        make(w!("STATIC"), text, WINDOW_STYLE(0), x + 20, y + 2, COLUMN - 20, 26, 0, normal);
                    }
                    Row::Check { key, label, on } => {
                        let c = make(w!("BUTTON"), label, WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32), x, y + 4, COLUMN, 22, id, normal);
                        SendMessageW(c, BM_SETCHECK, WPARAM(*on as usize), LPARAM(0));
                        controls.push((id, key.to_string(), true, vec![]));
                        id += 1;
                    }
                    Row::Choice { key, label, options, current } => {
                        make(w!("STATIC"), label, WINDOW_STYLE(0), x, y + 7, COLUMN / 2 - 8, 22, 0, normal);
                        let c = make(w!("COMBOBOX"), "", WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32), x + COLUMN / 2, y + 2, COLUMN / 2, 300, id, normal);
                        for (_, words) in options {
                            let wide: Vec<u16> = words.encode_utf16().chain([0]).collect();
                            SendMessageW(c, CB_ADDSTRING, WPARAM(0), LPARAM(wide.as_ptr() as isize));
                        }
                        let at = options.iter().position(|(v, _)| v == current).unwrap_or(0);
                        SendMessageW(c, CB_SETCURSEL, WPARAM(at), LPARAM(0));
                        controls.push((id, key.clone(), false, options.iter().map(|(v, _)| v.clone()).collect()));
                        id += 1;
                    }
                }
            }
        }
        let by = 16 + tall * ROW + 14;
        let total = COLUMN * 2 + 72;
        make(w!("BUTTON"), &t("Save"), WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32), total - 24 - 220, by, 104, 32, IDOK.0, normal);
        make(w!("BUTTON"), &t("Cancel"), WS_TABSTOP, total - 24 - 104, by, 104, 32, IDCANCEL.0, normal);
        *CONTROLS.lock().unwrap() = controls;
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(h);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if !IsDialogMessageW(h, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let _ = DeleteObject(normal);
        let _ = DeleteObject(bold);
    }
}
