//! An HDR screen, streamed as the SDR picture a device shows. With HDR on, Windows composes the
//! desktop in scRGB: linear light where 1.0 is 80 nits, and the desktop's own white sits at the
//! "SDR content brightness" set in Windows' display settings, often 200 nits or more. The plain
//! capture hands that over squeezed into 8 bits as if 1.0 were white, which comes out far too
//! bright. So an HDR screen is captured as 16-bit floats instead, and one GPU pass divides by
//! Windows' own SDR white and writes sRGB, the picture the rest of the pipeline already takes.
//!
//! The same pass turns a sideways (portrait) screen upright: Desktop Duplication delivers such a
//! screen as the panel scans it out. Turning it here, rather than asking the video processor to,
//! works on every graphics chip (some processors can't rotate, and gave a black picture).

use windows::core::{s, Interface, PCSTR};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

type Result<T> = std::result::Result<T, String>;

/// Whether Windows runs this monitor in HDR.
pub fn is_hdr(output: &IDXGIOutput) -> bool {
    unsafe { output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()).is_ok_and(|d| d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) }
}

/// What scRGB is multiplied by so the monitor's SDR white becomes 1.0. Windows reports that white
/// in thousandths of 80 nits; when it can't be read, 200 nits, a common setting.
pub fn white_scale(device_name: &[u16; 32]) -> f32 {
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
            return 0.4;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) != ERROR_SUCCESS {
            return 0.4;
        }
        for path in &paths[..np as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 || source.viewGdiDeviceName != *device_name {
                continue;
            }
            let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
            white.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL;
            white.header.size = std::mem::size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32;
            white.header.adapterId = path.targetInfo.adapterId;
            white.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut white.header) == 0 && white.SDRWhiteLevel >= 1000 {
                return 1000.0 / white.SDRWhiteLevel as f32;
            }
        }
        0.4
    }
}

const SHADER: &str = r#"
Texture2D<float4> screen : register(t0);
cbuffer Look : register(b0) { float scale; uint hdr; uint turn; uint unused; int2 offset; int2 unused3; };
float4 vs(uint id : SV_VertexID) : SV_Position {
    float2 uv = float2((id << 1) & 2, id & 2);
    return float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
}
float4 ps(float4 at : SV_Position) : SV_Target {
    // Where this upright pixel is in the panel's image (DXGI_MODE_ROTATION 1, 2, 3: 90, 180, 270),
    // as Microsoft's Desktop Duplication sample turns it.
    uint w, h;
    screen.GetDimensions(w, h);
    uint2 p = uint2(int2(at.xy) - offset);
    uint2 s = p;
    if (turn == 1) s = uint2(p.y, h - 1 - p.x);
    else if (turn == 2) s = uint2(w - 1 - p.x, h - 1 - p.y);
    else if (turn == 3) s = uint2(w - 1 - p.y, p.x);
    float4 raw = screen.Load(int3(s, 0));
    if (hdr == 0) return float4(raw.rgb, 1);
    // The desktop's white becomes 1.0; brighter highlights clip at white, as Windows' own SDR
    // screenshots of an HDR screen do (easing them would dim every white window).
    float3 c = saturate(raw.rgb * scale);
    float3 low = c * 12.92;
    float3 high = 1.055 * pow(c, 1.0 / 2.4) - 0.055;
    return float4(c <= 0.0031308 ? low : high, 1);
}
// The PC's pointer, drawn over the picture: the viewport is the pointer's rectangle.
Texture2D<float4> pointerImage : register(t1);
cbuffer PointerAt : register(b1) { int2 origin; int2 unused2; };
float4 ps_pointer(float4 at : SV_Position) : SV_Target {
    return pointerImage.Load(int3(int2(at.xy) - origin, 0));
}
"#;

