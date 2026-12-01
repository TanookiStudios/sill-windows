//! A small window with words and buttons: the About Maddie note (and the occasional ask for support)
//! and the update offer. Drawn with GDI like the pairing window, white, with the primary button in
//! pink. `show` blocks its thread until a button is chosen or the window is closed.

/// What one window says.
pub struct Notice {
    pub title: String,
    /// A larger first line; None starts straight with the paragraphs.
    pub heading: Option<String>,
    pub paragraphs: Vec<String>,
    /// Maddie's signature under the paragraphs.
    pub signature: bool,
    /// Small gray words at the bottom.
    pub footer: Option<String>,
    /// Left to right; the first is the pink one, and Enter chooses it.
    pub buttons: Vec<String>,
}

#[cfg(windows)]
mod imp {
    use super::Notice;
    use std::sync::Mutex;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Controls::*;
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const WIDTH: i32 = 520;
    const MARGIN: i32 = 28;
    const BUTTON_H: i32 = 38;
    const FIRST_ID: usize = 100;
    const PINK: COLORREF = COLORREF(0x5B18C2); // #C2185B as 0x00BBGGRR
    const INK: COLORREF = COLORREF(0x1E1A1A);
    const GRAY: COLORREF = COLORREF(0x6E6A6A);
    static SIGNATURE: &[u8] = include_bytes!("../assets/signature.png");

    /// The window being shown on this thread, its words, and the button chosen.
    struct State {
        notice: Notice,
        chosen: Option<usize>,
        signature: Option<(Vec<u8>, u32, u32)>,
    }
    static STATE: Mutex<Option<State>> = Mutex::new(None);
    /// One window at a time: a second waits for the first to be answered.
    static ONE: Mutex<()> = Mutex::new(());

    fn scale(v: i32) -> i32 {
        v * unsafe { GetDpiForSystem() } as i32 / 96
    }

    unsafe fn font(height: i32, weight: i32) -> HFONT {
        CreateFontW(-scale(height), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, 0, w!("Segoe UI"))
    }

