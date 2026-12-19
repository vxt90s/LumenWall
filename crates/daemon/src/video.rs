use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use lumenwall_shared::{Config, Scaling, Wallpaper};
use windows::{
    Win32::{
        Foundation::{HMODULE, HWND, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::*, *},
        },
        Media::MediaFoundation::*,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
        UI::Shell::UrlCreateFromPathW,
    },
    core::{BSTR, Interface, PCWSTR, PWSTR, implement},
};

use crate::governor;

const OCCLUSION_POLL_INTERVAL: Duration = Duration::from_millis(300);

pub struct MediaRuntime;

impl MediaRuntime {
    pub fn start() -> Result<Self> {
        // SAFETY: Called on the render thread before creating Media Foundation objects.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(error.into());
            }
        }
        Ok(Self)
    }
}

impl Drop for MediaRuntime {
    fn drop(&mut self) {
        // SAFETY: This guard drops after the same-thread media engines.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

#[implement(IMFMediaEngineNotify)]
struct Notify(Arc<AtomicU32>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _: usize, error: u32) -> windows::core::Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            self.0.store(error.max(1), Ordering::Release);
        }
        Ok(())
    }
}

struct Source {
    engine: IMFMediaEngine,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    error: Arc<AtomicU32>,
}

impl Source {
    fn new(path: &Path, muted: bool, volume: u8, looping: bool) -> Result<Self> {
        // SAFETY: COM/MF, output pointers, and the DXGI device reference stay live for the call.
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .context("Create Media Foundation Direct3D 11 device")?;
            let device = device.context("Missing Direct3D device")?;
            let context = context.context("Missing Direct3D context")?;
            if let Ok(dxgi1) = device.cast::<IDXGIDevice1>() {
                let _ = dxgi1.SetMaximumFrameLatency(1);
            }
            let lock: ID3D11Multithread = device.cast()?;
            let _ = lock.SetMultithreadProtected(true);
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.context("Missing DXGI device manager")?;
            manager.ResetDevice(&device, token)?;
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 4)?;
            let attributes = attributes.context("Missing Media Foundation attributes")?;
            let error = Arc::new(AtomicU32::new(0));
            let notify: IMFMediaEngineNotify = Notify(error.clone()).into();
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            attributes.SetUINT32(
                &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
            )?;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let engine = factory.CreateInstance(0, &attributes)?;
            let source = Self {
                engine,
                device,
                context,
                error,
            };
            source.engine.SetMuted(muted)?;
            source.engine.SetVolume(f64::from(volume) / 100.0)?;
            source.engine.SetLoop(looping)?;
            source.engine.SetSource(&file_url(path)?)?;
            source.engine.Play()?;
            Ok(source)
        }
    }

    fn check(&self) -> Result<()> {
        let error = self.error.load(Ordering::Acquire);
        if error != 0 {
            bail!(
                "Windows Media Foundation could not play this file (0x{error:08X}). Check the file and its codec."
            );
        }
        Ok(())
    }

    fn dimensions(&self) -> Result<(u32, u32)> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: Both output fields are writable for this call.
        unsafe {
            self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h))?;
        }
        if w == 0 || h == 0 {
            bail!("The file does not contain usable video.");
        }
        Ok((w, h))
    }

    fn tick(&self) -> Result<Option<i64>> {
        self.check()?;
        // SAFETY: The engine is live; S_FALSE means there is no new frame.
        let mut timestamp = 0;
        let status = unsafe {
            (Interface::vtable(&self.engine).OnVideoStreamTick)(
                Interface::as_raw(&self.engine),
                &mut timestamp,
            )
        };
        status.ok()?;
        Ok((status.0 == 0).then_some(timestamp))
    }

    fn transfer(
        &self,
        texture: &ID3D11Texture2D,
        src: &MFVideoNormalizedRect,
        dst: &RECT,
    ) -> Result<()> {
        // SAFETY: Rectangles and texture match the engine target.
        unsafe {
            self.engine.TransferVideoFrame(
                texture,
                Some(src),
                dst,
                Some(&MFARGB {
                    rgbAlpha: 255,
                    ..Default::default()
                }),
            )?;
        }
        Ok(())
    }
}