unsafe fn compile(entry: PCSTR, target: PCSTR) -> Result<ID3DBlob> {
    let (mut code, mut errors) = (None, None);
    let r = D3DCompile(SHADER.as_ptr() as *const _, SHADER.len(), s!("hdr"), None, None, entry, target, 0, 0, &mut code, Some(&mut errors));
    if let Err(e) = r {
        let detail = errors.map(|b| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize())).to_string());
        return Err(format!("the HDR shader didn't compile: {e} {}", detail.unwrap_or_default()));
    }
    code.ok_or_else(|| "the HDR shader didn't compile".into())
}

unsafe fn bytes(b: &ID3DBlob) -> &[u8] {
    std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize())
}

/// The pass from the captured image (16-bit float for HDR, else 8-bit) to the upright 8-bit sRGB one.
pub struct ToneMap {
    shaders: Shaders,
    look: ID3D11Buffer,
    /// The captured image's copy, which the pass reads.
    frame: ID3D11Texture2D,
    turn: u32,
    /// The size Windows announced for the screen's images (the first copy's size).
    announced: (u32, u32),
    source: ID3D11ShaderResourceView,
    target: ID3D11RenderTargetView,
    size: (u32, u32),
    at: (i32, i32),
}

/// The pass's two shaders, made first: without them an HDR screen takes the plain capture.
#[derive(Clone)]
pub struct Shaders {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    ps_pointer: ID3D11PixelShader,
}

impl Shaders {
    pub unsafe fn new(device: &ID3D11Device) -> Result<Shaders> {
        let e = |e: windows::core::Error| format!("HDR shader: {e}");
        let (vsb, psb, ppb) = (compile(s!("vs"), s!("vs_5_0"))?, compile(s!("ps"), s!("ps_5_0"))?, compile(s!("ps_pointer"), s!("ps_5_0"))?);
        let (mut vs, mut ps, mut pp) = (None, None, None);
        device.CreateVertexShader(bytes(&vsb), None, Some(&mut vs)).map_err(e)?;
        device.CreatePixelShader(bytes(&psb), None, Some(&mut ps)).map_err(e)?;
        device.CreatePixelShader(bytes(&ppb), None, Some(&mut pp)).map_err(e)?;
        Ok(Shaders { vs: vs.ok_or("HDR shader")?, ps: ps.ok_or("HDR shader")?, ps_pointer: pp.ok_or("pointer shader")? })
    }
}

impl ToneMap {
    /// `hdr`: `from` is scRGB, multiplied by `scale`; `turn`: the screen's DXGI_MODE_ROTATION, 0 to 3;
    /// `at`: where the upright image goes in `to` (all displays side by side), else (0, 0).
    pub unsafe fn new(device: &ID3D11Device, shaders: Shaders, from: &ID3D11Texture2D, to: &ID3D11Texture2D, scale: f32, hdr: bool, turn: u32, at: (i32, i32)) -> Result<ToneMap> {
        let e = |what: &'static str| move |e: windows::core::Error| format!("{what}: {e}");
        let values = [scale.to_bits(), hdr as u32, turn.min(3), 0, at.0 as u32, at.1 as u32, 0, 0];
        let desc = D3D11_BUFFER_DESC { ByteWidth: 32, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: values.as_ptr() as *const _, ..Default::default() };
        let mut look = None;
        device.CreateBuffer(&desc, Some(&data), Some(&mut look)).map_err(e("HDR settings"))?;
        let (mut source, mut target) = (None, None);
        device.CreateShaderResourceView(from, None, Some(&mut source)).map_err(e("HDR image"))?;
        device.CreateRenderTargetView(to, None, Some(&mut target)).map_err(e("HDR image"))?;
        // The upright image's size, from the captured one's.
        let mut d = D3D11_TEXTURE2D_DESC::default();
        from.GetDesc(&mut d);
        let (w, h) = if turn % 2 == 1 { (d.Height, d.Width) } else { (d.Width, d.Height) };
        Ok(ToneMap {
            shaders,
            look: look.ok_or("HDR settings")?,
            frame: from.clone(),
            turn,
            announced: (d.Width, d.Height),
            source: source.ok_or("HDR image")?,
            target: target.ok_or("HDR image")?,
            size: (w, h),
            at,
        })
    }

