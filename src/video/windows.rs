//! Windows capture and encode: DXGI Desktop Duplication of the main monitor, the GPU's video
//! processor for BGRA → NV12 (and any scaling), and the hardware HEVC encoder through Media
//! Foundation. Everything stays on the GPU until the encoded bytes come out.
//!
//! The loop, on one thread: take a new desktop image when there is one (Desktop Duplication only
//! delivers changes), answer the encoder's events (it asks for input and hands back output in its
//! own time: hardware encoders are asynchronous), and encode the latest image when it changed or a
//! device needs a keyframe, at most `fps` times a second. A still screen sends nothing until a
//! device asks for a keyframe; then the last image is encoded again as one.

use super::{access_unit, Settings};
use crate::input::Rect;
use crate::server::Hub;
use std::mem::ManuallyDrop;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{Interface, VARIANT};
use windows::Win32::Foundation::{BOOL, HMODULE, RECT, TRUE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

type Result<T> = std::result::Result<T, String>;

fn err<E: std::fmt::Display>(what: &'static str) -> impl Fn(E) -> String {
    move |e| format!("{what}: {e}")
}

pub fn start(hub: Arc<Hub>, settings: Settings, rect: Arc<Mutex<Rect>>) {
    std::thread::Builder::new()
        .name("video".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                    crate::warn!("Media Foundation didn't start ({e}); no picture can be sent.");
                    return;
                }
            }
            let mut last_error = String::new();
            // Once the graphics chip has turned out to have no HEVC encoder: Windows' software one.
            let mut software = false;
            loop {
                if !hub.wanted() {
                    if hub.stream.lock().unwrap().take().is_some() {
                        hub.stream_changed.store(true, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                crate::secure::attach_to_input_desktop();
                let result = if software {
                    super::soft::Soft::new(&hub, &rect).and_then(|mut s| s.run(&hub))
                } else {
                    Pipeline::new(&settings, &hub, &rect).and_then(|mut p| p.run(&hub, &rect))
                };
                if let Err(e) = &result {
                    if !software && (e.contains("no hardware HEVC") || e.contains("graphics device didn't start")) {
                        crate::say!("This PC's graphics chip has no HEVC encoder: trying Windows' software one.");
                        software = true;
                        continue;
                    }
                }
                match result {
                    Ok(()) => {}
                    Err(e) => {
                        *hub.video_error.lock().unwrap() = Some(e.clone());
                        if e != last_error {
                            crate::warn!("Picture: {e}. Trying again…");
                            last_error = e;
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
            }
        })
        .expect("video thread");
}

pub fn check_capture() {
    match unsafe { capture_one_image() } {
        Ok(text) => crate::say!("Screen capture works: {text}."),
        Err(e) => crate::warn!("Screen capture FAILED: {e}."),
    }
}

/// One desktop image from a plain Direct3D device, with none of the video parts, through the same
/// pass the picture uses (turned upright, sized from the real image).
unsafe fn capture_one_image() -> Result<String> {
    let (adapter, output, desc) = find_output(None)?;
    let mut device = None;
    let mut context = None;
    D3D11CreateDevice(
        &adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context),
    )
    .map_err(err("the graphics device didn't start"))?;
    let (device, context) = (device.ok_or("no graphics device")?, context.ok_or("no graphics context")?);
    let output1: IDXGIOutput1 = output.cast().map_err(err("this Windows can't capture the screen"))?;
    let duplication = output1.DuplicateOutput(&device).map_err(err("the capture wouldn't start"))?;
    let dd = duplication.GetDesc();
    let turn = rotation(dd.Rotation);
    let end = Instant::now() + Duration::from_secs(3);
    let mut image = None;
    while Instant::now() < end && image.is_none() {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match duplication.AcquireNextFrame(100, &mut info, &mut resource) {
            Ok(()) => {
                if let Some(r) = resource.filter(|_| info.LastPresentTime != 0) {
                    let t: ID3D11Texture2D = r.cast().map_err(err("desktop image"))?;
                    let mut d = D3D11_TEXTURE2D_DESC::default();
                    t.GetDesc(&mut d);
                    // Kept past the release: the duplication's own image is only lent until then.
                    let copy = texture(&device, d.Width, d.Height, d.Format, D3D11_BIND_SHADER_RESOURCE)?;
                    context.CopyResource(&copy, &t);
                    image = Some(copy);
                }
                let _ = duplication.ReleaseFrame();
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
            Err(e) => return Err(format!("the capture stopped: {e}")),
        }
    }
    let image = image.ok_or("no image came in 3 seconds")?;
    let mut d = D3D11_TEXTURE2D_DESC::default();
    image.GetDesc(&mut d);
    let (pw, ph) = super::hdr::picture_in((dd.ModeDesc.Width, dd.ModeDesc.Height), (d.Width, d.Height));
    let (uw, uh) = if turn % 2 == 1 { (ph, pw) } else { (pw, ph) };
    let shaders = super::hdr::Shaders::new(&device)?;
    let upright = texture(&device, uw, uh, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
    // Started at the announced size, as the picture is, so the pass has to follow the real one.
    let frame = texture(&device, dd.ModeDesc.Width, dd.ModeDesc.Height, d.Format, D3D11_BIND_SHADER_RESOURCE)?;
    let mut pass = super::hdr::ToneMap::new(&device, shaders, &frame, &upright, 1.0, false, turn, (0, 0))?;
    pass.take(&device, &context, &image)?;
    pass.draw(&context);
    // The safety net, on this screen: SILL_TEST_FAST_CAPTURE_BLACK makes the fast capture's image
    // count as black, to prove the plain copy takes over and fills the picture.
    let mut net = super::plain::Net::new(desc.DesktopCoordinates, (0, 0), false);
    let (_, plain_lit) = net.check(&device, &context, &upright, force_black())?;
    let read_desc = D3D11_TEXTURE2D_DESC {
        Width: uw, Height: uh, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING,
        BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0,
    };
    let mut read = None;
    device.CreateTexture2D(&read_desc, None, Some(&mut read)).map_err(err("reading the image back"))?;
    let read = read.ok_or("reading the image back")?;
    context.CopyResource(&read, &upright);
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(err("reading the image back"))?;
    let mut rows = Vec::with_capacity((uw * uh * 4) as usize);
    for y in 0..uh {
        rows.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add((y * map.RowPitch) as usize), (uw * 4) as usize));
    }
    context.Unmap(&read, 0);
    let lit = rows.chunks(4).filter(|p| p[0] > 8 || p[1] > 8 || p[2] > 8).count();
    let lit = lit * 100 / (uw * uh) as usize;
    let name = adapter.GetDesc1().map(|d| String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string()).unwrap_or_default();
    Ok(format!(
        "{}×{} announced, {}×{} image, turned {}°, upright {uw}×{uh}, {lit}% not black, from {name}; Windows' plain copy {:.0}% lit{}",
        dd.ModeDesc.Width, dd.ModeDesc.Height, d.Width, d.Height, turn * 90, plain_lit * 100.0,
        if net.for_good { ", and it took over from the black fast capture" } else { "" }
    ))
}

/// Tests only: the fast capture's images count as black, so the safety net (plain.rs) takes over.
fn force_black() -> bool {
    std::env::var_os("SILL_TEST_FAST_CAPTURE_BLACK").is_some()
}

/// DXGI_MODE_ROTATION as quarter turns: 1 = 90°, 2 = 180°, 3 = 270°.
fn rotation(r: DXGI_MODE_ROTATION) -> u32 {
    match r {
        DXGI_MODE_ROTATION_ROTATE90 => 1,
        DXGI_MODE_ROTATION_ROTATE180 => 2,
        DXGI_MODE_ROTATION_ROTATE270 => 3,
        _ => 0,
    }
}

struct Pipeline {
    /// Kept alive for the encoder and the video processor, which use it.
    _device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    /// The latest desktop image (BGRA, desktop size).
    desktop: ID3D11Texture2D,
    /// All displays: the other monitors, each drawn into `desktop` at its place.
    others: Vec<Other>,
    /// All displays: monitors the fast capture couldn't start on, shown by Windows' plain copy.
    lone: Vec<super::plain::Net>,
    /// The safety net for this monitor (plain.rs).
    main_net: super::plain::Net,
    /// Where this monitor is in the picture: (0, 0) except for all displays.
    main_at: (i32, i32),
    /// An HDR or sideways screen: the pass that makes `desktop` of its image (upright, 8-bit
    /// sRGB). None: the capture is copied straight into `desktop`.
    pass: Option<super::hdr::ToneMap>,
    /// Streaming all displays side by side.
    all: bool,
    /// This monitor's name, to remember its real image size by.
    name: [u16; 32],
    /// The PC's pointer drawn into the picture, when Sill's settings say so, and where it is.
    pointer: Option<super::hdr::Pointer>,
    pointer_at: Option<(i32, i32)>,
    drawing_pointer: bool,
    video_context: ID3D11VideoContext,
    processor: ID3D11VideoProcessor,
    input_view: ID3D11VideoProcessorInputView,
    /// NV12 surfaces for the encoder, used in turn so one being encoded is never overwritten.
    surfaces: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    next_surface: usize,
    encoder: Encoder,
    fps: u32,
    /// The chosen bitrate, before the network's scale (Adapt).
    bitrate: u32,
    /// The streamed window and where it was, when one streams.
    window: Option<(u32, RECT)>,
    /// The size the encoder was set up for, in screen pixels.
    encoded: (i32, i32),
    /// The captured monitor on the desktop.
    monitor: RECT,
}

/// One more monitor in the all-displays picture.
struct Other {
    duplication: IDXGIOutputDuplication,
    pass: super::hdr::ToneMap,
    /// Where it is in the picture.
    at: (i32, i32),
    /// Its first image has come in (said once in the log, as a black monitor is otherwise a mystery).
    seen: bool,
    /// Its safety net (plain.rs).
    net: super::plain::Net,
}

/// Monitors whose images turned out a different size than Windows announced: their real upright
/// size, by name, used from then on.
static REAL_SIZE: Mutex<Vec<([u16; 32], (u32, u32))>> = Mutex::new(Vec::new());

fn real_size(name: &[u16; 32]) -> Option<(u32, u32)> {
    REAL_SIZE.lock().unwrap().iter().find(|(n, _)| n == name).map(|x| x.1)
}

fn remember_size(name: [u16; 32], size: (u32, u32)) {
    let mut v = REAL_SIZE.lock().unwrap();
    v.retain(|(n, _)| *n != name);
    v.push((name, size));
}

fn union(a: RECT, b: RECT) -> RECT {
    RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }
}

/// This adapter's monitors on the desktop.
unsafe fn outputs_of(adapter: &IDXGIAdapter1) -> Vec<(IDXGIOutput, DXGI_OUTPUT_DESC)> {
    let mut v = Vec::new();
    let mut o = 0;
    while let Ok(output) = adapter.EnumOutputs(o) {
        if let Ok(d) = output.GetDesc() {
            if d.AttachedToDesktop.as_bool() {
                v.push((output, d));
            }
        }
        o += 1;
    }
    v
}

/// One more monitor captured for the all-displays picture: in 16-bit float when it's in HDR,
/// turned upright when it's sideways, drawn at `at`.
unsafe fn other(device: &ID3D11Device, output: &IDXGIOutput, desc: &DXGI_OUTPUT_DESC, shaders: &super::hdr::Shaders, desktop: &ID3D11Texture2D, at: (i32, i32)) -> Result<Other> {
    let hdr = super::hdr::is_hdr(output);
    let duplication = match hdr.then(|| output.cast::<IDXGIOutput5>().ok().and_then(|o| o.DuplicateOutput1(device, 0, &[DXGI_FORMAT_R16G16B16A16_FLOAT]).ok())).flatten() {
        Some(d) => d,
        None => output.cast::<IDXGIOutput1>().map_err(err("this Windows can't capture the screen"))?.DuplicateOutput(device).map_err(err("couldn't capture a monitor"))?,
    };
    let float = hdr && duplication.GetDesc().ModeDesc.Format == DXGI_FORMAT_R16G16B16A16_FLOAT;
    let dd = duplication.GetDesc();
    let turn = rotation(dd.Rotation);
    let frame = texture(device, dd.ModeDesc.Width, dd.ModeDesc.Height, if float { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_B8G8R8A8_UNORM }, D3D11_BIND_SHADER_RESOURCE)?;
    let scale = if float { super::hdr::white_scale(&desc.DeviceName) } else { 1.0 };
    let pass = super::hdr::ToneMap::new(device, shaders.clone(), &frame, desktop, scale, float, turn, at)?;
    crate::say!("Adding a monitor to All displays: {}×{} at ({}, {}), turned {}°{}.", dd.ModeDesc.Width, dd.ModeDesc.Height, at.0, at.1, turn * 90, if float { ", HDR" } else { "" });
    Ok(Other { duplication, pass, at, seen: false, net: super::plain::Net::new(desc.DesktopCoordinates, at, false) })
}

/// The part of `w` on the monitor.
fn clip(w: RECT, m: RECT) -> RECT {
    RECT { left: w.left.max(m.left), top: w.top.max(m.top), right: w.right.min(m.right), bottom: w.bottom.min(m.bottom) }
}

/// A rectangle on the desktop in the captured image's own pixels.
fn offset(c: RECT, m: RECT) -> RECT {
    RECT { left: c.left - m.left, top: c.top - m.top, right: c.right - m.left, bottom: c.bottom - m.top }
}

impl Pipeline {
    fn new(settings: &Settings, hub: &Hub, rect: &Mutex<Rect>) -> Result<Pipeline> {
        unsafe {
            // A window streams from whichever monitor holds its middle.
            let source = hub.source.lock().unwrap().clone();
            let wanted_bounds = match source {
                crate::protocol::StreamSource::Window { id } => crate::catalog::platform::bounds(id),
                _ => None,
            };
            // A window that can't be shown right now (minimized) shows nothing: never the whole
            // screen under that window's name. The picture waits, and comes back with the window.
            if matches!(source, crate::protocol::StreamSource::Window { .. }) && wanted_bounds.is_none_or(|b| b.right - b.left < 64 || b.bottom - b.top < 64) {
                return Err("the window streaming is minimized or too small".into());
            }
            let (adapter, output, desc) = find_output(wanted_bounds.map(|b| ((b.left + b.right) / 2, (b.top + b.bottom) / 2)))?;
            let r = desc.DesktopCoordinates;
            // All displays: this monitor and the graphics chip's others, side by side.
            let all = matches!(source, crate::protocol::StreamSource::Window { id } if id == crate::catalog::ALL_DISPLAYS);
            *rect.lock().unwrap() = Rect { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top };

            let mut device = None;
            let mut context = None;
            D3D11CreateDevice(
                &adapter, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context),
            )
            .map_err(err("the graphics device didn't start"))?;
            let device = device.ok_or("no graphics device")?;
            let context = context.ok_or("no graphics context")?;
            // The encoder uses the device from its own threads: Direct3D must lock around every call.
            let mt: ID3D11Multithread = context.cast().map_err(err("Direct3D multithread protection"))?;
            let _ = mt.SetMultithreadProtected(TRUE);

            let found: Vec<(IDXGIOutput, DXGI_OUTPUT_DESC)> = if all { outputs_of(&adapter).into_iter().filter(|(_, d)| d.DesktopCoordinates != r).collect() } else { vec![] };
            let whole = found.iter().fold(r, |u, (_, d)| union(u, d.DesktopCoordinates));
            if all {
                *rect.lock().unwrap() = Rect { left: whole.left, top: whole.top, width: whole.right - whole.left, height: whole.bottom - whole.top };
            }
            let main_at = (r.left - whole.left, r.top - whole.top);

            let output1: IDXGIOutput1 = output.cast().map_err(err("this Windows can't capture the screen"))?;
            // An HDR screen is captured as 16-bit floats and converted (hdr.rs); without the
            // shaders or the newer capture, it takes the plain one, too bright but working.
            let hdr_shaders = if super::hdr::is_hdr(&output) {
                super::hdr::Shaders::new(&device).map_err(|e| crate::warn!("This screen is in HDR, but {e}; its picture will look too bright.")).ok()
            } else {
                None
            };
            let float_capture = hdr_shaders.as_ref().and_then(|_| {
                output.cast::<IDXGIOutput5>().ok().and_then(|o| o.DuplicateOutput1(&device, 0, &[DXGI_FORMAT_R16G16B16A16_FLOAT]).ok())
            });
            let hdr_shaders = hdr_shaders.filter(|_| float_capture.is_some());
            let hdr = hdr_shaders.is_some();
            let duplication = match float_capture {
                Some(d) => d,
                None => output1.DuplicateOutput(&device).map_err(err(
                    "couldn't capture the screen (another app may be capturing it, or the lock screen or an administrator prompt is up)",
                ))?,
            };
            let dd = duplication.GetDesc();
            let (dw, dh) = (dd.ModeDesc.Width, dd.ModeDesc.Height);
            // A screen turned to portrait delivers its image as the panel scans it out; the pass turns
            // it upright (DXGI_MODE_ROTATION: 1 = 90°, 2 = 180°, 3 = 270°).
            let turn: u32 = rotation(dd.Rotation);
            let announced = if turn == 1 || turn == 3 { (dh, dw) } else { (dw, dh) };
            let (full_w, full_h) = if all {
                ((whole.right - whole.left) as u32, (whole.bottom - whole.top) as u32)
            } else {
                real_size(&desc.DeviceName).unwrap_or(announced)
            };
            let (mut uw, mut uh) = (full_w, full_h);
            // A window streams as its part of the screen (unless it's mostly off this monitor).
            let mut window = None;
            if let (crate::protocol::StreamSource::Window { id }, false) = (source, all) {
                if let Some(c) = wanted_bounds.map(|b| clip(b, r)).filter(|c| c.right - c.left >= 64 && c.bottom - c.top >= 64) {
                    uw = (c.right - c.left) as u32;
                    uh = (c.bottom - c.top) as u32;
                    *rect.lock().unwrap() = Rect { left: c.left, top: c.top, width: c.right - c.left, height: c.bottom - c.top };
                    window = Some((id, c));
                }
            }

            // The picture: the desktop, scaled down so its longer side is at most max_side, even sizes.
            let wish = *hub.settings.lock().unwrap();
            let fps = hub.stream_fps() as u32;
            let longest = if wish.capture_scale >= 2.0 { settings.max_side } else { settings.max_side.min(uw.max(uh)) / 2 };
            let scale = (longest as f64 / uw.max(uh) as f64).min(1.0);
            // Encoders turn down tiny pictures, so a small window is scaled up a little.
            let width = (((uw as f64 * scale) as u32) & !1).max(256);
            let height = (((uh as f64 * scale) as u32) & !1).max(256);

            let desktop = texture(&device, full_w, full_h, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET)?;
            let drawing_pointer = crate::prefs::get().show_pointer;
            let shaders = match hdr_shaders {
                Some(s) => Some(s),
                None if turn != 0 => Some(super::hdr::Shaders::new(&device).map_err(|e| format!("this screen is turned sideways, and {e}"))?),
                None if all => Some(super::hdr::Shaders::new(&device).map_err(|e| format!("all displays can't be shown together: {e}"))?),
                // The pointer is drawn over a clean copy each time it moves, so it needs the pass too.
                None if drawing_pointer => super::hdr::Shaders::new(&device).map_err(|e| crate::warn!("The pointer can't be drawn into the picture: {e}.")).ok(),
                None => None,
            };
            let pointer = match (&shaders, drawing_pointer) {
                (Some(s), true) => super::hdr::Pointer::new(&device, s.clone(), &desktop).map_err(|e| crate::warn!("The pointer can't be drawn into the picture: {e}.")).ok(),
                _ => None,
            };
            let mut others = Vec::new();
            let mut lone = Vec::new();
            if let Some(s) = &shaders {
                for (o, d) in &found {
                    let at = (d.DesktopCoordinates.left - whole.left, d.DesktopCoordinates.top - whole.top);
                    match other(&device, o, d, s, &desktop, at) {
                        Ok(x) => others.push(x),
                        Err(e) => {
                            crate::warn!("The fast capture couldn't start on the monitor at ({}, {}): {e}. Windows' plain copy shows it instead.", at.0, at.1);
                            lone.push(super::plain::Net::new(d.DesktopCoordinates, at, true));
                        }
                    }
                }
            }
            if all {
                crate::say!("Streaming all {} displays side by side.", others.len() + lone.len() + 1);
            }
            let pass = match shaders {
                Some(shaders) => {
                    let format = if hdr { DXGI_FORMAT_R16G16B16A16_FLOAT } else { DXGI_FORMAT_B8G8R8A8_UNORM };
                    let frame = texture(&device, dw, dh, format, D3D11_BIND_SHADER_RESOURCE)?;
                    let scale = if hdr { super::hdr::white_scale(&desc.DeviceName) } else { 1.0 };
                    let pass = super::hdr::ToneMap::new(&device, shaders, &frame, &desktop, scale, hdr, turn, main_at)?;
                    if hdr {
                        crate::say!("This screen is in HDR: its picture is converted for the device, with Windows' SDR white at {} nits.", (80.0 / scale).round());
                    }
                    if turn != 0 {
                        crate::say!("This screen is turned sideways: its picture is turned upright for the device.");
                    }
                    Some(pass)
                }
                None => None,
            };
            let video_device: ID3D11VideoDevice = device.cast().map_err(err("no video processor"))?;
            let video_context: ID3D11VideoContext = context.cast().map_err(err("no video processor"))?;
            let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: DXGI_RATIONAL { Numerator: fps, Denominator: 1 },
                InputWidth: full_w,
                InputHeight: full_h,
                OutputFrameRate: DXGI_RATIONAL { Numerator: fps, Denominator: 1 },
                OutputWidth: width,
                OutputHeight: height,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            };
            let processor_enum = video_device.CreateVideoProcessorEnumerator(&content).map_err(err("no video processor"))?;
            let processor = video_device.CreateVideoProcessor(&processor_enum, 0).map_err(err("no video processor"))?;
            // Without a destination rectangle a stream writes nothing at all (Microsoft's default is an
            // empty one), and the encoder would happily encode blank surfaces.
            let whole = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            video_context.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&whole));
            video_context.VideoProcessorSetOutputTargetRect(&processor, true, Some(&whole));
            video_context.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            if let Some((_, c)) = window {
                video_context.VideoProcessorSetStreamSourceRect(&processor, 0, true, Some(&offset(c, r)));
            }
            // Full-range RGB in; BT.709 limited-range YCbCr out. The stream itself leaves its colors
            // unspecified, as Chromium's does (setting them on the encoder has crashed AMD drivers),
            // which a decoder reads as BT.709 at HD sizes and up.
            video_context.VideoProcessorSetStreamColorSpace(&processor, 0, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: 0 });
            video_context.VideoProcessorSetOutputColorSpace(&processor, &D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: (1 << 2) | (1 << 4) });
            video_context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            let mut input_view = None;
            video_device
                .CreateVideoProcessorInputView(
                    &desktop, &processor_enum,
                    &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                        FourCC: 0,
                        ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                        Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } },
                    },
                    Some(&mut input_view),
                )
                .map_err(err("video processor input"))?;
            let mut surfaces = Vec::new();
            for _ in 0..8 {
                // Some drivers want to be told a surface feeds the encoder; older ones don't know the flag.
                let to_encoder = D3D11_BIND_FLAG(D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0);
                let t = texture(&device, width, height, DXGI_FORMAT_NV12, to_encoder)
                    .or_else(|_| texture(&device, width, height, DXGI_FORMAT_NV12, D3D11_BIND_RENDER_TARGET))?;
                let mut view = None;
                video_device
                    .CreateVideoProcessorOutputView(
                        &t, &processor_enum,
                        &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                            Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
                        },
                        Some(&mut view),
                    )
                    .map_err(err("video processor output"))?;
                surfaces.push((t, view.ok_or("video processor output")?));
            }

            let bitrate = (wish.bitrate as u64 * fps as u64 / 60) as u32;
            let scale = hub.adapt.lock().unwrap().scale;
            let encoder = Encoder::new(&device, &adapter, width, height, fps, (bitrate as f64 * scale) as u32, wish.prioritize_speed)?;
            *hub.stream.lock().unwrap() = Some(crate::protocol::RunningStream {
                width: width as i64,
                height: height as i64,
                fps: fps as i64,
                mbps: (bitrate / 1_000_000) as i64,
                on_virtual_display: false,
            });
            hub.stream_changed.store(true, Ordering::SeqCst);
            crate::say!("Streaming {}: {uw}×{uh} as {width}×{height} at up to {fps} fps, HEVC on {}.", if window.is_some() { "a window" } else { "the screen" }, encoder.name);
            Ok(Pipeline {
                _device: device, context, duplication, desktop, others, lone, main_net: super::plain::Net::new(r, main_at, false), main_at, pass, all, name: desc.DeviceName, pointer, pointer_at: None, drawing_pointer, video_context, processor,
                input_view: input_view.ok_or("video processor input")?, surfaces, next_surface: 0, encoder,
                fps,
                bitrate,
                encoded: (uw as i32, uh as i32),
                window,
                monitor: r,
            })
        }
    }

    /// This monitor's new image into `desktop`. An image of another size than the picture was
    /// built for (Windows announced a different one) ends this pipeline, and the next is built at
    /// the image's real size.
    unsafe fn take_main(&mut self, r: IDXGIResource) -> Result<()> {
        let t: ID3D11Texture2D = r.cast().map_err(err("desktop image"))?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        self.desktop.GetDesc(&mut d);
        let size = match &mut self.pass {
            Some(pass) => {
                pass.take(&self._device, &self.context, &t)?;
                pass.size()
            }
            None => {
                let mut got = D3D11_TEXTURE2D_DESC::default();
                t.GetDesc(&mut got);
                super::hdr::picture_in((d.Width, d.Height), (got.Width, got.Height))
            }
        };
        if !self.all && size != (d.Width, d.Height) {
            remember_size(self.name, size);
            return Err(format!("this screen's image is {}×{}, not the {}×{} Windows announced; starting again at its real size", size.0, size.1, d.Width, d.Height));
        }
        match &self.pass {
            Some(pass) => pass.draw(&self.context),
            None => {
                let area = D3D11_BOX { left: 0, top: 0, front: 0, right: d.Width, bottom: d.Height, back: 1 };
                self.context.CopySubresourceRegion(&self.desktop, 0, 0, 0, 0, &t, 0, Some(&area));
            }
        }
        Ok(())
    }

    /// Runs until nobody is connected (Ok) or the capture or encoder fails (Err: a new pipeline).
    fn run(&mut self, hub: &Hub, rect: &Mutex<Rect>) -> Result<()> {
        let interval = Duration::from_secs_f64(1.0 / self.fps as f64);
        let mut next_slot = Instant::now();
        let mut have_image = false;
        // The fast capture has sent this monitor's image (have_image can also come from the safety net).
        let mut main_seen = false;
        let force_black = force_black();
        let mut dirty = false;
        let mut timestamp: i64 = 0;
        let mut waiting_since: Option<Instant> = None;
        // A keyframe asked of the encoder, and how many had come out by then.
        let mut key_asked: Option<(Instant, u64)> = None;
        let mut resized: Option<Instant> = None;
        // Once a second: the quality against the network (Adapt), from how many frames went out.
        let mut second = Instant::now();
        let mut frames_then = hub.frames.load(Ordering::SeqCst);
        // A screen where nothing changes never sends a first image: ask what streams to draw again.
        let started = Instant::now();
        let mut nudged: Option<Instant> = None;
        while hub.wanted() {
            if !have_image && nudged.map_or(started.elapsed() > Duration::from_millis(300), |t| t.elapsed() > Duration::from_secs(1)) {
                crate::catalog::platform::repaint(self.window.map(|w| w.0));
                nudged = Some(Instant::now());
            }
            if hub.restart_picture.swap(false, Ordering::SeqCst) {
                return Ok(()); // new settings: the next pipeline takes them
            }
            // A streamed window: follow it as it moves; a new size means a new encoder, and a
            // window that's gone or minimized goes back to what the catalog says.
            if let Some((id, was)) = self.window {
                let now = crate::catalog::platform::bounds(id).map(|b| clip(b, self.monitor));
                match now {
                    Some(c) if c.right - c.left >= 64 && c.bottom - c.top >= 64 => {
                        if c != was {
                            unsafe { self.video_context.VideoProcessorSetStreamSourceRect(&self.processor, 0, true, Some(&offset(c, self.monitor))) };
                            *rect.lock().unwrap() = Rect { left: c.left, top: c.top, width: c.right - c.left, height: c.bottom - c.top };
                            self.window = Some((id, c));
                            dirty = true;
                            if (c.right - c.left, c.bottom - c.top) != self.encoded {
                                resized = Some(Instant::now());
                            }
                        }
                        // A new size needs a new encoder, once the size has settled: until then the
                        // picture follows, scaled, rather than freezing for the whole drag.
                        if resized.is_some_and(|t| t.elapsed() > Duration::from_millis(300)) {
                            return Ok(());
                        }
                    }
                    _ => return Ok(()),
                }
            }
            // 1. A new desktop image, if there is one (waits up to 4 ms).
            unsafe {
                let mut pointer_moved = false;
                let mut main_new = false;
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut resource: Option<IDXGIResource> = None;
                match self.duplication.AcquireNextFrame(4, &mut info, &mut resource) {
                    Ok(()) => {
                        if info.PointerShapeBufferSize > 0 {
                            if let (Some((rgba, w, h)), Some(p)) = (pointer_shape(&self.duplication, &info, hub), self.pointer.as_mut()) {
                                p.set_image(&self._device, &rgba, w, h);
                                pointer_moved = true;
                            }
                        }
                        if info.LastMouseUpdateTime != 0 {
                            let p = info.PointerPosition;
                            if p.Visible.as_bool() {
                                self.pointer_at = Some((p.Position.x + self.main_at.0, p.Position.y + self.main_at.1));
                            } else if self.others.is_empty() {
                                self.pointer_at = None; // with all displays, another monitor may have it
                            }
                            pointer_moved = true;
                        }
                        // A frame with no present time carries only the pointer: its image can be
                        // blank, and taking it as the first one left a quiet screen black for good.
                        let taken = match resource.filter(|_| info.LastPresentTime != 0 && !self.main_net.for_good) {
                            Some(r) => self.take_main(r).map(Some),
                            None => Ok(None),
                        };
                        let _ = self.duplication.ReleaseFrame();
                        if taken?.is_some() {
                            have_image = true;
                            main_seen = true;
                            dirty = true;
                            pointer_moved = true;
                            main_new = true;
                            if !self.main_net.checked {
                                if let Err(e) = self.main_net.check(&self._device, &self.context, &self.desktop, force_black) {
                                    crate::warn!("The picture couldn't be checked for black: {e}.");
                                }
                            }
                        }
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                    Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return Err("the screen changed (resolution, lock screen or an administrator prompt)".into()),
                    Err(e) => return Err(format!("screen capture stopped: {e}")),
                }
                // All displays: each other monitor's new image, drawn at its place. Asked every turn,
                // not only when this monitor changed, so a busy second screen beside a still first
                // one keeps moving.
                for o in self.others.iter_mut() {
                    let mut oi = DXGI_OUTDUPL_FRAME_INFO::default();
                    let mut res: Option<IDXGIResource> = None;
                    match o.duplication.AcquireNextFrame(0, &mut oi, &mut res) {
                        Ok(()) => {
                            let taken = match res.filter(|_| oi.LastPresentTime != 0 && !o.net.for_good) {
                                Some(r) => r.cast::<ID3D11Texture2D>().map_err(err("desktop image")).and_then(|t| o.pass.take(&self._device, &self.context, &t)).map(Some),
                                None => Ok(None),
                            };
                            if oi.LastMouseUpdateTime != 0 && oi.PointerPosition.Visible.as_bool() {
                                self.pointer_at = Some((oi.PointerPosition.Position.x + o.at.0, oi.PointerPosition.Position.y + o.at.1));
                                pointer_moved = true;
                            }
                            let _ = o.duplication.ReleaseFrame();
                            if taken?.is_some() {
                                o.pass.draw(&self.context);
                                if !o.seen {
                                    o.seen = true;
                                    let (w, h) = o.pass.size();
                                    crate::say!("The monitor at ({}, {}) sent its first image: {w}×{h}.", o.at.0, o.at.1);
                                }
                                if !o.net.checked {
                                    if let Err(e) = o.net.check(&self._device, &self.context, &self.desktop, force_black) {
                                        crate::warn!("The monitor at ({}, {}) couldn't be checked for black: {e}.", o.at.0, o.at.1);
                                    }
                                }
                                dirty = true;
                                pointer_moved = true;
                            }
                        }
                        Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {}
                        Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return Err("a screen changed (resolution, lock screen or an administrator prompt)".into()),
                        Err(e) => return Err(format!("screen capture stopped: {e}")),
                    }
                }
                // The safety net: the plain copy for monitors the fast capture leaves black or silent.
                if self.main_net.tick(main_seen, &self.context, &self.desktop) {
                    have_image = true;
                    dirty = true;
                    pointer_moved = true;
                }
                for o in self.others.iter_mut() {
                    if o.net.tick(o.seen, &self.context, &self.desktop) {
                        dirty = true;
                        pointer_moved = true;
                    }
                }
                for n in self.lone.iter_mut() {
                    if n.tick(true, &self.context, &self.desktop) {
                        dirty = true;
                        pointer_moved = true;
                    }
                }
                // The pointer over the picture: the clean image again, then the pointer where it is.
                if let (true, true, Some(p), Some(pass)) = (pointer_moved, have_image, &self.pointer, &self.pass) {
                    let net_showing = self.main_net.showing() || !self.lone.is_empty() || self.others.iter().any(|o| o.net.showing());
                    if !main_new || !self.others.is_empty() || net_showing {
                        if self.main_net.showing() {
                            self.main_net.put(&self.context, &self.desktop);
                        } else {
                            pass.draw(&self.context);
                        }
                        for o in &self.others {
                            if o.net.showing() {
                                o.net.put(&self.context, &self.desktop);
                            } else {
                                o.pass.draw(&self.context);
                            }
                        }
                        for n in &self.lone {
                            n.put(&self.context, &self.desktop);
                        }
                    }
                    if let Some((x, y)) = self.pointer_at {
                        p.draw(&self.context, x, y);
                    }
                    dirty = true;
                }
            }
            if second.elapsed() >= Duration::from_secs(1) {
                second = Instant::now();
                if crate::prefs::get().show_pointer != self.drawing_pointer {
                    return Ok(()); // the pointer setting changed: a new pipeline draws it, or doesn't
                }
                let frames = hub.frames.load(Ordering::SeqCst);
                let sent = (frames - frames_then) as i64;
                frames_then = frames;
                if let Some(scale) = hub.adapt.lock().unwrap().tick(sent) {
                    let rate = (self.bitrate as f64 * scale) as u32;
                    if unsafe { self.encoder.set_bitrate(rate) } {
                        crate::say!("Picture quality {} to {}% for the network.", if scale < 1.0 { "set" } else { "back" }, (scale * 100.0).round());
                    }
                }
            }
            // 2. What the encoder said meanwhile.
            unsafe { self.encoder.pump(hub)? };
            // 3. Encode, when there is something to send and the encoder takes input.
            // An encoder that stops asking for input while a frame waits has failed (a driver reset
            // can do that without a word): start again rather than freeze the picture.
            if have_image && (dirty || hub.keyframe_pending()) && self.encoder.wants_input == 0 {
                if waiting_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) {
                    return Err("the encoder stopped taking frames".into());
                }
            } else {
                waiting_since = None;
            }
            if have_image && self.encoder.wants_input > 0 && Instant::now() >= next_slot {
                let key = hub.take_keyframe_request();
                if dirty || key {
                    if self.encode(timestamp, key)? {
                        timestamp += 10_000_000 / self.fps as i64;
                        dirty = false;
                        if key {
                            key_asked = Some((Instant::now(), hub.keyframes.load(Ordering::SeqCst)));
                        }
                    } else if key {
                        hub.request_keyframe(); // refused this time: the frame goes in again
                    }
                    next_slot = (next_slot + interval).max(Instant::now());
                }
            }
            // Hardware encoders can drop a frame without a word, and on a still screen nothing else
            // would ever ask again: a device would stay blank.
            if let Some((at, count)) = key_asked {
                if hub.keyframes.load(Ordering::SeqCst) > count {
                    key_asked = None;
                } else if at.elapsed() > Duration::from_millis(500) {
                    hub.request_keyframe();
                    key_asked = None;
                }
            }
        }
        Ok(())
    }

    /// Whether the encoder took the frame.
    fn encode(&mut self, timestamp: i64, keyframe: bool) -> Result<bool> {
        unsafe {
            let (surface, view) = &self.surfaces[self.next_surface];
            self.next_surface = (self.next_surface + 1) % self.surfaces.len();
            let stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: TRUE,
                OutputIndex: 0,
                InputFrameOrField: 0,
                PastFrames: 0,
                FutureFrames: 0,
                ppPastSurfaces: std::ptr::null_mut(),
                pInputSurface: ManuallyDrop::new(Some(self.input_view.clone())),
                ppFutureSurfaces: std::ptr::null_mut(),
                ppPastSurfacesRight: std::ptr::null_mut(),
                pInputSurfaceRight: ManuallyDrop::new(None),
                ppFutureSurfacesRight: std::ptr::null_mut(),
            };
            let mut streams = [stream];
            let blt = self.video_context.VideoProcessorBlt(&self.processor, view, 0, &streams);
            ManuallyDrop::drop(&mut streams[0].pInputSurface);
            blt.map_err(err("color conversion"))?;
            self.context.Flush(); // the encoder reads the surface from another thread
            self.encoder.encode(surface, timestamp, 10_000_000 / self.fps as i64, keyframe)
        }
    }
}