pub(crate) fn file_url(path: &Path) -> Result<BSTR> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut url = vec![0; wide.len() * 4 + 16];
    let mut len = url.len() as u32;
    // SAFETY: The input is terminated and the UTF-16 output buffer includes its terminator.
    unsafe {
        UrlCreateFromPathW(PCWSTR(wide.as_ptr()), PWSTR(url.as_mut_ptr()), &mut len, 0)?;
    }
    let end = url.iter().position(|&ch| ch == 0).unwrap_or(url.len());
    Ok(BSTR::from_wide(&url[..end]))
}

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: This is the last owner; no engine calls follow Shutdown.
        let _ = unsafe { self.engine.Shutdown() };
    }
}

fn swapchain_dimensions(target_w: u32, target_h: u32, vid_w: u32, vid_h: u32) -> (u32, u32) {
    let tw = target_w.max(2);
    let th = target_h.max(2);
    let mut scale = (f64::from(vid_w) / f64::from(tw))
        .max(f64::from(vid_h) / f64::from(th))
        .min(1.0);
    let mut sw = ((f64::from(tw) * scale).round() as u32).clamp(2, tw);
    let mut sh = ((f64::from(th) * scale).round() as u32).clamp(2, th);
    // Preserve native display resolution for sharp video playback.
    ((sw & !1).max(2), (sh & !1).max(2))
}

pub struct DesktopVideo {
    hwnd: HWND,
    source: Source,
    swapchain: IDXGISwapChain1,
    target_width: u32,
    target_height: u32,
    video_size: (u32, u32),
    last_timestamp: Option<i64>,
    sound: (bool, u8),
    scaling: Option<Scaling>,
    audio_output: bool,
    paused: bool,
    occluded_paused: bool,
    occlusion_check: (Instant, bool),
    rtvs: [Option<(usize, ID3D11RenderTargetView)>; 2],
}

