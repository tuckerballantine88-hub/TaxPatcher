//! TaxScale external spatial upscaling.
//!
//! Captures a user-selected window with Windows.Graphics.Capture into Direct3D 11 textures, runs
//! an embedded precompiled shader pass (bilinear for Basic, bicubic for Sharp), optionally applies
//! the contrast-adaptive sharpening pass, and presents through a DXGI flip-model swap chain in a
//! window of its own. Nothing is injected into the game.
//!
//! The output window is created without activation (`WS_EX_NOACTIVATE`), so a running game does
//! not lose focus. The session stops and refuses to continue when the target window disappears,
//! when captured frames stop arriving for two seconds (minimised, protected or permission revoked),
//! or when the captured size changes.
//!
//! This module has been compiled on Windows but not exercised against a running game in the
//! environment it was built in; the overhead figures it reports are measured, whatever they show.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    Basic,
    Sharp,
}

impl Filter {
    pub fn parse(text: &str) -> Option<Filter> {
        match text.to_ascii_lowercase().as_str() {
            "basic" | "bilinear" => Some(Filter::Basic),
            "sharp" | "bicubic" => Some(Filter::Sharp),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Filter::Basic => "TaxScale Basic",
            Filter::Sharp => "TaxScale Sharp",
        }
    }
}

pub const OVERHEAD_NOTE: &str = "process time is the CPU-side session time spent per frame around the shader passes and presentation; GPU execution time is not measured";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionReport {
    pub target_hwnd: i64,
    pub source_width: u32,
    pub source_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub filter: Filter,
    pub captured_frames: u64,
    pub presented_frames: u64,
    pub mean_process_ms: f64,
    pub max_process_ms: f64,
    pub mean_present_interval_ms: f64,
    pub stop_reason: String,
    pub note: String,
}

/// Output size for a source size: the requested size, or 1.5x with even dimensions.
pub fn output_size(source: (u32, u32), requested: Option<(u32, u32)>) -> (u32, u32) {
    if let Some((w, h)) = requested {
        return (w.max(1), h.max(1));
    }
    let w = ((source.0 as u64 * 3) / 2) as u32;
    let h = ((source.1 as u64 * 3) / 2) as u32;
    ((w & !1).max(2), (h & !1).max(2))
}

/// Runs an upscaling session against a window handle until the duration or a refusal.
pub fn run(
    target_hwnd: i64,
    requested_output: Option<(u32, u32)>,
    filter: Filter,
    seconds: u32,
) -> Result<SessionReport, String> {
    #[cfg(windows)]
    {
        win::run(target_hwnd, requested_output, filter, seconds)
    }
    #[cfg(not(windows))]
    {
        let _ = (target_hwnd, requested_output, filter, seconds);
        Err("external upscaling is only available on Windows".into())
    }
}