/// For the software path (soft.rs): the same monitor choice and pointer shapes.
pub(super) unsafe fn find_output_pub(point: Option<(i32, i32)>) -> Result<(IDXGIAdapter1, IDXGIOutput, DXGI_OUTPUT_DESC)> {
    find_output(point)
}
pub(super) unsafe fn pointer_shape_pub(duplication: &IDXGIOutputDuplication, info: &DXGI_OUTDUPL_FRAME_INFO, hub: &Hub) -> Option<(Vec<u8>, u32, u32)> {
    pointer_shape(duplication, info, hub)
}

/// Hands the pointer's new shape to the hub, in points as a device draws it.
/// The pointer's new shape: sent to the devices, and handed back (RGBA, width, height) to draw.
unsafe fn pointer_shape(duplication: &IDXGIOutputDuplication, info: &DXGI_OUTDUPL_FRAME_INFO, hub: &Hub) -> Option<(Vec<u8>, u32, u32)> {
    use crate::cursor::{blob, png, to_rgba, Shape};
    let mut buffer = vec![0u8; info.PointerShapeBufferSize as usize];
    let mut needed = 0u32;
    let mut shape = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
    if duplication.GetFramePointerShape(buffer.len() as u32, buffer.as_mut_ptr() as *mut _, &mut needed, &mut shape).is_err() {
        return None;
    }
    let kind = match DXGI_OUTDUPL_POINTER_SHAPE_TYPE(shape.Type as i32) {
        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME => Shape::Monochrome,
        DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR => Shape::Color,
        _ => Shape::MaskedColor,
    };
    let (rgba, height) = to_rgba(kind, shape.Width as usize, shape.Height as usize, shape.Pitch as usize, &buffer)?;
    let image = png(shape.Width, height as u32, &rgba)?;
    let points = 96.0 / windows::Win32::UI::HiDpi::GetDpiForSystem().max(96) as f32;
    hub.set_cursor(blob(
        shape.HotSpot.x as f32 * points, shape.HotSpot.y as f32 * points, shape.Width as f32 * points, height as f32 * points, &image,
    ));
    Some((rgba, shape.Width, height as u32))
}