    /// The upright image's size.
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Takes a new captured image. Its copy is made again whenever the image's size or format
    /// isn't the copy's: Windows' announced size can differ from the images it sends (a sideways
    /// screen's has), and a copy between different sizes silently does nothing, leaving black.
    pub unsafe fn take(&mut self, device: &ID3D11Device, context: &ID3D11DeviceContext, image: &ID3D11Texture2D) -> Result<()> {
        let (mut have, mut got) = (D3D11_TEXTURE2D_DESC::default(), D3D11_TEXTURE2D_DESC::default());
        self.frame.GetDesc(&mut have);
        image.GetDesc(&mut got);
        let (w, h) = picture_in(self.announced, (got.Width, got.Height));
        if (w, h, got.Format) != (have.Width, have.Height, have.Format) {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: got.Format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, CPUAccessFlags: 0, MiscFlags: 0,
            };
            let (mut frame, mut source) = (None, None);
            device.CreateTexture2D(&desc, None, Some(&mut frame)).map_err(|e| format!("a screen's image: {e}"))?;
            let frame = frame.ok_or("a screen's image")?;
            device.CreateShaderResourceView(&frame, None, Some(&mut source)).map_err(|e| format!("a screen's image: {e}"))?;
            crate::say!("A screen's image came in at {}×{} (format {}), announced as {}×{} (format {}): the picture uses its {w}×{h}.", got.Width, got.Height, got.Format.0, self.announced.0, self.announced.1, have.Format.0);
            self.frame = frame;
            self.source = source.ok_or("a screen's image")?;
            self.size = if self.turn % 2 == 1 { (h, w) } else { (w, h) };
        }
        let area = D3D11_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
        context.CopySubresourceRegion(&self.frame, 0, 0, 0, 0, image, 0, Some(&area));
        Ok(())
    }

    /// Converts the latest image. The context's state is the pipeline's alone, so it is just set.
    pub unsafe fn draw(&self, context: &ID3D11DeviceContext) {
        let viewport = D3D11_VIEWPORT { TopLeftX: self.at.0 as f32, TopLeftY: self.at.1 as f32, Width: self.size.0 as f32, Height: self.size.1 as f32, MaxDepth: 1.0, ..Default::default() };
        context.RSSetViewports(Some(&[viewport]));
        context.OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
        context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context.IASetInputLayout(None);
        context.VSSetShader(&self.shaders.vs, None);
        context.PSSetShader(&self.shaders.ps, None);
        context.PSSetShaderResources(0, Some(&[Some(self.source.clone())]));
        context.PSSetConstantBuffers(0, Some(&[Some(self.look.clone())]));
        context.Draw(3, 0);
        // Unbound, so the video processor may read the result.
        context.OMSetRenderTargets(None, None);
        context.PSSetShaderResources(0, Some(&[None]));
    }
}

/// The part of a captured image that is the screen, from the announced size and the image's: all of
/// it normally; the announced part when the image is padded beyond it (it starts at the top left);
/// the whole image when Windows announced a sideways screen's size the other way round.
pub fn picture_in(announced: (u32, u32), image: (u32, u32)) -> (u32, u32) {
    let ((aw, ah), (iw, ih)) = (announced, image);
    if aw <= iw && ah <= ih {
        (aw, ah)
    } else if ah <= iw && aw <= ih {
        (ah, aw)
    } else {
        (iw, ih)
    }
}

/// The PC's pointer drawn into the picture (Sill's "Show the PC's mouse pointer" setting): its
/// image as Windows hands it over (RGBA, see-through around it), blended where the pointer is.
pub struct Pointer {
    shaders: Shaders,
    blend: ID3D11BlendState,
    at: ID3D11Buffer,
    image: Option<(ID3D11ShaderResourceView, u32, u32)>,
    target: ID3D11RenderTargetView,
    size: (u32, u32),
}

