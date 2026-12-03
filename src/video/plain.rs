//! The safety net for a screen the fast capture (Desktop Duplication) leaves black: Windows' plain
//! screen copy (GDI), the one the Apps drawer's thumbnails use. Slower and never HDR, but it shows
//! what's on the screen. A screen whose fast capture hasn't sent an image yet shows the plain copy
//! once a second meanwhile; a screen whose first image is black where the plain copy isn't, or
//! whose fast capture stays silent while the plain copy keeps changing, uses the plain copy for good.

/// The share (0 to 1) of pixels that aren't black, sampling one in 64, in a BGRA image whose rows
/// are `pitch` bytes apart.
pub fn lit_share(px: &[u8], pitch: usize, w: usize, h: usize) -> f64 {
    let (mut lit, mut n) = (0usize, 0usize);
    for y in (0..h).step_by(8) {
        for x in (0..w).step_by(8) {
            let p = y * pitch + x * 4;
            n += 1;
            if px[p] > 8 || px[p + 1] > 8 || px[p + 2] > 8 {
                lit += 1;
            }
        }
    }
    if n == 0 { 0.0 } else { lit as f64 / n as f64 }
}

/// Whether a screen's picture came out black where Windows' plain copy shows something. A screen
/// that really is black (a dark film, a black wallpaper) is black in both, and keeps the fast capture.
pub fn black_but_shouldnt_be(picture: f64, plain: f64) -> bool {
    picture < 0.005 && plain >= 0.02
}

#[cfg(windows)]
pub use imp::Net;

#[cfg(windows)]
mod imp {
    use super::{black_but_shouldnt_be, lit_share};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Gdi::*;

    /// One monitor copied the plain way into a bitmap of its own.
    struct Plain {
        w: i32,
        h: i32,
        dc: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u8,
        last: Vec<u8>,
    }