unsafe fn texture(device: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut t = None;
    device.CreateTexture2D(&desc, None, Some(&mut t)).map_err(err("couldn't make a video surface"))?;
    t.ok_or_else(|| "couldn't make a video surface".to_string())
}

/// The first real graphics chip's name.
pub fn gpu_name() -> Option<String> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut a = 0;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            if let Ok(d) = adapter.GetDesc1() {
                let name = String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string();
                if !name.contains("Microsoft Basic") {
                    return Some(name);
                }
            }
            a += 1;
        }
        None
    }
}

/// The monitor holding `point`, else the one whose top-left corner is the desktop's origin:
/// Windows' main display.
unsafe fn find_output(point: Option<(i32, i32)>) -> Result<(IDXGIAdapter1, IDXGIOutput, DXGI_OUTPUT_DESC)> {
    let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(err("DXGI didn't start"))?;
    let mut first = None;
    let mut a = 0;
    while let Ok(adapter) = factory.EnumAdapters1(a) {
        let mut o = 0;
        while let Ok(output) = adapter.EnumOutputs(o) {
            let desc = output.GetDesc().map_err(err("display description"))?;
            if desc.AttachedToDesktop.as_bool() {
                let d = desc.DesktopCoordinates;
                if let Some((x, y)) = point {
                    if x >= d.left && x < d.right && y >= d.top && y < d.bottom {
                        return Ok((adapter, output, desc));
                    }
                }
                let main = d.left == 0 && d.top == 0;
                if main || first.is_none() {
                    first = Some((adapter.clone(), output, desc));
                }
            }
            o += 1;
        }
        a += 1;
    }
    first.ok_or_else(|| "no display is connected".to_string())
}

