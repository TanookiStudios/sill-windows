//! The picture on a PC whose graphics chip can't make HEVC video: Windows' own software HEVC
//! encoder, fed from the processor. The screen is copied off the graphics chip, scaled and turned
//! into the encoder's NV12 format here, then encoded in software. It's slower than a graphics chip,
//! so the picture is kept to 1280 pixels on its longer side and 30 frames a second.
//!
//! shortcut: no HDR conversion, sideways screens or drawn pointer on this path (the graphics-chip
//! path has them); add them here if PCs without an HEVC chip turn out to need them.

/// One BGRA image (rows `pitch` bytes apart), its `crop` (x, y, width, height) scaled to
/// `out_w` × `out_h` (even sizes), as NV12: BT.709, limited range, as the stream says.
pub fn bgra_to_nv12(src: &[u8], pitch: usize, crop: (usize, usize, usize, usize), out_w: usize, out_h: usize) -> Vec<u8> {
    let (cx, cy, cw, ch) = crop;
    let at = |x: usize, y: usize| {
        let sx = cx + (x * cw / out_w).min(cw.saturating_sub(1));
        let sy = cy + (y * ch / out_h).min(ch.saturating_sub(1));
        let p = sy * pitch + sx * 4;
        (src[p + 2] as f32, src[p + 1] as f32, src[p] as f32)
    };
    let mut out = vec![0u8; out_w * out_h * 3 / 2];
    for y in 0..out_h {
        for x in 0..out_w {
            let (r, g, b) = at(x, y);
            out[y * out_w + x] = (16.0 + 0.18259 * r + 0.61423 * g + 0.06201 * b).round().clamp(16.0, 235.0) as u8;
        }
    }
    let uv = &mut out[out_w * out_h..];
    for y in 0..out_h / 2 {
        for x in 0..out_w / 2 {
            // The four pixels a chroma sample covers, averaged.
            let (mut r, mut g, mut b) = (0.0, 0.0, 0.0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (pr, pg, pb) = at(x * 2 + dx, y * 2 + dy);
                r += pr / 4.0;
                g += pg / 4.0;
                b += pb / 4.0;
            }
            uv[y * out_w + x * 2] = (128.0 - 0.10064 * r - 0.33857 * g + 0.43922 * b).round().clamp(16.0, 240.0) as u8;
            uv[y * out_w + x * 2 + 1] = (128.0 + 0.43922 * r - 0.39894 * g - 0.04027 * b).round().clamp(16.0, 240.0) as u8;
        }
    }
    out
}

/// The encoded picture's size for a `w` × `h` source: at most 1280 on the longer side, even, at
/// least 256.
pub fn soft_size(w: u32, h: u32) -> (u32, u32) {
    let scale = (1280.0 / w.max(h) as f64).min(1.0);
    ((((w as f64 * scale) as u32) & !1).max(256), (((h as f64 * scale) as u32) & !1).max(256))
}

#[cfg(windows)]
pub use imp::Soft;

#[cfg(windows)]
mod imp {
    use super::super::access_unit;
    use super::{bgra_to_nv12, soft_size};
    use crate::input::Rect;
    use crate::server::Hub;
    use std::mem::ManuallyDrop;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use windows::core::{Interface, VARIANT};
    use windows::Win32::Foundation::{HMODULE, RECT};
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::CoTaskMemFree;

    type Result<T> = std::result::Result<T, String>;

    fn err<E: std::fmt::Display>(what: &'static str) -> impl Fn(E) -> String {
        move |e| format!("{what}: {e}")
    }

    pub struct Soft {
        context: ID3D11DeviceContext,
        duplication: IDXGIOutputDuplication,
        staging: ID3D11Texture2D,
        transform: IMFTransform,
        codec: Option<ICodecAPI>,
        provides_samples: bool,
        output_size: u32,
        parameter_sets: Option<Vec<Vec<u8>>>,
        size: (u32, u32),
        crop: (usize, usize, usize, usize),
        fps: u32,
        window: Option<u32>,
        name: String,
    }

