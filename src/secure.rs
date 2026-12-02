//! The lock screen and Windows' permission prompts on the device. Windows draws those on its secure
//! desktop, which only a program running with Windows' own permissions (SYSTEM) can see. So, when
//! the setting is on, Sill installs a small service (with the person's permission, once). The
//! service keeps a helper running in the person's session; while the secure desktop is up and a
//! device is watching, the helper captures it and sends the picture to the person's own Sill over a
//! private pipe, which passes it to the devices as usual.
//!
//! Safety, decided with care:
//! - The service and helper run only from Program Files (copied there when the setting is turned
//!   on), which only administrators can change. Run from a person's own folder, any program could
//!   swap the file and get SYSTEM.
//! - The pipe accepts only SYSTEM and the person's own account, and only the first instance.
//! - The helper types and clicks only on the lock screen, which still needs the PC's password. On a
//!   permission prompt it only shows the picture: any program running as the person could pretend to
//!   be Sill on the pipe, and clicking Yes for it would let it give itself administrator rights.

use crate::protocol::{self as p, Header, HEADER_LEN};
use std::io::{Read, Write};
#[cfg_attr(not(windows), allow(unused_imports))]
use std::sync::atomic::{AtomicBool, Ordering};

/// Pipe-only kinds, helper to Sill: the secure desktop is showing / gone. Sill to helper: whether
/// a device is watching (payload 1 or 0).
pub const ACTIVE: u8 = 200;
pub const INACTIVE: u8 = 201;
pub const WANTED: u8 = 202;
/// The most one pipe message may announce: a keyframe is a couple of megabytes.
const MAX_PIPE: usize = 32 << 20;

/// This process is the helper (capture and input attach to whatever desktop is showing).
pub static IN_HELPER: AtomicBool = AtomicBool::new(false);

pub fn write_msg(w: &mut impl Write, kind: u8, keyframe: bool, payload: &[u8]) -> std::io::Result<()> {
    w.write_all(&p::message(kind, p::now(), keyframe, payload))
}

pub fn read_msg(r: &mut impl Read) -> std::io::Result<(Header, Vec<u8>)> {
    let mut h = [0u8; HEADER_LEN];
    r.read_exact(&mut h)?;
    let header = Header::parse(&h);
    if header.payload_len > MAX_PIPE {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "a pipe message was too long"));
    }
    let mut payload = vec![0u8; header.payload_len];
    r.read_exact(&mut payload)?;
    Ok((header, payload))
}

/// Whether the helper may type and click: only on the lock screen, never on a permission prompt.
pub fn input_allowed(secure_desktop_up: bool, session_locked: bool) -> bool {
    secure_desktop_up && session_locked
}

#[cfg(windows)]
mod imp {
    use super::*;
    use crate::server::Hub;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use windows::core::{w, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::*;
    use windows::Win32::Security::Authorization::*;
    use windows::Win32::Security::*;
    use windows::Win32::Storage::FileSystem::*;
    use windows::Win32::System::Pipes::*;
    use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
    use windows::Win32::System::Services::*;
    use windows::Win32::System::StationsAndDesktops::*;
    use windows::Win32::System::Threading::*;

    const SERVICE: &str = "SillSecure";

    fn pipe_name(session: u32) -> String {
        format!(r"\\.\pipe\SillSecure-{session}")
    }

    fn session() -> u32 {
        let mut s = 0u32;
        unsafe {
            let _ = windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(GetCurrentProcessId(), &mut s);
        }
        s
    }

    /// Where the helper lives: under Program Files, which only administrators can change.
    fn helper_path() -> std::path::PathBuf {
        let base = std::env::var("ProgramW6432").or_else(|_| std::env::var("ProgramFiles")).unwrap_or_else(|_| r"C:\Program Files".into());
        std::path::Path::new(&base).join("Sill for Windows").join("Helper").join("SillSecure.exe")
    }

    // ---- Turning it on and off (from the settings window; Windows asks for permission) --------

    /// Runs this program elevated with `arg` and waits: true if it worked.
    fn elevated(arg: &str) -> bool {
        use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
        unsafe {
            let Ok(exe) = std::env::current_exe() else { return false };
            let file = HSTRING::from(exe.as_os_str());
            let params = HSTRING::from(arg);
            let mut info = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOCLOSEPROCESS,
                lpVerb: w!("runas"),
                lpFile: PCWSTR(file.as_ptr()),
                lpParameters: PCWSTR(params.as_ptr()),
                nShow: 0,
                ..Default::default()
            };
            if ShellExecuteExW(&mut info).is_err() {
                return false;
            }
            let _ = WaitForSingleObject(info.hProcess, 60_000);
            let mut code = 1u32;
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
            code == 0
        }
    }