// ---- The encoder --------------------------------------------------------------------------------

struct Encoder {
    transform: IMFTransform,
    events: IMFMediaEventGenerator,
    codec: Option<ICodecAPI>,
    /// Input requests not answered yet (the encoder's NeedInput events).
    wants_input: u32,
    provides_samples: bool,
    output_size: u32,
    /// The latest VPS, SPS and PPS, for a keyframe that comes without them.
    parameter_sets: Option<Vec<Vec<u8>>>,
    name: String,
    activate: IMFActivate,
    _manager: IMFDXGIDeviceManager,
}

impl Drop for Encoder {
    /// Asynchronous encoders must be shut down before release, or the hardware session can outlive
    /// them (and consumer GPUs allow only a few at once).
    fn drop(&mut self) {
        unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            if let Ok(s) = self.transform.cast::<IMFShutdown>() {
                let _ = s.Shutdown();
            }
            let _ = self.activate.ShutdownObject();
        }
    }
}

const NEED_INPUT: u32 = 601; // METransformNeedInput
const HAVE_OUTPUT: u32 = 602; // METransformHaveOutput

impl Encoder {
    unsafe fn new(device: &ID3D11Device, adapter: &IDXGIAdapter1, width: u32, height: u32, fps: u32, bitrate: u32, speed: bool) -> Result<Encoder> {
        let mut token = 0u32;
        let mut manager = None;
        MFCreateDXGIDeviceManager(&mut token, &mut manager).map_err(err("Media Foundation device manager"))?;
        let manager = manager.ok_or("Media Foundation device manager")?;
        manager.ResetDevice(device, token).map_err(err("Media Foundation device manager"))?;

        let input = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_NV12 };
        let output = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_HEVC };
        let activates = list_encoders(adapter, &input, &output);
        if activates.is_empty() {
            return Err("this PC's graphics chip has no hardware HEVC (H.265) encoder, which Sill needs".into());
        }
        let mut problems = Vec::new();
        for activate in &activates {
            let name = friendly_name(activate);
            match Self::configure(activate, &manager, width, height, fps, bitrate, speed) {
                Ok((transform, events, codec, provides_samples, output_size)) => {
                    return Ok(Encoder {
                        transform, events, codec, wants_input: 0, provides_samples, output_size,
                        parameter_sets: None, name, activate: activate.clone(), _manager: manager,
                    })
                }
                Err(e) => {
                    let _ = activate.ShutdownObject();
                    problems.push(format!("{name}: {e}"));
                }
            }
        }
        Err(format!("no HEVC encoder would start ({})", problems.join("; ")))
    }

    #[allow(clippy::type_complexity)]
    unsafe fn configure(
        activate: &IMFActivate, manager: &IMFDXGIDeviceManager, width: u32, height: u32, fps: u32, bitrate: u32, speed: bool,
    ) -> Result<(IMFTransform, IMFMediaEventGenerator, Option<ICodecAPI>, bool, u32)> {
        let transform: IMFTransform = activate.ActivateObject().map_err(err("activate"))?;
        let attributes = transform.GetAttributes().map_err(err("attributes"))?;
        // Hardware encoders are asynchronous: they ask for input and announce output as events.
        if attributes.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) == 0 {
            return Err("not an asynchronous (hardware) encoder".into());
        }
        attributes.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1).map_err(err("unlock"))?;
        let _ = attributes.SetUINT32(&MF_LOW_LATENCY, speed as u32);
        transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize).map_err(err("Direct3D"))?;

        // Real time: no B-frames, a keyframe only when asked (or every 4 s). Prioritize Speed (the
        // iPad's switch, for games): low latency, a steady rate and a buffer of about one frame, the
        // encoder at its fastest. Off: the encoder takes the time it needs for the best picture, at a
        // rate that may rise for a moment on detail. Set before the media types, which some encoders
        // read them at. One that refuses a setting still works, at its own default, which the log says.
        let codec = transform.cast::<ICodecAPI>().ok();
        let apply = || -> Vec<&'static str> {
            let Some(c) = &codec else { return vec![] };
            let (mode, quality) = if speed { (eAVEncCommonRateControlMode_CBR.0 as u32, 0u32) } else { (eAVEncCommonRateControlMode_PeakConstrainedVBR.0 as u32, 100u32) };
            [
                ("rate control", c.SetValue(&CODECAPI_AVEncCommonRateControlMode, &VARIANT::from(mode))),
                ("bitrate", c.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bitrate))),
                ("peak bitrate", if speed { Ok(()) } else { c.SetValue(&CODECAPI_AVEncCommonMaxBitRate, &VARIANT::from(bitrate / 2 * 3)) }),
                ("buffer", if speed { c.SetValue(&CODECAPI_AVEncCommonBufferSize, &VARIANT::from(bitrate / fps.max(1) * 2)) } else { Ok(()) }),
                ("no B-frames", c.SetValue(&CODECAPI_AVEncMPVDefaultBPictureCount, &VARIANT::from(0u32))),
                ("keyframe interval", c.SetValue(&CODECAPI_AVEncMPVGOPSize, &VARIANT::from(fps * 4))),
                ("low latency", c.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(speed))),
                ("quality vs speed", c.SetValue(&CODECAPI_AVEncCommonQualityVsSpeed, &VARIANT::from(quality))),
            ]
            .into_iter()
            .filter_map(|(what, r)| r.is_err().then_some(what))
            .collect()
        };
        apply();
        let size = ((width as u64) << 32) | height as u64;
        let rate = ((fps as u64) << 32) | 1;
        let out = MFCreateMediaType().map_err(err("media type"))?;
        out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err("output type"))?;
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_HEVC).map_err(err("output type"))?;
        out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(err("output type"))?;
        out.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(err("output type"))?;
        out.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(err("output type"))?;
        out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(err("output type"))?;
        out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err("output type"))?;
        out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH265VProfile_Main_420_8.0 as u32).map_err(err("output type"))?;
        transform.SetOutputType(0, &out, 0).map_err(err("the encoder refused the HEVC format"))?;

        let inp = MFCreateMediaType().map_err(err("media type"))?;
        inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err("input type"))?;
        inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(err("input type"))?;
        inp.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(err("input type"))?;
        inp.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(err("input type"))?;
        inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(err("input type"))?;
        inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err("input type"))?;
        if let Err(first) = transform.SetInputType(0, &inp, 0) {
            // Some encoders take only a type they handed out themselves.
            let mut taken = false;
            for i in 0..64 {
                let Ok(t) = transform.GetInputAvailableType(0, i) else { break };
                if t.GetGUID(&MF_MT_SUBTYPE).ok() == Some(MFVideoFormat_NV12) {
                    t.SetUINT64(&MF_MT_FRAME_SIZE, size).map_err(err("input type"))?;
                    t.SetUINT64(&MF_MT_FRAME_RATE, rate).map_err(err("input type"))?;
                    taken = transform.SetInputType(0, &t, 0).is_ok();
                    break;
                }
            }
            if !taken {
                return Err(format!("the encoder refused the picture format: {first}"));
            }
        }
        // Again, for encoders that only take these once both types are set; what they still
        // refuse, they keep at their own default, and the log says so.
        let refused = apply();
        if !refused.is_empty() {
            crate::say!("({} kept its own settings for: {}.)", friendly_name(activate), refused.join(", "));
        }

        let info = transform.GetOutputStreamInfo(0).map_err(err("output stream"))?;
        let provides = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32) != 0;
        transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0).map_err(err("start"))?;
        transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0).map_err(err("start"))?;
        let events = transform.cast::<IMFMediaEventGenerator>().map_err(err("events"))?;
        Ok((transform, events, codec, provides, info.cbSize.max(1 << 20)))
    }

    /// Handles every event the encoder has queued, without waiting.
    /// A new rate while running (the network got slower or faster). False: the encoder refused.
    unsafe fn set_bitrate(&self, bitrate: u32) -> bool {
        self.codec.as_ref().is_some_and(|c| c.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &VARIANT::from(bitrate)).is_ok())
    }

    unsafe fn pump(&mut self, hub: &Hub) -> Result<()> {
        let events = self.events.clone();
        loop {
            let event = match events.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                Ok(e) => e,
                Err(e) if e.code() == MF_E_NO_EVENTS_AVAILABLE => return Ok(()),
                Err(e) => return Err(format!("the encoder stopped: {e}")),
            };
            if let Ok(status) = event.GetStatus() {
                status.ok().map_err(err("the encoder reported a failure"))?;
            }
            match event.GetType().map_err(err("encoder event"))? {
                t if t == MEError.0 as u32 => return Err("the encoder reported an error".into()),
                NEED_INPUT => self.wants_input += 1,
                HAVE_OUTPUT => self.output(hub)?,
                _ => {}
            }
        }
    }

    /// Whether it took the frame: an encoder may turn input down even after asking for it.
    unsafe fn encode(&mut self, surface: &ID3D11Texture2D, time: i64, duration: i64, keyframe: bool) -> Result<bool> {
        if keyframe {
            if let Some(c) = &self.codec {
                let _ = c.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &VARIANT::from(1u32));
            }
        }
        let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, surface, 0, BOOL(0)).map_err(err("encoder input"))?;
        buffer.SetCurrentLength(buffer.GetMaxLength().map_err(err("encoder input"))?).map_err(err("encoder input"))?;
        let sample = MFCreateSample().map_err(err("encoder input"))?;
        sample.AddBuffer(&buffer).map_err(err("encoder input"))?;
        sample.SetSampleTime(time).map_err(err("encoder input"))?;
        sample.SetSampleDuration(duration).map_err(err("encoder input"))?;
        match self.transform.ProcessInput(0, &sample, 0) {
            Ok(()) => {
                self.wants_input = self.wants_input.saturating_sub(1);
                Ok(true)
            }
            Err(e) if e.code() == MF_E_NOTACCEPTING => Ok(false),
            Err(e) => Err(format!("the encoder refused a frame: {e}")),
        }
    }

    /// Takes one encoded access unit and sends it to every device.
    unsafe fn output(&mut self, hub: &Hub) -> Result<()> {
        let sample = if self.provides_samples {
            None
        } else {
            let s = MFCreateSample().map_err(err("encoder output"))?;
            s.AddBuffer(&MFCreateMemoryBuffer(self.output_size).map_err(err("encoder output"))?).map_err(err("encoder output"))?;
            Some(s)
        };
        let mut buffers = [MFT_OUTPUT_DATA_BUFFER { dwStreamID: 0, pSample: ManuallyDrop::new(sample), dwStatus: 0, pEvents: ManuallyDrop::new(None) }];
        let mut status = 0u32;
        let r = self.transform.ProcessOutput(0, &mut buffers, &mut status);
        let sample = ManuallyDrop::take(&mut buffers[0].pSample);
        drop(ManuallyDrop::take(&mut buffers[0].pEvents));
        match r {
            Ok(()) => {}
            Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                // The encoder settled its output format: take what it offers and go on.
                let t = self.transform.GetOutputAvailableType(0, 0).map_err(err("encoder format"))?;
                self.transform.SetOutputType(0, &t, 0).map_err(err("encoder format"))?;
                self.parameter_sets = None;
                let info = self.transform.GetOutputStreamInfo(0).map_err(err("output stream"))?;
                self.provides_samples = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0 as u32) != 0;
                self.output_size = info.cbSize.max(1 << 20);
                return Ok(());
            }
            Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
            Err(e) => return Err(format!("the encoder failed: {e}")),
        }
        let Some(sample) = sample else { return Ok(()) };
        let buffer = sample.ConvertToContiguousBuffer().map_err(err("encoder output"))?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        buffer.Lock(&mut ptr, None, Some(&mut len)).map_err(err("encoder output"))?;
        let bytes = std::slice::from_raw_parts(ptr, len as usize).to_vec();
        let _ = buffer.Unlock();

        let au = access_unit(&bytes);
        if au.frame.is_empty() {
            return Ok(());
        }
        if let Some(ps) = au.parameter_sets {
            self.parameter_sets = Some(ps);
        } else if au.is_keyframe && self.parameter_sets.is_none() {
            self.parameter_sets = self.sequence_header();
        }
        let ps = if au.is_keyframe {
            match &self.parameter_sets {
                Some(sets) => Some(crate::protocol::encode_parameter_sets(4, sets)),
                None => return Err("the encoder's keyframe came without its parameter sets".into()),
            }
        } else {
            None
        };
        hub.broadcast_frame(&au.frame, au.is_keyframe, ps);
        Ok(())
    }

    /// VPS, SPS and PPS from the output type, for encoders that keep them out of the stream.
    unsafe fn sequence_header(&self) -> Option<Vec<Vec<u8>>> {
        let t = self.transform.GetOutputCurrentType(0).ok()?;
        let n = t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER).ok()?;
        let mut blob = vec![0u8; n as usize];
        t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut blob, None).ok()?;
        access_unit(&blob).parameter_sets
    }
}