    impl Plain {
        unsafe fn new(w: i32, h: i32) -> Option<Plain> {
            if w <= 0 || h <= 0 {
                return None;
            }
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(screen);
            ReleaseDC(None, screen);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            match CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bmp) if !bits.is_null() => {
                    let old = SelectObject(dc, bmp);
                    Some(Plain { w, h, dc, bmp, old, bits: bits as *mut u8, last: Vec::new() })
                }
                _ => {
                    let _ = DeleteDC(dc);
                    None
                }
            }
        }

        fn pixels(&self) -> &[u8] {
            unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize) }
        }

        /// A fresh copy of the screen at `left`, `top`; whether it differs from the last one.
        unsafe fn grab(&mut self, left: i32, top: i32) -> bool {
            let screen = GetDC(None);
            let ok = BitBlt(self.dc, 0, 0, self.w, self.h, screen, left, top, SRCCOPY).is_ok();
            ReleaseDC(None, screen);
            if !ok || self.pixels() == &self.last[..] {
                return false;
            }
            let px = std::slice::from_raw_parts(self.bits, (self.w * self.h * 4) as usize);
            self.last.clear();
            self.last.extend_from_slice(px);
            true
        }
    }

    impl Drop for Plain {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bmp);
                let _ = DeleteDC(self.dc);
            }
        }
    }

    /// The safety net for one monitor in the picture.
    pub struct Net {
        /// The monitor on the desktop, and where it is in the picture.
        screen: RECT,
        at: (i32, i32),
        plain: Option<Plain>,
        /// The fast capture gave black or nothing: the plain copy shows this monitor from now on.
        pub for_good: bool,
        /// Whether the fast capture's first image has been checked.
        pub checked: bool,
        started: Instant,
        next: Instant,
        /// Plain copies that changed while the fast capture sent nothing.
        changed_unseen: u32,
    }

    impl Net {
        pub fn new(screen: RECT, at: (i32, i32), for_good: bool) -> Net {
            let now = Instant::now();
            Net { screen, at, plain: None, for_good, checked: for_good, started: now, next: now, changed_unseen: 0 }
        }

        /// Whether the plain copy is what's in the picture for this monitor.
        pub fn showing(&self) -> bool {
            self.plain.as_ref().is_some_and(|p| !p.last.is_empty())
        }

        unsafe fn grab(&mut self) -> bool {
            let (w, h) = (self.screen.right - self.screen.left, self.screen.bottom - self.screen.top);
            if self.plain.is_none() {
                self.plain = Plain::new(w, h);
            }
            match &mut self.plain {
                Some(p) => p.grab(self.screen.left, self.screen.top),
                None => false,
            }
        }

        /// The last plain copy into `to` at this monitor's place (clipped to `to`).
        pub unsafe fn put(&self, context: &ID3D11DeviceContext, to: &ID3D11Texture2D) {
            let Some(p) = self.plain.as_ref().filter(|p| !p.last.is_empty()) else { return };
            let mut d = D3D11_TEXTURE2D_DESC::default();
            to.GetDesc(&mut d);
            let (x, y) = (self.at.0.max(0) as u32, self.at.1.max(0) as u32);
            let right = (x + p.w as u32).min(d.Width);
            let bottom = (y + p.h as u32).min(d.Height);
            if right <= x || bottom <= y {
                return;
            }
            let area = D3D11_BOX { left: x, top: y, front: 0, right, bottom, back: 1 };
            context.UpdateSubresource(to, 0, Some(&area), p.last.as_ptr() as *const _, (p.w * 4) as u32, 0);
        }

        /// The fast capture's first image of this monitor has just been drawn into `picture`: if
        /// it's black where the plain copy isn't, the plain copy takes over. `force_black` (tests
        /// only) treats the picture as black.
        pub unsafe fn check(&mut self, device: &ID3D11Device, context: &ID3D11DeviceContext, picture: &ID3D11Texture2D, force_black: bool) -> Result<(f64, f64), String> {
            self.checked = true;
            let ours = if force_black { 0.0 } else { lit_in(device, context, picture, self.at, (self.screen.right - self.screen.left, self.screen.bottom - self.screen.top))? };
            self.grab();
            let plain = self.plain.as_ref().map_or(0.0, |p| lit_share(&p.last, (p.w * 4) as usize, p.w as usize, p.h as usize));
            if black_but_shouldnt_be(ours, plain) {
                self.for_good = true;
                self.put(context, picture);
                crate::warn!(
                    "The monitor at ({}, {}) came through black from the fast capture ({:.0}% lit, where Windows' plain copy is {:.0}% lit): it uses the plain copy from now on.",
                    self.at.0, self.at.1, ours * 100.0, plain * 100.0
                );
            } else {
                self.plain = None; // the fast capture is fine: no need to keep a copy of the screen
            }
            Ok((ours, plain))
        }

        /// Called every turn: whether the picture changed. `seen`: the fast capture has sent an image.
        pub unsafe fn tick(&mut self, seen: bool, context: &ID3D11DeviceContext, picture: &ID3D11Texture2D) -> bool {
            let now = Instant::now();
            if now < self.next || (seen && !self.for_good) {
                return false;
            }
            if self.for_good {
                // At most 30 copies a second: a plain copy of a big screen takes a few milliseconds.
                self.next = now + Duration::from_millis(33);
            } else {
                // Nothing from the fast capture yet: the plain copy stands in, once a second, after the first.
                if now.duration_since(self.started) < Duration::from_secs(1) {
                    return false;
                }
                self.next = now + Duration::from_secs(1);
            }
            let changed = self.grab();
            if changed {
                self.put(context, picture);
                if !self.for_good && self.plain.as_ref().is_some_and(|p| !p.last.is_empty()) {
                    self.changed_unseen += 1;
                    // The screen keeps changing and the fast capture still says nothing: it won't.
                    if self.changed_unseen >= 4 {
                        self.for_good = true;
                        self.checked = true;
                        crate::warn!("The monitor at ({}, {}) keeps changing but the fast capture sends nothing: it uses Windows' plain copy from now on.", self.at.0, self.at.1);
                    }
                }
            }
            changed
        }
    }

    /// How much of the `size` area at `at` in `t` isn't black.
    unsafe fn lit_in(device: &ID3D11Device, context: &ID3D11DeviceContext, t: &ID3D11Texture2D, at: (i32, i32), size: (i32, i32)) -> Result<f64, String> {
        let mut d = D3D11_TEXTURE2D_DESC::default();
        t.GetDesc(&mut d);
        let (x, y) = (at.0.max(0) as u32, at.1.max(0) as u32);
        let (w, h) = ((x + size.0.max(0) as u32).min(d.Width).saturating_sub(x), (y + size.1.max(0) as u32).min(d.Height).saturating_sub(y));
        if w == 0 || h == 0 {
            return Ok(0.0);
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING,
            BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0,
        };
        let mut read = None;
        device.CreateTexture2D(&desc, None, Some(&mut read)).map_err(|e| format!("reading the picture back: {e}"))?;
        let read = read.ok_or("reading the picture back")?;
        let area = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
        context.CopySubresourceRegion(&read, 0, 0, 0, 0, t, 0, Some(&area));
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(|e| format!("reading the picture back: {e}"))?;
        let px = std::slice::from_raw_parts(map.pData as *const u8, (map.RowPitch * (h - 1) + w * 4) as usize);
        let share = lit_share(px, map.RowPitch as usize, w as usize, h as usize);
        context.Unmap(&read, 0);
        Ok(share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_what_isnt_black() {
        let (w, h) = (64, 32);
        let mut px = vec![0u8; w * h * 4];
        assert_eq!(lit_share(&px, w * 4, w, h), 0.0);
        // The left half lit: half the samples.
        for y in 0..h {
            for x in 0..w / 2 {
                px[(y * w + x) * 4 + 1] = 200;
            }
        }
        assert_eq!(lit_share(&px, w * 4, w, h), 0.5);
        // Rows padded past the width are read at their real pitch.
        let pitch = w * 4 + 64;
        let mut padded = vec![255u8; pitch * h];
        for y in 0..h {
            padded[y * pitch..y * pitch + w * 4].fill(0);
        }
        assert_eq!(lit_share(&padded, pitch, w, h), 0.0);
    }

    #[test]
    fn takes_over_only_from_a_wrongly_black_picture() {
        assert!(black_but_shouldnt_be(0.0, 0.6), "black picture, lit screen: take over");
        assert!(!black_but_shouldnt_be(0.0, 0.0), "a really black screen keeps the fast capture");
        assert!(!black_but_shouldnt_be(0.5, 0.6), "a picture that shows the screen keeps it");
        assert!(!black_but_shouldnt_be(0.003, 0.01), "a nearly black screen, nearly black picture: keep it");
    }
}