impl DesktopVideo {
    pub fn new(
        hwnd: HWND,
        width: u32,
        height: u32,
        item: &Wallpaper,
        playback_path: &Path,
        config: &Config,
        audio_output: bool,
    ) -> Result<Self> {
        let sound = (true, config.volume);
        item.path.as_deref().context("Video has no file path")?;
        let source = Source::new(playback_path, sound.0, sound.1, true)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        let first_ts = loop {
            if let Some(ts) = source.tick()? {
                break ts;
            }
            if Instant::now() >= deadline {
                bail!("Timed out waiting for the first video frame.");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let video_size = source.dimensions()?;
        let (sc_w, sc_h) = swapchain_dimensions(width, height, video_size.0, video_size.1);
        // SAFETY: The device and window outlive the swapchain.
        let swapchain = unsafe {
            let dxgi: IDXGIDevice = source.device.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            factory.CreateSwapChainForHwnd(
                &source.device,
                hwnd,
                &DXGI_SWAP_CHAIN_DESC1 {
                    Width: sc_w,
                    Height: sc_h,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    ..Default::default()
                },
                None,
                None,
            )?
        };
        let mut video = Self {
            hwnd,
            source,
            swapchain,
            target_width: sc_w,
            target_height: sc_h,
            video_size,
            last_timestamp: None,
            sound,
            scaling: None,
            audio_output,
            paused: false,
            occluded_paused: false,
            occlusion_check: (Instant::now() - OCCLUSION_POLL_INTERVAL, false),
            rtvs: [None, None],
        };
        video.present_frame(first_ts, config.scaling, true)?;
        Ok(video)
    }

    /// Pause or resume the underlying media engine (frees decode/GPU work).
    pub fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        // SAFETY: The engine is live on this thread.
        unsafe {
            if paused {
                let _ = self.source.engine.Pause();
                self.occluded_paused = false;
            } else if !self.occluded_paused {
                let _ = self.source.engine.Play();
            }
        }
    }

    fn is_occluded(&mut self) -> bool {
        if self.occlusion_check.0.elapsed() < OCCLUSION_POLL_INTERVAL {
            return self.occlusion_check.1;
        }
        let occluded = governor::is_hwnd_occluded(self.hwnd);
        self.occlusion_check = (Instant::now(), occluded);
        occluded
    }

    fn rtv_for(&mut self, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        let key = Interface::as_raw(texture) as usize;
        for slot in self.rtvs.iter().flatten() {
            if slot.0 == key {
                return Ok(slot.1.clone());
            }
        }
        let mut view = None;
        // SAFETY: `texture` is a valid backbuffer from this swapchain's D3D11 device.
        unsafe {
            self.source
                .device
                .CreateRenderTargetView(texture, None, Some(&mut view))?;
        }
        let view = view.context("Missing video render target")?;
        if self.rtvs[0].is_none() {
            self.rtvs[0] = Some((key, view.clone()));
        } else {
            self.rtvs[1] = Some((key, view.clone()));
        }
        Ok(view)
    }

    fn present_frame(&mut self, timestamp: i64, scaling: Scaling, blocking: bool) -> Result<()> {
        let (w, h) = self.video_size;
        let (src, dst) = rectangles(w, h, self.target_width, self.target_height, scaling);
        // SAFETY: The back buffer drops before resize or teardown.
        unsafe {
            let texture: ID3D11Texture2D = self.swapchain.GetBuffer(0)?;
            if dst.left != 0
                || dst.top != 0
                || dst.right != self.target_width as i32
                || dst.bottom != self.target_height as i32
            {
                let view = self.rtv_for(&texture)?;
                self.source
                    .context
                    .ClearRenderTargetView(&view, &[0.0, 0.0, 0.0, 1.0]);
            }
            self.source.transfer(&texture, &src, &dst)?;
            let flags = if blocking {
                DXGI_PRESENT(0)
            } else {
                DXGI_PRESENT_DO_NOT_WAIT
            };
            let presented = self.swapchain.Present(1, flags);
            if presented == DXGI_ERROR_WAS_STILL_DRAWING {
                return Ok(());
            }
            presented.ok()?;
        }
        self.last_timestamp = Some(timestamp);
        self.scaling = Some(scaling);
        Ok(())
    }

    pub fn draw(&mut self, config: &Config) -> Result<()> {
        if self.paused {
            return Ok(());
        }
        let sound = (config.muted || !self.audio_output, config.volume);
        if self.sound != sound {
            // SAFETY: The engine is live on this thread.
            unsafe {
                self.source.engine.SetMuted(sound.0)?;
                self.source.engine.SetVolume(f64::from(sound.1) / 100.0)?;
            }
            self.sound = sound;
        }
        if self.is_occluded() {
            if sound.0 {
                if !self.occluded_paused {
                    // SAFETY: The engine is live on this thread.
                    let _ = unsafe { self.source.engine.Pause() };
                    self.occluded_paused = true;
                }
            } else if self.occluded_paused {
                // SAFETY: Unmuted video keeps audio alive while skipping GPU video transfer/present.
                let _ = unsafe { self.source.engine.Play() };
                self.occluded_paused = false;
            }
            return Ok(());
        }
        if self.occluded_paused {
            // SAFETY: The engine is live on this thread.
            let _ = unsafe { self.source.engine.Play() };
            self.occluded_paused = false;
            self.last_timestamp = None;
        }
        let Some(timestamp) = self.source.tick()? else {
            return Ok(());
        };
        if self.last_timestamp == Some(timestamp) && self.scaling == Some(config.scaling) {
            return Ok(());
        }
        let blocking = self.last_timestamp.is_none();
        self.present_frame(timestamp, config.scaling, blocking)
    }
}

/// Dedicated GPU memory of the first adapter, in MiB. Used to pick a
/// playback quality profile that matches the machine.
#[allow(dead_code)]
pub(crate) fn dedicated_vram_mb() -> Option<u64> {
    // SAFETY: DXGI adapter query only; no resources are created.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let adapter = factory.EnumAdapters(0).ok()?;
        let desc = adapter.GetDesc().ok()?;
        (desc.DedicatedVideoMemory > 0).then_some(desc.DedicatedVideoMemory as u64 / 1048576)
    }
}