/// The hardware HEVC encoders of this graphics chip (on a laptop with two, the other can't use its
/// surfaces). Falls back to every encoder where Windows can't filter by chip.
unsafe fn list_encoders(adapter: &IDXGIAdapter1, input: &MFT_REGISTER_TYPE_INFO, output: &MFT_REGISTER_TYPE_INFO) -> Vec<IMFActivate> {
    let flags = MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER;
    let collect = |list: *mut Option<IMFActivate>, count: u32| -> Vec<IMFActivate> {
        if list.is_null() {
            return vec![];
        }
        let v = std::slice::from_raw_parts_mut(list, count as usize).iter_mut().filter_map(|a| a.take()).collect();
        CoTaskMemFree(Some(list as _));
        v
    };
    let mut attributes = None;
    if let (Ok(desc), Ok(())) = (adapter.GetDesc1(), MFCreateAttributes(&mut attributes, 1)) {
        if let Some(a) = attributes {
            let luid = [desc.AdapterLuid.LowPart.to_le_bytes(), (desc.AdapterLuid.HighPart as u32).to_le_bytes()].concat();
            let mut list = std::ptr::null_mut();
            let mut count = 0u32;
            if a.SetBlob(&MFT_ENUM_ADAPTER_LUID, &luid).is_ok()
                && MFTEnum2(MFT_CATEGORY_VIDEO_ENCODER, flags, Some(input), Some(output), &a, &mut list, &mut count).is_ok()
            {
                let v = collect(list, count);
                if !v.is_empty() {
                    return v;
                }
            }
        }
    }
    let mut list = std::ptr::null_mut();
    let mut count = 0u32;
    match MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, flags, Some(input), Some(output), &mut list, &mut count) {
        Ok(()) => collect(list, count),
        Err(_) => vec![],
    }
}

unsafe fn friendly_name(a: &IMFActivate) -> String {
    let mut buf = [0u16; 256];
    let mut len = 0u32;
    if a.GetString(&MFT_FRIENDLY_NAME_Attribute, &mut buf, Some(&mut len)).is_ok() {
        return String::from_utf16_lossy(&buf[..len as usize]);
    }
    "the hardware encoder".into()
}