/// Finds a top-level window by exact title, for `--title`.
pub fn find_window(title: &str) -> Option<i64> {
    #[cfg(windows)]
    {
        win::find_window(title)
    }
    #[cfg(not(windows))]
    {
        let _ = title;
        None
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::core::{factory, Interface, PCWSTR};
    use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
    use windows::Graphics::DirectX::Direct3D11::{IDirect3DDevice, IDirect3DDxgiInterfaceAccess};
    use windows::Graphics::DirectX::DirectXPixelFormat;
    use windows::Win32::Foundation::{HMODULE, HWND};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
        ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_COMPARISON_NEVER,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
        D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_CLAMP,
        D3D11_USAGE_DEFAULT, D3D11_VIEWPORT,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_SCALING_STRETCH,
        DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
    use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GetMessageW, IsWindow, PeekMessageW,
        RegisterClassExW, TranslateMessage, HBRUSH, HCURSOR, HICON, HMENU, HINSTANCE, MSG, PM_REMOVE,
        WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
    };

    const VS_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/upscale_vs.cso"));
    const BASIC_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/upscale_basic.cso"));
    const BICUBIC_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/upscale_bicubic.cso"));
    const SHARP_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/upscale_sharp.cso"));

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }

    fn create_output_window(width: i32, height: i32) -> Result<HWND, String> {
        let class_name = wide("TaxPatcherTaxScaleOutput");
        let title = wide("TaxPatcher TaxScale output");
        let instance = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: HINSTANCE(instance.0),
            hIcon: HICON::default(),
            hCursor: HCURSOR::default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hIconSm: HICON::default(),
        };
        unsafe { RegisterClassExW(&class) };
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WINDOW_STYLE(WS_POPUP.0 | WS_VISIBLE.0),
                80,
                80,
                width,
                height,
                HWND::default(),
                HMENU::default(),
                HINSTANCE(instance.0),
                None,
            )
        };
        if hwnd.0 == 0 {
            return Err("the output window could not be created".into());
        }
        Ok(hwnd)
    }

    fn pump_messages() {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    pub fn find_window(title: &str) -> Option<i64> {
        let wide_title = wide(title);
        let hwnd = unsafe { FindWindowW(PCWSTR::null(), PCWSTR(wide_title.as_ptr())) }.ok()?;
        if hwnd.0 == 0 {
            None
        } else {
            Some(hwnd.0 as i64)
        }
    }

    pub fn run(
        target: i64,
        requested_output: Option<(u32, u32)>,
        filter: Filter,
        seconds: u32,
    ) -> Result<SessionReport, String> {
        if target == 0 {
            return Err("a target window handle is required".into());
        }
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        let target_hwnd = HWND(target as isize);
        if !unsafe { IsWindow(target_hwnd).as_bool() } {
            return Err("the target window does not exist".into());
        }

        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(|e| format!("Direct3D 11 device creation failed: {e}"))?;
        let device = device.ok_or("no Direct3D device")?;
        let context = context.ok_or("no Direct3D context")?;

        let dxgi_device: IDXGIDevice = device.cast().map_err(|e| e.to_string())?;
        let inspectable =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device) }.map_err(|e| e.to_string())?;
        let direct3d: IDirect3DDevice = inspectable.cast().map_err(|e| e.to_string())?;

        let interop: IGraphicsCaptureItemInterop =
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(|e| e.to_string())?;
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(target_hwnd) }
            .map_err(|e| format!("window capture could not be created: {e}"))?;
        let size = item.Size().map_err(|e| e.to_string())?;
        let (sw, sh) = (size.Width.max(1) as u32, size.Height.max(1) as u32);
        let (ow, oh) = output_size((sw, sh), requested_output);

        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &direct3d,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .map_err(|e| e.to_string())?;
        let session = pool.CreateCaptureSession(&item).map_err(|e| e.to_string())?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        session.StartCapture().map_err(|e| e.to_string())?;

        // Shaders (precompiled by build.rs).
        let mut vs: Option<ID3D11VertexShader> = None;
        let mut basic_ps: Option<ID3D11PixelShader> = None;
        let mut bicubic_ps: Option<ID3D11PixelShader> = None;
        let mut sharp_ps: Option<ID3D11PixelShader> = None;
        unsafe {
            device.CreateVertexShader(VS_BYTES, None, Some(&mut vs)).map_err(|e| e.to_string())?;
            device.CreatePixelShader(BASIC_BYTES, None, Some(&mut basic_ps)).map_err(|e| e.to_string())?;
            device.CreatePixelShader(BICUBIC_BYTES, None, Some(&mut bicubic_ps)).map_err(|e| e.to_string())?;
            device.CreatePixelShader(SHARP_BYTES, None, Some(&mut sharp_ps)).map_err(|e| e.to_string())?;
        }
        let vs = vs.ok_or("vertex shader")?;
        let basic_ps = basic_ps.ok_or("basic pixel shader")?;
        let bicubic_ps = bicubic_ps.ok_or("bicubic pixel shader")?;
        let sharp_ps = sharp_ps.ok_or("sharp pixel shader")?;

        let sampler_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: f32::MAX,
        };
        let mut sampler: Option<ID3D11SamplerState> = None;
        unsafe { device.CreateSamplerState(&sampler_desc, Some(&mut sampler)) }.map_err(|e| e.to_string())?;
        let sampler = sampler.ok_or("sampler state")?;

        let hwnd = create_output_window(ow as i32, oh as i32)?;
        let factory: IDXGIFactory2 = unsafe { CreateDXGIFactory1() }.map_err(|e| e.to_string())?;
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: ow,
            Height: oh,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
        };
        let swap: IDXGISwapChain1 = unsafe { factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None) }
            .map_err(|e| e.to_string())?;
        let backbuffer: ID3D11Texture2D = unsafe { swap.GetBuffer(0) }.map_err(|e| e.to_string())?;
        let mut back_rtv: Option<ID3D11RenderTargetView> = None;
        unsafe { device.CreateRenderTargetView(&backbuffer, None, Some(&mut back_rtv)) }
            .map_err(|e| e.to_string())?;
        let back_rtv = back_rtv.ok_or("back buffer view")?;

        // Intermediate target for the two-pass Sharp path.
        let mut inter_rtv: Option<ID3D11RenderTargetView> = None;
        let mut inter_srv: Option<ID3D11ShaderResourceView> = None;
        let texture_desc = D3D11_TEXTURE2D_DESC {
            Width: ow,
            Height: oh,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut intermediate: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&texture_desc, None, Some(&mut intermediate)) }
            .map_err(|e| e.to_string())?;
        let intermediate = intermediate.ok_or("intermediate target")?;
        unsafe {
            device.CreateRenderTargetView(&intermediate, None, Some(&mut inter_rtv))
                .map_err(|e| e.to_string())?;
            device.CreateShaderResourceView(&intermediate, None, Some(&mut inter_srv))
                .map_err(|e| e.to_string())?;
        }
        let inter_rtv = inter_rtv.ok_or("intermediate view")?;
        let inter_srv = inter_srv.ok_or("intermediate sampling view")?;

        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: ow as f32,
            Height: oh as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };

        let started = Instant::now();
        let mut captured = 0u64;
        let mut presented = 0u64;
        let mut total_process = 0.0f64;
        let mut max_process = 0.0f64;
        let mut total_interval = 0.0f64;
        let mut interval_count = 0u64;
        let mut last_present: Option<Instant> = None;
        let mut last_frame_at = Instant::now();
        let reason: String;

        loop {
            pump_messages();
            if !unsafe { IsWindow(target_hwnd).as_bool() } {
                reason = "target window closed".into();
                break;
            }
            if started.elapsed().as_secs() >= seconds as u64 {
                reason = "duration reached".into();
                break;
            }
            if last_frame_at.elapsed() > Duration::from_secs(2) {
                reason = "no captured frames for two seconds: the window may be minimised, protected or its capture permission withdrawn".into();
                break;
            }

            let frame = match pool.TryGetNextFrame() {
                Ok(frame) => frame,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
            };
            let content = frame.ContentSize().map_err(|e| e.to_string())?;
            if content.Width as u32 != sw || content.Height as u32 != sh {
                reason = "captured size changed; the session stops rather than rescale silently".into();
                break;
            }
            let surface = frame.Surface().map_err(|e| e.to_string())?;
            let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(|e| e.to_string())?;
            let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(|e| e.to_string())?;

            let frame_start = Instant::now();
            let mut frame_srv: Option<ID3D11ShaderResourceView> = None;
            unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut frame_srv)) }
                .map_err(|e| e.to_string())?;
            let frame_srv = frame_srv.ok_or("frame view")?;
            captured += 1;
            last_frame_at = Instant::now();

            unsafe {
                context.RSSetViewports(&[viewport]);
                context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                context.VSSetShader(&vs, &[]);
                context.PSSetSamplers(0, &[Some(sampler.clone())]);
                match filter {
                    Filter::Basic => {
                        context.OMSetRenderTargets(Some(&[Some(back_rtv.clone())]), None);
                        context.PSSetShader(&basic_ps, &[]);
                        context.PSSetShaderResources(0, &[Some(frame_srv)]);
                        context.Draw(3, 0);
                    }
                    Filter::Sharp => {
                        context.OMSetRenderTargets(Some(&[Some(inter_rtv.clone())]), None);
                        context.PSSetShader(&bicubic_ps, &[]);
                        context.PSSetShaderResources(0, &[Some(frame_srv)]);
                        context.Draw(3, 0);
                        context.OMSetRenderTargets(Some(&[Some(back_rtv.clone())]), None);
                        context.PSSetShader(&sharp_ps, &[]);
                        context.PSSetShaderResources(0, &[Some(inter_srv.clone())]);
                        context.Draw(3, 0);
                    }
                }
            }
            unsafe { swap.Present(1, 0) }.ok().map_err(|e| e.to_string())?;
            presented += 1;

            let elapsed = frame_start.elapsed().as_secs_f64() * 1000.0;
            total_process += elapsed;
            if elapsed > max_process {
                max_process = elapsed;
            }
            if let Some(previous) = last_present {
                total_interval += previous.elapsed().as_secs_f64() * 1000.0;
                interval_count += 1;
            }
            last_present = Some(Instant::now());
        }

        Ok(SessionReport {
            target_hwnd: target,
            source_width: sw,
            source_height: sh,
            output_width: ow,
            output_height: oh,
            filter,
            captured_frames: captured,
            presented_frames: presented,
            mean_process_ms: if captured > 0 { total_process / captured as f64 } else { 0.0 },
            max_process_ms: max_process,
            mean_present_interval_ms: if interval_count > 0 {
                total_interval / interval_count as f64
            } else {
                0.0
            },
            stop_reason: reason,
            note: OVERHEAD_NOTE.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_output_is_one_and_a_half_times_the_source_with_even_dimensions() {
        assert_eq!(output_size((1920, 1080), None), (2880, 1620));
        assert_eq!(output_size((1281, 721), None), (1920, 1080));
        assert_eq!(output_size((1280, 720), Some((2560, 1440))), (2560, 1440));
        assert_eq!(output_size((1, 1), None), (2, 2));
    }

    #[test]
    fn filters_parse_by_name() {
        assert_eq!(Filter::parse("basic"), Some(Filter::Basic));
        assert_eq!(Filter::parse("Bicubic"), Some(Filter::Sharp));
        assert_eq!(Filter::parse("neural"), None);
    }
}