fn rectangles(
    w: u32,
    h: u32,
    target_w: u32,
    target_h: u32,
    scaling: Scaling,
) -> (MFVideoNormalizedRect, RECT) {
    let mut src = MFVideoNormalizedRect {
        left: 0.0,
        top: 0.0,
        right: 1.0,
        bottom: 1.0,
    };
    let mut dst = RECT {
        left: 0,
        top: 0,
        right: target_w as i32,
        bottom: target_h as i32,
    };
    let original = w as f32 / h as f32;
    let ratio = target_w as f32 / target_h as f32 / original;
    match scaling {
        Scaling::Fill | Scaling::Span => {
            src.left = (1.0 - ratio.min(1.0)) * 0.5;
            src.right = 1.0 - src.left;
            src.top = (1.0 - ratio.recip().min(1.0)) * 0.5;
            src.bottom = 1.0 - src.top;
        }
        Scaling::Fit => {
            dst.left = (target_w as f32 * (1.0 - ratio.recip().min(1.0)) * 0.5).round() as i32;
            dst.right -= dst.left;
            dst.top = (target_h as f32 * (1.0 - ratio.min(1.0)) * 0.5).round() as i32;
            dst.bottom -= dst.top;
            // Extreme aspect ratios must never produce an empty rectangle.
            dst.right = dst.right.max(dst.left + 1);
            dst.bottom = dst.bottom.max(dst.top + 1);
        }
        Scaling::Stretch => {}
    }
    (src, dst)
}

pub fn thumbnail(path: &Path, output: &Path) -> Result<(u32, u32, Option<f32>)> {
    let source = Source::new(path, true, 0, false)?;
    let until = Instant::now() + Duration::from_secs(5);
    while source.tick()?.is_none() {
        if Instant::now() >= until {
            bail!("Timed out while waiting for the first video frame.");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let (w, h) = source.dimensions()?;
    let width = w.min(640);
    let height = (u64::from(width) * u64::from(h) / u64::from(w)).clamp(1, 640) as u32;
    let mut desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    // SAFETY: Mapped rows stay within texture bounds and row pitch; unmap before release.
    let pixels = unsafe {
        let mut texture = None;
        source
            .device
            .CreateTexture2D(&desc, None, Some(&mut texture))?;
        let texture = texture.context("Missing thumbnail texture")?;
        let (src, dst) = rectangles(w, h, width, height, Scaling::Stretch);
        source.transfer(&texture, &src, &dst)?;
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut staging = None;
        source
            .device
            .CreateTexture2D(&desc, None, Some(&mut staging))?;
        let staging = staging.context("Missing thumbnail staging texture")?;
        source.context.CopyResource(&staging, &texture);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        source
            .context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let data = std::slice::from_raw_parts(
            mapped.pData.cast::<u8>(),
            mapped.RowPitch as usize * height as usize,
        );
        let row_bytes = (width * 4) as usize;
        let mut pixels = vec![255u8; row_bytes * height as usize];
        for (src_row, dst_row) in data
            .chunks_exact(mapped.RowPitch as usize)
            .zip(pixels.chunks_exact_mut(row_bytes))
        {
            for (bgra, rgba) in src_row[..row_bytes]
                .chunks_exact(4)
                .zip(dst_row.chunks_exact_mut(4))
            {
                rgba[0] = bgra[2];
                rgba[1] = bgra[1];
                rgba[2] = bgra[0];
            }
        }
        source.context.Unmap(&staging, 0);
        pixels
    };
    crate::shader::save_png(output, width, height, &pixels)?;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: The path stays live; this reader only queries metadata.
    let fps = unsafe {
        MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None)
            .ok()
            .and_then(|reader| {
                reader
                    .GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)
                    .ok()
            })
            .and_then(|media_type| media_type.GetUINT64(&MF_MT_FRAME_RATE).ok())
            .filter(|&rate| rate as u32 != 0 && rate >> 32 != 0)
            .map(|rate| (rate >> 32) as f32 / (rate as u32) as f32)
    };
    Ok((w, h, fps))
}

pub(crate) fn validate_proxy_with_runtime(path: &Path, expected: (u32, u32)) -> Result<()> {
    let source = Source::new(path, true, 0, false)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if source.tick()?.is_some() {
            let actual = source.dimensions()?;
            if actual != expected {
                bail!(
                    "The encoded proxy is {}x{}, expected {}x{}.",
                    actual.0,
                    actual.1,
                    expected.0,
                    expected.1
                );
            }
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("Media Foundation did not decode a frame from the encoded proxy.");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}
