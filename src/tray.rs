//! Sill's icon by the clock, instead of a console window: its menu is where everything lives
//! (pairing, devices, settings, the picture check, updates, the log, Maddie's note, quitting), it
//! says when a device connects, and while one is connected it keeps the PC awake if asked to.

use crate::server::Host;
use std::sync::Arc;

/// What the menu needs: the host, and the program's arguments (an update restarts with them).
pub struct Ctx {
    pub host: Arc<Host>,
    pub args: Vec<String>,
}

#[cfg(windows)]
mod imp {
    use super::Ctx;
    use crate::i18n::t;
    use crate::notice::{show, Notice};
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::HBRUSH;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Power::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const CALLBACK: u32 = WM_APP + 10;
    /// From a second copy of Sill (someone opened it again): show the pairing window.
    pub const SHOW_PAIR: u32 = WM_APP + 11;
    const ICON_ID: u32 = 1;
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static CTX: OnceLock<Ctx> = OnceLock::new();
    static ICON_16: &[u8] = include_bytes!("../assets/tray-16.png");
    static ICON_32: &[u8] = include_bytes!("../assets/tray-32.png");
    static EVENTS: Mutex<Option<std::sync::mpsc::Receiver<crate::server::HubEvent>>> = Mutex::new(None);

    fn ctx() -> &'static Ctx {
        CTX.get().expect("tray context")
    }

    fn hwnd() -> HWND {
        HWND(WINDOW.load(Ordering::SeqCst) as *mut _)
    }

    fn wide<const N: usize>(s: &str) -> [u16; N] {
        let mut out = [0u16; N];
        for (i, c) in s.encode_utf16().take(N - 1).enumerate() {
            out[i] = c;
        }
        out
    }

    fn icon() -> HICON {
        let big = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() } > 120;
        let (bytes, size) = if big { (ICON_32, 32) } else { (ICON_16, 16) };
        unsafe { CreateIconFromResourceEx(bytes, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR) }.unwrap_or_default()
    }

    fn base(h: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: ICON_ID, ..Default::default() }
    }

    fn tooltip() -> String {
        let n = ctx().host.hub.client_count();
        match n {
            0 => t("Sill for Windows"),
            1 => t("Sill for Windows: 1 device connected"),
            n => t("Sill for Windows: {n} devices connected").replace("{n}", &n.to_string()),
        }
    }

    fn add_icon(h: HWND) {
        let mut nid = base(h);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        nid.uCallbackMessage = CALLBACK;
        nid.hIcon = icon();
        nid.szTip = wide(&tooltip());
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
        }
    }

    /// Takes the icon away (quitting, or an update restarting Sill), so no dead icon lingers.
    pub fn remove_icon() {
        let h = hwnd();
        if !h.0.is_null() {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &base(h));
            }
        }
    }

    /// A notification by the clock.
    pub fn balloon(title: &str, text: &str) {
        let mut nid = base(hwnd());
        nid.uFlags = NIF_INFO;
        nid.szInfoTitle = wide(title);
        nid.szInfo = wide(text);
        nid.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
        nid.hBalloonIcon = icon();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn tick(h: HWND) {
        let c = ctx();
        let connected = c.host.hub.client_count();
        // Keep awake: asked every second from this one thread, as Windows wants.
        let state = if connected > 0 && crate::prefs::get().keep_awake { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
        unsafe {
            SetThreadExecutionState(state);
        }
        let mut nid = base(h);
        nid.uFlags = NIF_TIP | NIF_SHOWTIP;
        nid.szTip = wide(&tooltip());
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
        let events: Vec<_> = EVENTS.lock().unwrap().as_ref().map(|r| r.try_iter().collect()).unwrap_or_default();
        for e in events {
            match e {
                crate::server::HubEvent::Connected(name) if crate::prefs::get().notify_connect => {
                    balloon(&t("Device connected"), &t("{name} is now connected to this PC.").replace("{name}", &name));
                }
                _ => {}
            }
        }
    }

    // Menu command IDs.
    const DISCONNECT: usize = 100;
    const UNPAIR: usize = 200;
    const UNPAIR_ALL: usize = 299;
    const PAIR: usize = 300;
    const PRIVATE: usize = 301;
    const CHECK: usize = 302;
    const SETTINGS: usize = 303;
    const UPDATES: usize = 304;
    const GO_BACK: usize = 305;
    const SEND_LOG: usize = 306;
    const ABOUT: usize = 307;
    const QUIT: usize = 308;
    const SHOW_LOG: usize = 309;

    unsafe fn item(m: HMENU, id: usize, text: &str, enabled: bool) {
        let flags = if enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
        let _ = AppendMenuW(m, flags, id, &HSTRING::from(text));
    }

    unsafe fn menu(h: HWND) {
        let c = ctx();
        let m = CreatePopupMenu().unwrap_or_default();
        item(m, 0, &t("Sill for Windows {v}").replace("{v}", crate::update::VERSION), false);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let connected = c.host.hub.connected();
        let paired = c.host.trust.list();
        let devices = CreatePopupMenu().unwrap_or_default();
        if connected.is_empty() {
            item(devices, 0, &t("No device is connected"), false);
        }
        for (i, (_, name, _)) in connected.iter().enumerate().take(50) {
            item(devices, DISCONNECT + i, &t("Disconnect {name}").replace("{name}", name), true);
        }
        let _ = AppendMenuW(devices, MF_SEPARATOR, 0, None);
        if paired.is_empty() {
            item(devices, 0, &t("Nothing is paired yet"), false);
        }
        for (i, (_, name)) in paired.iter().enumerate().take(50) {
            item(devices, UNPAIR + i, &t("Unpair {name}…").replace("{name}", name), true);
        }
        if paired.len() > 1 {
            item(devices, UNPAIR_ALL, &t("Unpair every device…"), true);
        }
        let label = if connected.is_empty() { t("Devices") } else { t("Devices ({n})").replace("{n}", &connected.len().to_string()) };
        let _ = AppendMenuW(m, MF_POPUP, devices.0 as usize, &HSTRING::from(label));
        item(m, PAIR, &t("Pair an iPad or iPhone…"), true);
        if c.host.hub.network_public.load(Ordering::SeqCst) {
            item(m, PRIVATE, &t("Make this network Private"), true);
        }
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        item(m, CHECK, &t("Check the picture"), true);
        item(m, SETTINGS, &t("Settings…"), true);
        item(m, UPDATES, &t("Check for updates"), true);
        item(m, GO_BACK, &t("Go back to the last version…"), true);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        item(m, SEND_LOG, &t("Send my log…"), true);
        item(m, SHOW_LOG, &t("Show the log"), true);
        item(m, ABOUT, &t("About Maddie"), true);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        item(m, QUIT, &t("Quit Sill"), true);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(h); // without it, the menu wouldn't close when clicking elsewhere
        let chosen = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, p.x, p.y, 0, h, None).0 as usize;
        let _ = PostMessageW(h, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        run(chosen, &connected, &paired);
    }

    fn confirm(title: &str, words: &str, yes: &str) -> bool {
        show(Notice { title: title.into(), heading: None, paragraphs: vec![words.into()], signature: false, footer: None, buttons: vec![yes.into(), t("Cancel")] }) == Some(0)
    }

    fn tell(title: &str, words: String) {
        show(Notice { title: title.into(), heading: None, paragraphs: vec![words], signature: false, footer: None, buttons: vec![t("OK")] });
    }

    fn run(chosen: usize, connected: &[(u64, String, [u8; 32])], paired: &[([u8; 32], String)]) {
        let c = ctx();
        let host = c.host.clone();
        let args = c.args.clone();
        match chosen {
            0 => {}
            i if (DISCONNECT..DISCONNECT + 50).contains(&i) => {
                if let Some((id, name, _)) = connected.get(i - DISCONNECT) {
                    host.hub.disconnect(*id, &t("This PC disconnected you. Tap the PC to connect again."));
                    crate::say!("Disconnected {name}.");
                }
            }
            i if (UNPAIR..UNPAIR + 50).contains(&i) => {
                if let Some((fp, name)) = paired.get(i - UNPAIR).cloned() {
                    std::thread::spawn(move || {
                        if confirm(&t("Unpair"), &t("Unpair {name}? It can pair again later with a new code.").replace("{name}", &name), &t("Unpair")) {
                            host.hub.disconnect_device(&fp, &t("This PC unpaired you. To use it again, pair with a new code."));
                            match host.trust.remove(&fp) {
                                Ok(()) => crate::say!("Unpaired {name}."),
                                Err(e) => crate::warn!("Couldn't unpair {name}: {e}"),
                            }
                        }
                    });
                }
            }
            UNPAIR_ALL => {
                std::thread::spawn(move || {
                    if confirm(&t("Unpair"), &t("Unpair every iPad and iPhone? Each one can pair again later with a new code."), &t("Unpair all")) {
                        for (fp, _) in host.trust.list() {
                            host.hub.disconnect_device(&fp, &t("This PC unpaired you. To use it again, pair with a new code."));
                        }
                        match host.trust.clear() {
                            Ok(()) => crate::say!("Unpaired every device."),
                            Err(e) => crate::warn!("Couldn't unpair: {e}"),
                        }
                    }
                });
            }
            PAIR => crate::pair_window::bring_up(),
            PRIVATE => {
                std::thread::spawn(move || {
                    match crate::net::make_private() {
                        Ok(()) => {
                            host.hub.network_public.store(crate::net::network_is_public() == Some(true), Ordering::SeqCst);
                            tell(&t("Network"), t("This network is Private now. Your iPad can find this PC."));
                        }
                        Err(e) => tell(&t("Network"), t("The network wasn’t changed: {why}.").replace("{why}", &e)),
                    }
                });
            }
            CHECK => {
                std::thread::spawn(move || {
                    let (_, words) = crate::video::check_picture(&host.hub);
                    tell(&t("Check the picture"), words);
                });
            }
            SETTINGS => {
                std::thread::spawn(crate::settings::show);
            }
            UPDATES => crate::update::check_now(host.hub.clone(), args),
            GO_BACK => crate::update::go_back(host.hub.clone(), args),
            SEND_LOG => {
                std::thread::spawn(crate::support::send_log);
            }
            SHOW_LOG => {
                if let Some(p) = crate::log::path() {
                    let _ = std::process::Command::new("notepad").arg(p).spawn();
                }
            }
            ABOUT => {
                std::thread::spawn(crate::support::show_note);
            }
            QUIT => {
                crate::say!("Quitting, from the menu.");
                host.hub.send_all(crate::protocol::json_message(crate::protocol::kind::GOODBYE, &crate::protocol::Goodbye { reason: "quit".into(), message: None, reconnect: None }));
                remove_icon();
                std::thread::sleep(std::time::Duration::from_millis(300));
                std::process::exit(0);
            }
            _ => {}
        }
    }

    unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
        let created = *TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
        match m {
            CALLBACK => {
                let event = (lp.0 & 0xFFFF) as u32;
                // NIN_KEYSELECT is NIN_SELECT | NINF_KEY (Enter on the icon).
                if event == WM_CONTEXTMENU || event == NIN_SELECT || event == NIN_SELECT | 1 {
                    menu(h);
                }
                LRESULT(0)
            }
            SHOW_PAIR => {
                crate::pair_window::bring_up();
                LRESULT(0)
            }
            WM_TIMER => {
                tick(h);
                LRESULT(0)
            }
            // Explorer restarted: the icon has to be added again.
            x if x == created && created != 0 => {
                add_icon(h);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }

    /// The tray window's title, by port, so a second copy finds this one (and tests' copies don't).
    pub fn title(port: u16) -> String {
        format!("Sill for Windows {port}")
    }

    pub fn start(c: Ctx) {
        let (tx, rx) = std::sync::mpsc::channel();
        *c.host.hub.events.lock().unwrap() = Some(tx);
        *EVENTS.lock().unwrap() = Some(rx);
        let port = c.host.port;
        let _ = CTX.set(c);
        // Whether Windows calls the network Public, for the menu: now, then every two minutes.
        std::thread::spawn(move || loop {
            if let Some(public) = crate::net::network_is_public() {
                ctx().host.hub.network_public.store(public, Ordering::SeqCst);
            }
            std::thread::sleep(std::time::Duration::from_secs(120));
        });
        std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || unsafe {
                let Ok(module) = GetModuleHandleW(PCWSTR::null()) else { return };
                let instance: HINSTANCE = module.into();
                let class = w!("SillTray");
                let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance, lpszClassName: class, hbrBackground: HBRUSH::default(), ..Default::default() };
                let _ = RegisterClassW(&wc);
                let title = HSTRING::from(title(port));
                let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), class, &title, WS_OVERLAPPED, 0, 0, 0, 0, None, None, instance, None) else {
                    crate::warn!("The icon by the clock couldn't be made.");
                    return;
                };
                WINDOW.store(h.0 as isize, Ordering::SeqCst);
                add_icon(h);
                SetTimer(h, 1, 1000, None);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .expect("tray thread");
    }

    /// Whether a copy of Sill on this port is running.
    pub fn running(port: u16) -> bool {
        unsafe { FindWindowW(w!("SillTray"), &HSTRING::from(title(port))).is_ok_and(|h| !h.0.is_null()) }
    }

    /// Another copy of Sill on this port is running: tell it to show its pairing window.
    pub fn signal_running(port: u16) -> bool {
        unsafe {
            match FindWindowW(w!("SillTray"), &HSTRING::from(title(port))) {
                Ok(h) if !h.0.is_null() => PostMessageW(h, SHOW_PAIR, WPARAM(0), LPARAM(0)).is_ok(),
                _ => false,
            }
        }
    }
}

#[cfg(windows)]
pub use imp::{balloon, remove_icon, running, signal_running, start};

#[cfg(not(windows))]
pub fn start(_: Ctx) {}
#[cfg(not(windows))]
pub fn remove_icon() {}
#[cfg(not(windows))]
pub fn balloon(_: &str, _: &str) {}
#[cfg(not(windows))]
pub fn signal_running(_: u16) -> bool {
    false
}
#[cfg(not(windows))]
pub fn running(_: u16) -> bool {
    false
}