    pub fn set_enabled(on: bool) -> bool {
        let ok = elevated(if on { "--install-service" } else { "--uninstall-service" });
        if ok {
            crate::say!("The lock screen helper is {}.", if on { "installed" } else { "removed" });
        } else {
            crate::warn!("The lock screen helper wasn't {} (Windows' permission may have been declined).", if on { "installed" } else { "removed" });
        }
        ok
    }

    unsafe fn remove_service(scm: SC_HANDLE) {
        if let Ok(s) = OpenServiceW(scm, &HSTRING::from(SERVICE), SERVICE_ALL_ACCESS) {
            let mut status = SERVICE_STATUS::default();
            let _ = ControlService(s, SERVICE_CONTROL_STOP, &mut status);
            for _ in 0..50 {
                if QueryServiceStatus(s, &mut status).is_err() || status.dwCurrentState == SERVICE_STOPPED {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = DeleteService(s);
            let _ = CloseServiceHandle(s);
        }
    }

    /// `--install-service`, run elevated: the helper copied to Program Files, and its service.
    pub fn install_service() -> Result<(), String> {
        unsafe {
            let scm = OpenSCManagerW(None, None, SC_MANAGER_ALL_ACCESS).map_err(|e| format!("the service manager: {e}"))?;
            remove_service(scm); // an older helper, from before an update
            let target = helper_path();
            std::fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
            let me = std::env::current_exe().map_err(|e| e.to_string())?;
            std::fs::copy(&me, &target).map_err(|e| format!("couldn't copy the helper to {}: {e}", target.display()))?;
            let command = HSTRING::from(format!("\"{}\" --service", target.display()));
            let s = CreateServiceW(
                scm, &HSTRING::from(SERVICE), w!("Sill for Windows lock screen helper"), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, &command, None, None, None, None, None,
            )
            .map_err(|e| format!("couldn't create the service: {e}"))?;
            StartServiceW(s, None).map_err(|e| format!("the service didn't start: {e}"))?;
            let _ = CloseServiceHandle(s);
            let _ = CloseServiceHandle(scm);
            Ok(())
        }
    }

    /// `--uninstall-service`, run elevated.
    pub fn uninstall_service() -> Result<(), String> {
        unsafe {
            let scm = OpenSCManagerW(None, None, SC_MANAGER_ALL_ACCESS).map_err(|e| format!("the service manager: {e}"))?;
            remove_service(scm);
            let _ = CloseServiceHandle(scm);
            let dir = helper_path().parent().unwrap().to_path_buf();
            for _ in 0..20 {
                if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            Ok(())
        }
    }

    pub fn installed() -> bool {
        unsafe {
            let Ok(scm) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else { return false };
            let found = OpenServiceW(scm, &HSTRING::from(SERVICE), SERVICE_QUERY_STATUS).map(|s| {
                let _ = CloseServiceHandle(s);
            });
            let _ = CloseServiceHandle(scm);
            found.is_ok()
        }
    }

    // ---- The service: keeps one helper running in the person's session ------------------------

    static STOP: AtomicBool = AtomicBool::new(false);
    static STATUS: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    fn report(state: SERVICE_STATUS_CURRENT_STATE) {
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP } else { 0 },
            ..Default::default()
        };
        let h = STATUS.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(h as *mut _), &status);
            }
        }
    }

    unsafe extern "system" fn handler(control: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
        if control == SERVICE_CONTROL_STOP {
            STOP.store(true, Ordering::SeqCst);
            report(SERVICE_STOP_PENDING);
        }
        NO_ERROR.0
    }

    /// A helper in `session`, as SYSTEM: this service's own token, moved to that session.
    unsafe fn spawn_helper(session: u32) -> Option<PROCESS_INFORMATION> {
        let mut own = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut own).ok()?;
        let mut token = HANDLE::default();
        let dup = DuplicateTokenEx(own, TOKEN_ALL_ACCESS, None, SecurityImpersonation, TokenPrimary, &mut token);
        let _ = CloseHandle(own);
        dup.ok()?;
        if SetTokenInformation(token, TokenSessionId, &session as *const u32 as *const _, 4).is_err() {
            let _ = CloseHandle(token);
            return None;
        }
        let exe = helper_path();
        let mut command: Vec<u16> = format!("\"{}\" --secure-helper", exe.display()).encode_utf16().chain([0]).collect();
        let mut desktop: Vec<u16> = "winsta0\\default".encode_utf16().chain([0]).collect();
        let startup = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desktop.as_mut_ptr()), ..Default::default() };
        let mut info = PROCESS_INFORMATION::default();
        let r = CreateProcessAsUserW(token, &HSTRING::from(exe.as_os_str()), PWSTR(command.as_mut_ptr()), None, None, false, CREATE_NO_WINDOW, None, None, &startup, &mut info);
        let _ = CloseHandle(token);
        r.ok().map(|_| info)
    }

    unsafe extern "system" fn service_main(_: u32, _: *mut PWSTR) {
        let Ok(h) = RegisterServiceCtrlHandlerExW(&HSTRING::from(SERVICE), Some(handler), None) else { return };
        STATUS.store(h.0 as isize, Ordering::SeqCst);
        report(SERVICE_RUNNING);
        let mut helper: Option<(PROCESS_INFORMATION, u32)> = None;
        while !STOP.load(Ordering::SeqCst) {
            let now = WTSGetActiveConsoleSessionId();
            let alive = helper.as_ref().is_some_and(|(p, s)| *s == now && WaitForSingleObject(p.hProcess, 0) == WAIT_TIMEOUT);
            if !alive {
                if let Some((p, _)) = helper.take() {
                    let _ = TerminateProcess(p.hProcess, 0);
                    let _ = CloseHandle(p.hProcess);
                    let _ = CloseHandle(p.hThread);
                }
                if now != 0xFFFF_FFFF {
                    helper = spawn_helper(now).map(|p| (p, now));
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        if let Some((p, _)) = helper.take() {
            let _ = TerminateProcess(p.hProcess, 0);
        }
        report(SERVICE_STOPPED);
    }

    /// `--service`: run by Windows' service manager.
    pub fn run_service() -> Result<(), String> {
        unsafe {
            let mut name: Vec<u16> = SERVICE.encode_utf16().chain([0]).collect();
            let table = [
                SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(service_main) },
                SERVICE_TABLE_ENTRYW::default(),
            ];
            StartServiceCtrlDispatcherW(table.as_ptr()).map_err(|e| format!("not started by the service manager: {e}"))
        }
    }

    // ---- The helper: in the person's session, as SYSTEM ----------------------------------------

    /// The desktop showing now: "Default" normally, "Winlogon" for the lock screen and prompts.
    fn input_desktop_name() -> Option<String> {
        unsafe {
            let d = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(0x0100_0000)).ok()?; // MAXIMUM_ALLOWED
            let mut buf = [0u16; 64];
            let mut needed = 0u32;
            let ok = GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(buf.as_mut_ptr() as *mut _), 128, Some(&mut needed)).is_ok();
            let _ = CloseDesktop(d);
            ok.then(|| String::from_utf16_lossy(&buf).trim_end_matches('\0').to_string())
        }
    }

    /// In the helper: this thread follows whatever desktop is showing, so capture and input reach it.
    pub fn attach_to_input_desktop() {
        if !IN_HELPER.load(Ordering::SeqCst) {
            return;
        }
        unsafe {
            if let Ok(d) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(0x0100_0000)) {
                let _ = SetThreadDesktop(d);
            }
        }
    }

    /// `--secure-helper`.
    pub fn run_helper() -> Result<(), String> {
        IN_HELPER.store(true, Ordering::SeqCst);
        let hub = Arc::new(Hub::default());
        *hub.source.lock().unwrap() = p::StreamSource::Desktop {};
        hub.hold.store(true, Ordering::SeqCst);
        let rect = Arc::new(Mutex::new(crate::input::Rect { left: 0, top: 0, width: 1920, height: 1080 }));
        let input = crate::input::start(rect.clone());
        crate::video::start(hub.clone(), crate::video::Settings { max_side: 2560 }, rect);
        let name = pipe_name(session());
        loop {
            let Ok(pipe) = std::fs::OpenOptions::new().read(true).write(true).open(&name) else {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            };
            let writer = Arc::new(Mutex::new(pipe.try_clone().map_err(|e| e.to_string())?));
            let mut sink = hub.add_sink();
            let w = writer.clone();
            let frames = std::thread::spawn(move || {
                while let Some(m) = sink.next() {
                    if w.lock().unwrap().write_all(&m).is_err() {
                        break;
                    }
                }
            });
            let wanted = Arc::new(AtomicBool::new(false));
            let (wanted_r, hub_r, input_r) = (wanted.clone(), hub.clone(), input.clone());
            let mut reader = pipe;
            let reading = std::thread::spawn(move || {
                while let Ok((h, payload)) = read_msg(&mut reader) {
                    match h.kind {
                        WANTED => wanted_r.store(payload.first() == Some(&1), Ordering::SeqCst),
                        p::kind::KEYFRAME_REQUEST => hub_r.request_keyframe(),
                        p::kind::INPUT => {
                            // Typing and clicking only on the lock screen (see the top of this file).
                            let up = input_desktop_name().is_some_and(|n| !n.eq_ignore_ascii_case("Default"));
                            if super::input_allowed(up, crate::catalog::platform::locked()) {
                                if let Ok(e) = serde_json::from_slice::<p::InputEvent>(&payload) {
                                    let _ = input_r.send(crate::input::Command::Event(0, e));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            });
            let mut active = false;
            while !reading.is_finished() {
                let up = input_desktop_name().is_some_and(|n| !n.eq_ignore_ascii_case("Default"));
                let now = up && wanted.load(Ordering::SeqCst);
                if now != active {
                    active = now;
                    hub.hold.store(!now, Ordering::SeqCst);
                    if now {
                        hub.request_keyframe();
                    }
                    if write_msg(&mut *writer.lock().unwrap(), if now { ACTIVE } else { INACTIVE }, false, &[]).is_err() {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            hub.hold.store(true, Ordering::SeqCst);
            drop(writer);
            let _ = frames.join();
        }
    }

    // ---- The person's own Sill: the pipe the helper connects to ------------------------------

    static TO_HELPER: Mutex<Option<std::sync::mpsc::Sender<(u8, Vec<u8>)>>> = Mutex::new(None);

    /// Sends a device's input (or a keyframe request) to the helper, while the secure desktop shows.
    pub fn forward(kind: u8, payload: &[u8]) {
        if let Some(tx) = TO_HELPER.lock().unwrap().as_ref() {
            let _ = tx.send((kind, payload.to_vec()));
        }
    }

    /// The person's own account, as a SID string ("S-1-5-21-…").
    unsafe fn own_sid() -> Option<String> {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut size = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
        let mut buf = vec![0u8; size as usize];
        let ok = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut _), size, &mut size).is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return None;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).ok()?;
        let out = s.to_string().ok();
        let _ = LocalFree(HLOCAL(s.0 as *mut _));
        out
    }

    /// Whether the process at the pipe's other end runs as SYSTEM (the helper does; nothing the
    /// person runs can).
    unsafe fn client_is_system(pipe: HANDLE) -> bool {
        let mut pid = 0u32;
        if GetNamedPipeClientProcessId(pipe, &mut pid).is_err() {
            return false;
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok();
        let _ = CloseHandle(process);
        if !opened {
            return false;
        }
        let mut size = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
        let mut buf = vec![0u8; size as usize];
        let ok = GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut _), size, &mut size).is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return false;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        IsWellKnownSid(user.User.Sid, WinLocalSystemSid).as_bool()
    }

    /// In the person's Sill, while the setting is on: serves the helper.
    pub fn start_link(hub: Arc<Hub>) {
        std::thread::Builder::new()
            .name("lock screen".into())
            .spawn(move || loop {
                if !crate::prefs::get().lock_screen {
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
                if let Err(e) = unsafe { serve(&hub) } {
                    crate::say!("Lock screen helper: {e}.");
                }
                hub.secure_active.store(false, Ordering::SeqCst);
                hub.hold.store(false, Ordering::SeqCst);
                *TO_HELPER.lock().unwrap() = None;
                std::thread::sleep(Duration::from_secs(2));
            })
            .expect("lock screen thread");
    }

    unsafe fn serve(hub: &Arc<Hub>) -> Result<(), String> {
        use std::os::windows::io::FromRawHandle;
        let sid = own_sid().ok_or("couldn't read this account")?;
        let sddl = HSTRING::from(format!("D:P(A;;GA;;;SY)(A;;GA;;;{sid})"));
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut sd, None).map_err(|e| e.to_string())?;
        let attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
        let pipe = CreateNamedPipeW(
            &HSTRING::from(pipe_name(session())),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1, 1 << 20, 1 << 20, 0, Some(&attributes),
        );
        let _ = LocalFree(HLOCAL(sd.0));
        if pipe.is_invalid() {
            return Err("couldn't open its pipe (another program has it)".into());
        }
        if ConnectNamedPipe(pipe, None).is_err() && GetLastError() != ERROR_PIPE_CONNECTED {
            let _ = CloseHandle(pipe);
            return Err("the helper didn't connect".into());
        }
        if !client_is_system(pipe) {
            let _ = CloseHandle(pipe);
            return Err("something other than Sill's helper connected, and was refused".into());
        }
        crate::say!("The lock screen helper is connected.");
        let file = std::fs::File::from_raw_handle(pipe.0 as _);
        let mut reader = file.try_clone().map_err(|e| e.to_string())?;
        let mut writer = file;
        let (tx, rx) = std::sync::mpsc::channel::<(u8, Vec<u8>)>();
        *TO_HELPER.lock().unwrap() = Some(tx.clone());
        // To the helper: whether anyone is watching (every second), input, keyframe requests.
        let watch = hub.clone();
        std::thread::spawn(move || loop {
            if tx.send((WANTED, vec![(watch.client_count() > 0) as u8])).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        });
        std::thread::spawn(move || {
            while let Ok((kind, payload)) = rx.recv() {
                if write_msg(&mut writer, kind, false, &payload).is_err() {
                    break;
                }
            }
        });
        let mut sets: Option<Vec<u8>> = None;
        loop {
            let (h, payload) = read_msg(&mut reader).map_err(|_| "the helper went away".to_string())?;
            match h.kind {
                ACTIVE => {
                    crate::say!("Showing the secure desktop (the lock screen or a permission prompt) from the helper.");
                    hub.secure_active.store(true, Ordering::SeqCst);
                    hub.hold.store(true, Ordering::SeqCst);
                    hub.request_keyframe_from_devices();
                }
                INACTIVE => {
                    crate::say!("The secure desktop is gone: back to this PC's own picture.");
                    hub.secure_active.store(false, Ordering::SeqCst);
                    hub.hold.store(false, Ordering::SeqCst);
                    hub.request_keyframe();
                }
                p::kind::PARAMETER_SETS => sets = Some(payload),
                p::kind::FRAME if hub.secure_active.load(Ordering::SeqCst) => {
                    hub.broadcast_frame(&payload, h.is_keyframe, if h.is_keyframe { sets.take() } else { None });
                }
                _ => {}
            }
        }
    }
}

#[cfg(windows)]
pub use imp::{attach_to_input_desktop, forward, install_service, installed, run_helper, run_service, set_enabled, start_link, uninstall_service};

#[cfg(not(windows))]
mod stubs {
    pub fn set_enabled(_: bool) -> bool {
        false
    }
    pub fn attach_to_input_desktop() {}
    pub fn forward(_: u8, _: &[u8]) {}
    pub fn installed() -> bool {
        false
    }
    pub fn start_link(_: std::sync::Arc<crate::server::Hub>) {}
    pub fn install_service() -> Result<(), String> {
        Err("only on Windows".into())
    }
    pub fn uninstall_service() -> Result<(), String> {
        Err("only on Windows".into())
    }
    pub fn run_service() -> Result<(), String> {
        Err("only on Windows".into())
    }
    pub fn run_helper() -> Result<(), String> {
        Err("only on Windows".into())
    }
}
#[cfg(not(windows))]
pub use stubs::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_messages_round_trip_and_refuse_huge_ones() {
        let mut buf = Vec::new();
        write_msg(&mut buf, WANTED, false, &[1]).unwrap();
        write_msg(&mut buf, crate::protocol::kind::FRAME, true, &[9, 9, 9]).unwrap();
        let mut r = &buf[..];
        let (h, p) = read_msg(&mut r).unwrap();
        assert_eq!((h.kind, p), (WANTED, vec![1]));
        let (h, p) = read_msg(&mut r).unwrap();
        assert_eq!((h.kind, h.is_keyframe, p), (crate::protocol::kind::FRAME, true, vec![9, 9, 9]));
        let mut huge = crate::protocol::message(crate::protocol::kind::FRAME, 0.0, false, &[]);
        huge[10..14].copy_from_slice(&(64u32 << 20).to_be_bytes());
        assert!(read_msg(&mut &huge[..]).is_err(), "a 64 MB announcement is refused");
    }

    #[test]
    fn input_only_on_the_lock_screen() {
        assert!(input_allowed(true, true), "the lock screen");
        assert!(!input_allowed(true, false), "a permission prompt: watch only");
        assert!(!input_allowed(false, true));
        assert!(!input_allowed(false, false));
    }
}