    /// The signature on white, as a top-down BGR bitmap.
    fn signature() -> Option<(Vec<u8>, u32, u32)> {
        let mut reader = png::Decoder::new(SIGNATURE).read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).ok()?;
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return None;
        }
        let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
        for p in buf[..info.buffer_size()].chunks(4) {
            let a = p[3] as u32;
            let over = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
            out.extend_from_slice(&[over(p[2]), over(p[1]), over(p[0]), 0]);
        }
        Some((out, info.width, info.height))
    }

    /// Where everything goes, in device pixels: each text block's rectangle, the signature's, and
    /// the buttons' row. Measured with the same fonts the painting uses.
    struct Layout {
        blocks: Vec<(RECT, i32, i32, COLORREF)>, // rect, font height, weight, color
        signature: Option<RECT>,
        buttons: Vec<RECT>,
        height: i32,
    }

    unsafe fn layout(n: &Notice) -> Layout {
        let dc = GetDC(None);
        let inner = scale(WIDTH - MARGIN * 2);
        let mut y = scale(MARGIN);
        let mut blocks = Vec::new();
        let mut measure = |text: &str, size: i32, weight: i32, color: COLORREF, gap_after: i32, y: &mut i32| {
            let f = font(size, weight);
            let old = SelectObject(dc, f);
            let mut r = RECT { left: scale(MARGIN), top: *y, right: scale(MARGIN) + inner, bottom: *y };
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            DrawTextW(dc, &mut wide, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
            SelectObject(dc, old);
            let _ = DeleteObject(f);
            r.right = scale(MARGIN) + inner;
            *y = r.bottom + scale(gap_after);
            blocks.push((r, size, weight, color));
        };
        if let Some(h) = &n.heading {
            measure(h, 22, 600, INK, 14, &mut y);
        }
        for p in &n.paragraphs {
            measure(p, 15, 400, INK, 12, &mut y);
        }
        let signature = n.signature.then(|| {
            let r = RECT { left: scale(MARGIN - 6), top: y, right: scale(MARGIN - 6 + 180), bottom: y + scale(63) };
            y = r.bottom + scale(10);
            r
        });
        if let Some(f) = &n.footer {
            measure(f, 12, 400, GRAY, 6, &mut y);
        }
        y += scale(10);
        // The buttons, right to left from the margin, each as wide as its words.
        let f = font(15, 600);
        let old = SelectObject(dc, f);
        let mut right = scale(WIDTH - MARGIN);
        let mut buttons = vec![RECT::default(); n.buttons.len()];
        for (i, label) in n.buttons.iter().enumerate().rev() {
            let mut size = SIZE::default();
            let wide: Vec<u16> = label.encode_utf16().collect();
            let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
            let w = size.cx + scale(36);
            buttons[i] = RECT { left: right - w, top: y, right, bottom: y + scale(BUTTON_H) };
            right -= w + scale(10);
        }
        SelectObject(dc, old);
        let _ = DeleteObject(f);
        ReleaseDC(None, dc);
        Layout { blocks, signature, buttons, height: y + scale(BUTTON_H) + scale(MARGIN - 4) }
    }

    unsafe fn paint(h: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        if let Some(s) = STATE.lock().unwrap().as_ref() {
            let l = layout(&s.notice);
            let _ = SetBkMode(dc, TRANSPARENT);
            let texts = s.notice.heading.iter().chain(&s.notice.paragraphs).chain(s.notice.footer.iter());
            // The footer's block comes after the signature, but the texts' order matches the blocks'.
            for (text, (r, size, weight, color)) in texts.zip(&l.blocks) {
                let f = font(*size, *weight);
                let old = SelectObject(dc, f);
                SetTextColor(dc, *color);
                let mut r = *r;
                let mut wide: Vec<u16> = text.encode_utf16().collect();
                DrawTextW(dc, &mut wide, &mut r, DT_WORDBREAK | DT_NOPREFIX);
                SelectObject(dc, old);
                let _ = DeleteObject(f);
            }
            if let (Some(r), Some((bits, w, ht))) = (l.signature, &s.signature) {
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: *w as i32,
                        biHeight: -(*ht as i32),
                        biPlanes: 1,
                        biBitCount: 32,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                SetStretchBltMode(dc, HALFTONE);
                StretchDIBits(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, 0, 0, *w as i32, *ht as i32, Some(bits.as_ptr() as *const _), &info, DIB_RGB_COLORS, SRCCOPY);
            }
        }
        let _ = EndPaint(h, &ps);
    }

    /// One button, drawn: the first filled pink, the others outlined; a dotted ring when focused.
    unsafe fn draw_button(d: &DRAWITEMSTRUCT) {
        let primary = d.CtlID as usize == FIRST_ID;
        let pressed = d.itemState.0 & ODS_SELECTED.0 != 0;
        let dc = d.hDC;
        let r = d.rcItem;
        let white = GetStockObject(WHITE_BRUSH);
        FillRect(dc, &r, HBRUSH(white.0));
        let fill = if primary { CreateSolidBrush(if pressed { COLORREF(0x4A1396) } else { PINK }) } else { CreateSolidBrush(if pressed { COLORREF(0xEEEEEE) } else { COLORREF(0xFFFFFF) }) };
        let pen = CreatePen(PS_SOLID, scale(1).max(1), if primary { PINK } else { COLORREF(0xC8C4C4) });
        let (ob, op) = (SelectObject(dc, fill), SelectObject(dc, pen));
        let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, scale(10), scale(10));
        SelectObject(dc, ob);
        SelectObject(dc, op);
        let _ = DeleteObject(fill);
        let _ = DeleteObject(pen);
        let mut b = [0u16; 128];
        let n = GetWindowTextW(d.hwndItem, &mut b) as usize;
        let f = font(15, 600);
        let old = SelectObject(dc, f);
        let _ = SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, if primary { COLORREF(0xFFFFFF) } else { INK });
        let mut tr = r;
        DrawTextW(dc, &mut b[..n], &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
        let _ = DeleteObject(f);
        if d.itemState.0 & ODS_FOCUS.0 != 0 {
            let mut fr = r;
            let _ = InflateRect(&mut fr, -scale(4), -scale(4));
            let _ = DrawFocusRect(dc, &fr);
        }
    }

    unsafe extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match m {
            WM_PAINT => {
                paint(h);
                LRESULT(0)
            }
            WM_DRAWITEM => {
                draw_button(&*(lp.0 as *const DRAWITEMSTRUCT));
                LRESULT(1)
            }
            // Enter chooses the first button (the dialog manager asks for it).
            DM_GETDEFID => LRESULT(((DC_HASDEFID as isize) << 16) | FIRST_ID as isize),
            WM_COMMAND => {
                let id = (wp.0 & 0xFFFF) as usize;
                if id >= FIRST_ID {
                    if let Some(s) = STATE.lock().unwrap().as_mut() {
                        s.chosen = Some(id - FIRST_ID);
                    }
                    let _ = DestroyWindow(h);
                } else if id == IDCANCEL.0 as usize {
                    let _ = DestroyWindow(h);
                }
                LRESULT(0)
            }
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

    pub fn show(notice: Notice) -> Option<usize> {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let Ok(module) = GetModuleHandleW(PCWSTR::null()) else {
                crate::warn!("Couldn't open the “{}” window: no module handle.", notice.title);
                return None;
            };
            let instance: HINSTANCE = module.into();
            let class = w!("SillNotice");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: class,
                hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                crate::warn!("Couldn't open the “{}” window: {}.", notice.title, windows::core::Error::from_win32());
                return None;
            }
            let l = layout(&notice);
            let title: Vec<u16> = notice.title.encode_utf16().chain([0]).collect();
            let labels = notice.buttons.clone();
            *STATE.lock().unwrap() = Some(State { notice, chosen: None, signature: signature() });
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
            let mut r = RECT { left: 0, top: 0, right: scale(WIDTH), bottom: l.height };
            let _ = AdjustWindowRect(&mut r, style, false);
            let (w, ht) = (r.right - r.left, r.bottom - r.top);
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let h = match CreateWindowExW(WS_EX_TOPMOST, class, PCWSTR(title.as_ptr()), style, (sw - w) / 2, (sh - ht) / 3, w, ht, None, None, instance, None) {
                Ok(h) => h,
                Err(e) => {
                    crate::warn!("Couldn't open the window: {e}.");
                    STATE.lock().unwrap().take();
                    return None;
                }
            };
            crate::say!("Showing the “{}” window.", String::from_utf16_lossy(&title[..title.len() - 1]));
            for (i, (label, br)) in labels.iter().zip(&l.buttons).enumerate() {
                let text: Vec<u16> = label.encode_utf16().chain([0]).collect();
                let _ = CreateWindowExW(
                    WINDOW_EX_STYLE(0), w!("BUTTON"), PCWSTR(text.as_ptr()),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                    br.left, br.top, br.right - br.left, br.bottom - br.top,
                    h, HMENU((FIRST_ID + i) as *mut _), instance, None,
                );
            }
            let _ = ShowWindow(h, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(h);
            if let Ok(first) = GetDlgItem(h, FIRST_ID as i32) {
                let _ = SetFocus(first);
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if !IsDialogMessageW(h, &msg).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            STATE.lock().unwrap().take().and_then(|s| s.chosen)
        }
    }
}

#[cfg(windows)]
pub use imp::show;

/// Outside Windows (development and tests): nothing to show, nothing chosen.
#[cfg(not(windows))]
pub fn show(_: Notice) -> Option<usize> {
    None
}