    /// Windows' software HEVC encoders (not graphics-chip ones), best first.
    unsafe fn software_encoders() -> Vec<IMFActivate> {
        let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
        let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_HEVC };
        let mut list = std::ptr::null_mut();
        let mut count = 0u32;
        if MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER, Some(&input), Some(&output), &mut list, &mut count).is_err() || list.is_null() {
            return vec![];
        }
        let v = std::slice::from_raw_parts_mut(list, count as usize).iter_mut().filter_map(|a| a.take()).collect();
        CoTaskMemFree(Some(list as _));
        v
    }

    impl Soft {
        pub fn new(hub: &Hub, rect: &Mutex<Rect>) -> Result<Soft> {
            unsafe {
                let source = hub.source.lock().unwrap().clone();
                let (window, wanted) = match source {
                    crate::protocol::StreamSource::Window { id } if id != crate::catalog::ALL_DISPLAYS => (Some(id), crate::catalog::platform::bounds(id)),
                    _ => (None, None),
                };
                if window.is_some() && wanted.is_none_or(|b| b.right - b.left < 64 || b.bottom - b.top < 64) {
                    return Err("the window streaming is minimized or too small".into());
                }
                let encoders = software_encoders();
                let Some(activate) = encoders.first() else {
                    return Err("neither this PC's graphics chip nor Windows has an HEVC (H.265) video encoder. Install “HEVC Video Extensions” from the Microsoft Store, then restart Sill".into());
                };
                let (adapter, output, desc) = super::super::windows::find_output_pub(wanted.map(|b| ((b.left + b.right) / 2, (b.top + b.bottom) / 2)))?;
                let r = desc.DesktopCoordinates;
                // Any feature level will do: this path only copies the screen.
                let (mut device, mut context) = (None, None);
                let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_9_3, D3D_FEATURE_LEVEL_9_1];
                D3D11CreateDevice(&adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))
                    .map_err(err("the graphics device didn't start"))?;
                let (device, context) = (device.ok_or("no graphics device")?, context.ok_or("no graphics context")?);
                let duplication = output.cast::<IDXGIOutput1>().map_err(err("this Windows can't capture the screen"))?.DuplicateOutput(&device).map_err(err("couldn't capture the screen"))?;
                let dd = duplication.GetDesc();
                let (dw, dh) = (dd.ModeDesc.Width, dd.ModeDesc.Height);
                let crop = match wanted {
                    Some(b) => {
                        let c = RECT { left: b.left.max(r.left), top: b.top.max(r.top), right: b.right.min(r.right), bottom: b.bottom.min(r.bottom) };
                        if c.right - c.left < 64 || c.bottom - c.top < 64 {
                            return Err("the window is mostly off its monitor".into());
                        }
                        *rect.lock().unwrap() = Rect { left: c.left, top: c.top, width: c.right - c.left, height: c.bottom - c.top };
                        ((c.left - r.left) as usize, (c.top - r.top) as usize, (c.right - c.left) as usize, (c.bottom - c.top) as usize)
                    }
                    None => {
                        *rect.lock().unwrap() = Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top };
                        (0, 0, dw as usize, dh as usize)
                    }
                };
                let size = soft_size(crop.2 as u32, crop.3 as u32);
                let fps = (hub.stream_fps() as u32).min(30);
                let wish = *hub.settings.lock().unwrap();
                let bitrate = ((wish.bitrate as u64 * fps as u64 / 60) as u32).min(8_000_000);
                let staging_desc = D3D11_TEXTURE2D_DESC {
                    Width: dw, Height: dh, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0,
                };
                let mut staging = None;
                device.CreateTexture2D(&staging_desc, None, Some(&mut staging)).map_err(err("couldn't make a copy of the screen"))?;

                let name = {
                    let mut p = windows::core::PWSTR::null();
                    let mut n = 0u32;
                    if activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut n).is_ok() {
                        let s = p.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(p.0 as _));
                        s
                    } else {
                        "Windows' HEVC encoder".into()
                    }
                };
                let transform: IMFTransform = activate.ActivateObject().map_err(err("the software encoder"))?;
                let codec = transform.cast::<ICodecAPI>().ok();
                if let Some(c) = &codec {
                    let _ = c.SetValue(&CODECAPI_AVEncCommonRateControlMode, &VARIANT::from(eAVEncCommonRateControlMode_CBR.0 as u32));
                    let _ = c.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bitrate));
                    let _ = c.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(0u32));
                    let _ = c.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(fps * 4));
                    let _ = c.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true));
                    let _ = c.SetValue(&CODECAPI_AVEncCommonQualityVsSpeed, &VARIANT::from(0u32));
                }
                let frame_size = ((size.0 as u64) << 32) | size.1 as u64;
                let rate = ((fps as u64) << 32) | 1;
                let out = MFCreateMediaType().map_err(err("media type"))?;
                out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err("output type"))?;
                out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_HEVC).map_err(err("output type"))?;
                out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(err("output type"))?;
                out.SetUINT64(&MF_MT_FRAME_SIZE, frame_size).map_err(err("output type"))?;
                out.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(err("output type"))?;
                out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(err("output type"))?;
                out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err("output type"))?;
                out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH265VProfile_Main_420_8.0 as u32).map_err(err("output type"))?;
                transform.SetOutputType(0, &out, 0).map_err(err("the software encoder refused the HEVC format"))?;
                let inp = MFCreateMediaType().map_err(err("media type"))?;
                inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err("input type"))?;
                inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(err("input type"))?;
                inp.SetUINT64(&MF_MT_FRAME_SIZE, frame_size).map_err(err("input type"))?;
                inp.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(err("input type"))?;
                inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(err("input type"))?;
                inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err("input type"))?;
                transform.SetInputType(0, &inp, 0).map_err(err("the software encoder refused the picture format"))?;
                let info = transform.GetOutputStreamInfo(0).map_err(err("output stream"))?;
                let provides_samples = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32) != 0;
                transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0).map_err(err("start"))?;
                transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).map_err(err("start"))?;
                *hub.stream.lock().unwrap() = Some(crate::protocol::RunningStream { width: size.0 as i64, height: size.1 as i64, fps: fps as i64, mbps: (bitrate / 1_000_000) as i64, on_virtual_display: false });
                hub.stream_changed.store(true, Ordering::SeqCst);
                crate::say!("Streaming {}: {}×{} as {}×{} at up to {fps} fps, HEVC in software ({name}), as this PC's graphics chip has no HEVC encoder.", if window.is_some() { "a window" } else { "the screen" }, crop.2, crop.3, size.0, size.1);
                Ok(Soft {
                    context, duplication, staging: staging.ok_or("couldn't make a copy of the screen")?, transform, codec, provides_samples,
                    output_size: info.cbSize.max(1 << 20), parameter_sets: None, size, crop, fps, window, name,
                })
            }
        }

        unsafe fn sequence_header(&self) -> Option<Vec<Vec<u8>>> {
            let t = self.transform.GetOutputCurrentType(0).ok()?;
            let mut size = 0u32;
            let _ = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER).map(|s| size = s);
            let mut blob = vec![0u8; size as usize];
            t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, None).ok()?;
            access_unit(&blob).parameter_sets
        }

        /// One NV12 picture in, whatever comes out sent to the devices.
        unsafe fn encode(&mut self, hub: &Hub, nv12: &[u8], time: i64, keyframe: bool) -> Result<()> {
            if keyframe {
                if let Some(c) = &self.codec {
                    let _ = c.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
                }
            }
            let buffer = MFCreateMemoryBuffer(nv12.len() as u32).map_err(err("encoder input"))?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None).map_err(err("encoder input"))?;
            std::ptr::copy_nonoverlapping(nv12.as_ptr(), ptr, nv12.len());
            let _ = buffer.Unlock();
            buffer.SetCurrentLength(nv12.len() as u32).map_err(err("encoder input"))?;
            let sample = MFCreateSample().map_err(err("encoder input"))?;
            sample.AddBuffer(&buffer).map_err(err("encoder input"))?;
            sample.SetSampleTime(time).map_err(err("encoder input"))?;
            sample.SetSampleDuration(10_000_000 / self.fps as i64).map_err(err("encoder input"))?;
            self.transform.ProcessInput(0, &sample, 0).map_err(err("the software encoder refused a picture"))?;
            loop {
                let out = if self.provides_samples {
                    None
                } else {
                    let s = MFCreateSample().map_err(err("encoder output"))?;
                    s.AddBuffer(&MFCreateMemoryBuffer(self.output_size).map_err(err("encoder output"))?).map_err(err("encoder output"))?;
                    Some(s)
                };
                let mut buffers = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(out), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
                let mut status = 0u32;
                let r = self.transform.ProcessOutput(0, &mut buffers, &mut status);
                let got = ManuallyDrop::take(&mut buffers[0].pSample);
                drop(ManuallyDrop::take(&mut buffers[0].pEvents));
                match r {
                    Ok(()) => {}
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        let t = self.transform.GetOutputAvailableType(0, 0).map_err(err("encoder format"))?;
                        self.transform.SetOutputType(0, &t, 0).map_err(err("encoder format"))?;
                        self.parameter_sets = None;
                        continue;
                    }
                    Err(e) => return Err(format!("the software encoder failed: {e}")),
                }
                let Some(got) = got else { continue };
                let b = got.ConvertToContiguousBuffer().map_err(err("encoder output"))?;
                let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                b.Lock(&mut p, None, Some(&mut len)).map_err(err("encoder output"))?;
                let bytes = std::slice::from_raw_parts(p, len as usize).to_vec();
                let _ = b.Unlock();
                let au = access_unit(&bytes);
                if au.frame.is_empty() {
                    continue;
                }
                if let Some(ps) = au.parameter_sets {
                    self.parameter_sets = Some(ps);
                } else if au.is_keyframe && self.parameter_sets.is_none() {
                    self.parameter_sets = self.sequence_header();
                }
                let ps = if au.is_keyframe {
                    match &self.parameter_sets {
                        Some(sets) => Some(crate::protocol::encode_parameter_sets(4, sets)),
                        None => return Err("the software encoder's keyframe came without its parameter sets".into()),
                    }
                } else {
                    None
                };
                hub.broadcast_frame(&au.frame, au.is_keyframe, ps);
            }
        }

        pub fn run(&mut self, hub: &Hub) -> Result<()> {
            let interval = Duration::from_secs_f64(1.0 / self.fps as f64);
            let mut next = Instant::now();
            let (mut have, mut dirty, mut time) = (false, false, 0i64);
            let started = Instant::now();
            let mut nudged: Option<Instant> = None;
            let original = self.window.and_then(crate::catalog::platform::bounds);
            while hub.wanted() {
                if hub.restart_picture.swap(false, Ordering::SeqCst) {
                    return Ok(());
                }
                // A window that moved or changed size: a new setup follows it.
                if let Some(id) = self.window {
                    if crate::catalog::platform::bounds(id) != original {
                        return Ok(());
                    }
                }
                if !have && nudged.map_or(started.elapsed() > Duration::from_millis(300), |t| t.elapsed() > Duration::from_secs(1)) {
                    crate::catalog::platform::repaint(self.window);
                    nudged = Some(Instant::now());
                }
                unsafe {
                    let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                    let mut resource: Option<IDXGIResource> = None;
                    match self.duplication.AcquireNextFrame(8, &mut info, &mut resource) {
                        Ok(()) => {
                            if info.PointerShapeBufferSize > 0 {
                                let _ = super::super::windows::pointer_shape_pub(&self.duplication, &info, hub);
                            }
                            if info.LastPresentTime != 0 {
                                if let Some(r) = resource {
                                    let t: ID3D11Texture2D = r.cast().map_err(err("desktop image"))?;
                                    self.context.CopyResource(&self.staging, &t);
                                    have = true;
                                    dirty = true;
                                }
                            }
                            let _ = self.duplication.ReleaseFrame();
                        }
                        Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                        Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return Err("the screen changed (resolution, lock screen or an administrator prompt)".into()),
                        Err(e) => return Err(format!("screen capture stopped: {e}")),
                    }
                    if have && Instant::now() >= next && (dirty || hub.keyframe_pending()) {
                        let key = hub.take_keyframe_request();
                        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                        self.context.Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(err("reading the screen"))?;
                        let mut d = D3D11_TEXTURE2D_DESC::default();
                        self.staging.GetDesc(&mut d);
                        let bytes = std::slice::from_raw_parts(map.pData as *const u8, map.RowPitch as usize * d.Height as usize);
                        let nv12 = bgra_to_nv12(bytes, map.RowPitch as usize, self.crop, self.size.0 as usize, self.size.1 as usize);
                        self.context.Unmap(&self.staging, 0);
                        self.encode(hub, &nv12, time, key)?;
                        time += 10_000_000 / self.fps as i64;
                        dirty = false;
                        next = (next + interval).max(Instant::now());
                    }
                }
            }
            crate::say!("{} stopped: nobody is watching.", self.name);
            Ok(())
        }
    }

    impl Drop for Soft {
        fn drop(&mut self) {
            unsafe {
                let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_become_nv12() {
        // 2×2 BGRA: white, black, red, blue.
        let src = [255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 255, 255, 255, 0, 0, 255];
        let out = bgra_to_nv12(&src, 8, (0, 0, 2, 2), 2, 2);
        assert_eq!(&out[..4], &[235, 16, 63, 32], "Y: white, black, red, blue (BT.709, limited range)");
        // The one chroma sample averages all four.
        let (cb, cr) = (out[4] as i32, out[5] as i32);
        assert!((cb - 150).abs() <= 1 && (cr - 153).abs() <= 1, "averaged chroma, worked out by hand: {cb} {cr}");
        let gray = bgra_to_nv12(&[128; 16], 8, (0, 0, 2, 2), 2, 2);
        assert_eq!((gray[4], gray[5]), (128, 128), "gray has no color");
    }

    #[test]
    fn crops_and_scales() {
        // A 4×2 image: the left half black, the right half white; its right half, at 2×2.
        let mut src = vec![0u8; 4 * 2 * 4];
        for y in 0..2 {
            for x in 2..4 {
                src[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let out = bgra_to_nv12(&src, 16, (2, 0, 2, 2), 2, 2);
        assert_eq!(&out[..4], &[235, 235, 235, 235], "only the cropped, white half");
        assert_eq!(soft_size(3840, 2160), (1280, 720));
        assert_eq!(soft_size(800, 600), (800, 600), "never scaled up");
    }
}