impl Pointer {
    pub unsafe fn new(device: &ID3D11Device, shaders: Shaders, to: &ID3D11Texture2D) -> Result<Pointer> {
        let e = |what: &'static str| move |e: windows::core::Error| format!("{what}: {e}");
        let mut desc = D3D11_BLEND_DESC::default();
        desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_SRC_ALPHA,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_ZERO,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut blend = None;
        device.CreateBlendState(&desc, Some(&mut blend)).map_err(e("pointer blend"))?;
        let buffer = D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
        let mut at = None;
        device.CreateBuffer(&buffer, None, Some(&mut at)).map_err(e("pointer place"))?;
        let mut target = None;
        device.CreateRenderTargetView(to, None, Some(&mut target)).map_err(e("pointer target"))?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        to.GetDesc(&mut d);
        Ok(Pointer { shaders, blend: blend.ok_or("pointer blend")?, at: at.ok_or("pointer place")?, image: None, target: target.ok_or("pointer target")?, size: (d.Width, d.Height) })
    }

    /// A new pointer image: RGBA, `width` × `height`.
    pub unsafe fn set_image(&mut self, device: &ID3D11Device, rgba: &[u8], width: u32, height: u32) {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width, Height: height, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, CPUAccessFlags: 0, MiscFlags: 0,
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: rgba.as_ptr() as *const _, SysMemPitch: width * 4, SysMemSlicePitch: 0 };
        let (mut t, mut view) = (None, None);
        if device.CreateTexture2D(&desc, Some(&data), Some(&mut t)).is_ok() {
            if let Some(t) = t {
                let _ = device.CreateShaderResourceView(&t, None, Some(&mut view));
            }
        }
        self.image = view.map(|v| (v, width, height));
    }

    /// Draws the pointer with its top-left corner at (x, y) on the picture.
    pub unsafe fn draw(&self, context: &ID3D11DeviceContext, x: i32, y: i32) {
        let Some((image, w, h)) = &self.image else { return };
        // Clipped to the picture: a viewport can't start off its edge.
        let (l, t) = (x.max(0), y.max(0));
        let (r, b) = ((x + *w as i32).min(self.size.0 as i32), (y + *h as i32).min(self.size.1 as i32));
        if r <= l || b <= t {
            return;
        }
        let origin = [x, y, 0, 0];
        context.UpdateSubresource(&self.at, 0, None, origin.as_ptr() as *const _, 0, 0);
        let viewport = D3D11_VIEWPORT { TopLeftX: l as f32, TopLeftY: t as f32, Width: (r - l) as f32, Height: (b - t) as f32, MaxDepth: 1.0, ..Default::default() };
        context.RSSetViewports(Some(&[viewport]));
        context.OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
        context.OMSetBlendState(&self.blend, None, 0xFFFF_FFFF);
        context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        context.IASetInputLayout(None);
        context.VSSetShader(&self.shaders.vs, None);
        context.PSSetShader(&self.shaders.ps_pointer, None);
        context.PSSetShaderResources(1, Some(&[Some(image.clone())]));
        context.PSSetConstantBuffers(1, Some(&[Some(self.at.clone())]));
        context.Draw(3, 0);
        context.OMSetBlendState(None, None, 0xFFFF_FFFF);
        context.OMSetRenderTargets(None, None);
        context.PSSetShaderResources(1, Some(&[None]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::HMODULE;

    fn half(v: f32) -> u16 {
        // f32 to IEEE half, enough for the test's plain values.
        let b = v.to_bits();
        let sign = ((b >> 16) & 0x8000) as u16;
        let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
        let mant = ((b >> 13) & 0x3ff) as u16;
        if v == 0.0 { sign } else { sign | ((exp as u16) << 10) | mant }
    }

    /// The pass on Windows' software GPU: black stays black, the desktop's white is white, half of it
    /// is sRGB's 188, 80% is 231, and a highlight brighter than white is white.
    #[test]
    fn tone_maps_on_a_software_gpu() {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).unwrap();
            let (device, context) = (device.unwrap(), context.unwrap());
            let white = 2.5f32; // 200 nits, so scale 0.4
            let pixels: Vec<u16> = [0.0, white, white * 0.5, white * 4.0, white * 0.8].iter().flat_map(|&v| [half(v), half(v), half(v), half(1.0)]).collect();
            let desc = |format, bind: u32, usage, cpu: u32| D3D11_TEXTURE2D_DESC {
                Width: 5, Height: 1, MipLevels: 1, ArraySize: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: usage, BindFlags: bind, CPUAccessFlags: cpu, MiscFlags: 0,
            };
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr() as *const _, SysMemPitch: 5 * 8, SysMemSlicePitch: 0 };
            let (mut from, mut to, mut read) = (None, None, None);
            device.CreateTexture2D(&desc(DXGI_FORMAT_R16G16B16A16_FLOAT, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0), Some(&init), Some(&mut from)).unwrap();
            device.CreateTexture2D(&desc(DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET.0 as u32, D3D11_USAGE_DEFAULT, 0), None, Some(&mut to)).unwrap();
            device.CreateTexture2D(&desc(DXGI_FORMAT_B8G8R8A8_UNORM, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32), None, Some(&mut read)).unwrap();
            let (from, to, read) = (from.unwrap(), to.unwrap(), read.unwrap());
            ToneMap::new(&device, Shaders::new(&device).unwrap(), &from, &to, 1.0 / white, true, 0, (0, 0)).unwrap().draw(&context);
            context.CopyResource(&read, &to);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let got: Vec<u8> = std::slice::from_raw_parts(map.pData as *const u8, 20).chunks(4).map(|p| p[1]).collect();
            context.Unmap(&read, 0);
            println!("black, white, half, 4x white, 0.8 white: {got:?}");
            assert_eq!(got[0], 0, "black");
            assert!(got[1] >= 254, "the desktop's white is white, not brighter or dimmer: {}", got[1]);
            assert!((186..=190).contains(&got[2]), "half of white is sRGB 188: {}", got[2]);
            assert_eq!(got[3], 255, "a highlight clips at white");
            assert!((229..=233).contains(&got[4]), "80% of white is sRGB 231: {}", got[4]);
        }
    }

    /// A sideways screen turned upright: a 3×2 image with a different gray in each pixel comes out
    /// 2×3 (or 3×2 for 180°) with each pixel where Microsoft's sample puts it.
    #[test]
    fn turns_sideways_screens_upright() {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).unwrap();
            let (device, context) = (device.unwrap(), context.unwrap());
            let (w, h) = (3u32, 2u32);
            // Pixel (x, y) of the panel's image holds 10 + 10x + 50y in every channel.
            let src: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| { let v = (10 + 10 * x + 50 * y) as u8; [v, v, v, 255] })).collect();
            let tex = |w: u32, h: u32, bind: u32, usage, cpu: u32, data: Option<&[u8]>| {
                let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: usage, BindFlags: bind, CPUAccessFlags: cpu, MiscFlags: 0 };
                let init = data.map(|d| D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr() as *const _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
                let mut t = None;
                device.CreateTexture2D(&desc, init.as_ref().map(|i| i as *const _), Some(&mut t)).unwrap();
                t.unwrap()
            };
            let from = tex(w, h, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, Some(&src));
            let at = |x: u32, y: u32| (10 + 10 * x + 50 * y) as u8;
            for turn in 1..=3u32 {
                let (ow, oh) = if turn == 2 { (w, h) } else { (h, w) };
                let to = tex(ow, oh, D3D11_BIND_RENDER_TARGET.0 as u32, D3D11_USAGE_DEFAULT, 0, None);
                let read = tex(ow, oh, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32, None);
                ToneMap::new(&device, Shaders::new(&device).unwrap(), &from, &to, 1.0, false, turn, (0, 0)).unwrap().draw(&context);
                context.CopyResource(&read, &to);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
                let px = |x: u32, y: u32| *(map.pData as *const u8).add((y * map.RowPitch + x * 4) as usize);
                let got: Vec<u8> = (0..oh).flat_map(|y| (0..ow).map(move |x| (x, y))).map(|(x, y)| px(x, y)).collect();
                context.Unmap(&read, 0);
                let want: Vec<u8> = (0..oh).flat_map(|y| (0..ow).map(move |x| (x, y))).map(|(x, y)| match turn {
                    1 => at(y, h - 1 - x),
                    2 => at(w - 1 - x, h - 1 - y),
                    _ => at(w - 1 - y, x),
                }).collect();
                println!("turn {turn}: {got:?}");
                assert_eq!(got, want, "turn {turn}");
            }
        }
    }

    /// The pointer drawn over a gray picture: opaque where its image is, untouched where it's
    /// see-through, and only inside its rectangle.
    #[test]
    fn draws_the_pointer() {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).unwrap();
            let (device, context) = (device.unwrap(), context.unwrap());
            let gray = vec![100u8; 8 * 8 * 4];
            let desc = |bind: u32, usage, cpu: u32| D3D11_TEXTURE2D_DESC { Width: 8, Height: 8, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: usage, BindFlags: bind, CPUAccessFlags: cpu, MiscFlags: 0 };
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: gray.as_ptr() as *const _, SysMemPitch: 32, SysMemSlicePitch: 0 };
            let (mut to, mut read) = (None, None);
            device.CreateTexture2D(&desc(D3D11_BIND_RENDER_TARGET.0 as u32, D3D11_USAGE_DEFAULT, 0), Some(&init), Some(&mut to)).unwrap();
            device.CreateTexture2D(&desc(0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32), None, Some(&mut read)).unwrap();
            let (to, read) = (to.unwrap(), read.unwrap());
            let mut p = Pointer::new(&device, Shaders::new(&device).unwrap(), &to).unwrap();
            // A 2×2 pointer: white, red, see-through, black.
            let image = [255, 255, 255, 255, 255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 255];
            p.set_image(&device, &image, 2, 2);
            p.draw(&context, 3, 4);
            context.CopyResource(&read, &to);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let px = |x: u32, y: u32| { let p = (map.pData as *const u8).add((y * map.RowPitch + x * 4) as usize); [*p, *p.add(1), *p.add(2)] };
            let got = [px(3, 4), px(4, 4), px(3, 5), px(4, 5), px(2, 4), px(5, 5)];
            context.Unmap(&read, 0);
            println!("pointer pixels (BGR): {got:?}");
            assert_eq!(got[0], [255, 255, 255], "white");
            assert_eq!(got[1], [0, 0, 255], "red (BGR)");
            assert_eq!(got[2], [100, 100, 100], "see-through leaves the picture");
            assert_eq!(got[3], [0, 0, 0], "black");
            assert_eq!((got[4], got[5]), ([100, 100, 100], [100, 100, 100]), "nothing outside its rectangle");
        }
    }

    /// Two screens side by side in one picture: each pass draws its screen at its own place.
    #[test]
    fn screens_side_by_side() {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).unwrap();
            let (device, context) = (device.unwrap(), context.unwrap());
            let tex = |w: u32, h: u32, bind: u32, usage, cpu: u32, v: Option<u8>| {
                let data = v.map(|v| vec![v; (w * h * 4) as usize]);
                let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: usage, BindFlags: bind, CPUAccessFlags: cpu, MiscFlags: 0 };
                let init = data.as_ref().map(|d| D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr() as *const _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
                let mut t = None;
                device.CreateTexture2D(&desc, init.as_ref().map(|i| i as *const _), Some(&mut t)).unwrap();
                t.unwrap()
            };
            let (left, right) = (tex(2, 2, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, Some(50)), tex(3, 2, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, Some(200)));
            let to = tex(5, 2, D3D11_BIND_RENDER_TARGET.0 as u32, D3D11_USAGE_DEFAULT, 0, Some(0));
            let read = tex(5, 2, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32, None);
            let shaders = Shaders::new(&device).unwrap();
            ToneMap::new(&device, shaders.clone(), &left, &to, 1.0, false, 0, (0, 0)).unwrap().draw(&context);
            ToneMap::new(&device, shaders, &right, &to, 1.0, false, 0, (2, 0)).unwrap().draw(&context);
            context.CopyResource(&read, &to);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let row: Vec<u8> = (0..5).map(|x| *(map.pData as *const u8).add(x * 4)).collect();
            context.Unmap(&read, 0);
            assert_eq!(row, [50, 50, 200, 200, 200], "the first screen, then the second");
        }
    }

    /// Windows announced one size and sent another (as a sideways screen did on a tester's PC): the
    /// pass follows the image it is handed instead of copying nothing and drawing black.
    #[test]
    fn follows_the_real_image_size() {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_FLAG(0), Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context)).unwrap();
            let (device, context) = (device.unwrap(), context.unwrap());
            let tex = |w: u32, h: u32, bind: u32, usage, cpu: u32, data: Option<&[u8]>| {
                let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: usage, BindFlags: bind, CPUAccessFlags: cpu, MiscFlags: 0 };
                let init = data.map(|d| D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr() as *const _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
                let mut t = None;
                device.CreateTexture2D(&desc, init.as_ref().map(|i| i as *const _), Some(&mut t)).unwrap();
                t.unwrap()
            };
            // Announced 2×3 (already the upright shape); the panel's image really is 3×2, turned 90°.
            let announced = tex(2, 3, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, None);
            let (w, h) = (3u32, 2u32);
            let src: Vec<u8> = (0..h).flat_map(|y| (0..w).flat_map(move |x| { let v = (10 + 10 * x + 50 * y) as u8; [v, v, v, 255] })).collect();
            let image = tex(w, h, D3D11_BIND_SHADER_RESOURCE.0 as u32, D3D11_USAGE_DEFAULT, 0, Some(&src));
            let to = tex(2, 3, D3D11_BIND_RENDER_TARGET.0 as u32, D3D11_USAGE_DEFAULT, 0, None);
            let read = tex(2, 3, 0, D3D11_USAGE_STAGING, D3D11_CPU_ACCESS_READ.0 as u32, None);
            let mut pass = ToneMap::new(&device, Shaders::new(&device).unwrap(), &announced, &to, 1.0, false, 1, (0, 0)).unwrap();
            pass.take(&device, &context, &image).unwrap();
            assert_eq!(pass.size(), (2, 3), "upright size from the real image");
            pass.draw(&context);
            context.CopyResource(&read, &to);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
            let px = |x: u32, y: u32| *(map.pData as *const u8).add((y * map.RowPitch + x * 4) as usize);
            let got: Vec<u8> = (0..3).flat_map(|y| (0..2).map(move |x| (x, y))).map(|(x, y)| px(x, y)).collect();
            context.Unmap(&read, 0);
            // Upright (x, y) reads the panel's (y, h - 1 - x), as in turns_sideways_screens_upright.
            let want: Vec<u8> = (0..3u32).flat_map(|y| (0..2u32).map(move |x| (10 + 10 * y + 50 * (h - 1 - x)) as u8)).collect();
            println!("got {got:?}, want {want:?}");
            assert!(got.iter().all(|&v| v > 0), "nothing black: {got:?}");
            assert_eq!(got, want);
        }
    }


    #[test]
    fn finds_the_screen_in_the_image() {
        assert_eq!(picture_in((1920, 1080), (1920, 1080)), (1920, 1080), "the usual case");
        assert_eq!(picture_in((1680, 1050), (1920, 1080)), (1680, 1050), "padded: the announced part");
        assert_eq!(picture_in((1440, 2560), (2560, 1440)), (2560, 1440), "sideways, announced turned");
        assert_eq!(picture_in((1050, 1680), (1920, 1080)), (1680, 1050), "padded and announced turned");
        assert_eq!(picture_in((2560, 1440), (1920, 1080)), (1920, 1080), "smaller than announced: all of it");
    }

}

