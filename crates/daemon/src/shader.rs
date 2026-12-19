use std::{
    borrow::Cow,
    cell::Cell,
    fs,
    num::NonZeroIsize,
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use lumenwall_shared::{
    Config, Kind, Scaling, Wallpaper,
    shaders::{
        MAX_SHADER_BYTES, VERTEX, VERTEX_HLSL, compile_hlsl, read_hlsl, uniforms,
        validate_wgsl_source,
    },
    validate_local_file,
};
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle,
};
use wgpu::*;
use windows::Win32::{
    Foundation::{HWND, POINT},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
        WindowsAndMessaging::GetCursorPos,
    },
};

use crate::{governor, shell::Bounds};

const OCCLUSION_POLL_INTERVAL: Duration = Duration::from_millis(300);

enum Code {
    Wgsl(String),
    SpirV(Vec<u32>),
    Hlsl(String),
}

impl Code {
    fn read(item: &Wallpaper, allow_passthrough: bool) -> Result<Self> {
        let path = item
            .path
            .as_deref()
            .context("Wallpaper source file is unavailable")?;
        let path = validate_local_file(path, Some(MAX_SHADER_BYTES))?;
        if item.kind == Kind::Wgsl {
            let source = fs::read_to_string(&path).context("Shader file must be valid UTF-8")?;
            validate_wgsl_source(&source)?;
            return Ok(Self::Wgsl(source));
        }
        match compile_hlsl(&path) {
            Ok(words) => Ok(Self::SpirV(words)),
            Err(dxc_err) if allow_passthrough => {
                // Universal Windows fallback: compile HLSL in-process via built-in d3dcompiler_47.dll
                // when no SPIR-V-capable dxc.exe is present on the user's machine.
                let source = read_hlsl(&path).map_err(|_| dxc_err)?;
                Ok(Self::Hlsl(source))
            }
            Err(dxc_err) => Err(dxc_err),
        }
    }
}

pub(crate) struct Gpu {
    pub(crate) instance: Instance,
    pub(crate) adapter: Adapter,
    pub(crate) device: Device,
    pub(crate) queue: Queue,
}

impl Gpu {
    pub(crate) fn instance() -> Instance {
        let mut desc = InstanceDescriptor::new_without_display_handle();
        desc.backends = Backends::DX12;
        Instance::new(desc)
    }

    pub(crate) fn new(instance: Instance, surface: Option<&Surface<'_>>) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::LowPower,
            compatible_surface: surface,
            ..Default::default()
        }))
        .or_else(|_| {
            pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
                power_preference: PowerPreference::None,
                compatible_surface: surface,
                ..Default::default()
            }))
        })
        .context("No Direct3D 12 adapter found")?;
        let required_features = if adapter.features().contains(Features::PASSTHROUGH_SHADERS) {
            Features::PASSTHROUGH_SHADERS
        } else {
            Features::empty()
        };
        let memory_hints = MemoryHints::Manual {
            suballocated_device_memory_block_size: 4 * 1024 * 1024..16 * 1024 * 1024,
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            required_features,
            // SAFETY: Passthrough shaders only run validated local HLSL compiled by D3DCompile.
            experimental_features: unsafe { ExperimentalFeatures::enabled() },
            memory_hints: memory_hints.clone(),
            ..Default::default()
        }))
        .or_else(|_| {
            pollster::block_on(adapter.request_device(&DeviceDescriptor {
                required_features,
                required_limits: Limits::downlevel_defaults().using_resolution(adapter.limits()),
                // SAFETY: Passthrough shaders only run validated local HLSL compiled by D3DCompile.
                experimental_features: unsafe { ExperimentalFeatures::enabled() },
                memory_hints,
                ..Default::default()
            }))
        })?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
        })
    }
}

pub struct Shader {
    pipeline: RenderPipeline,
    uniforms: Buffer,
    group: BindGroup,
}

impl Shader {
    fn new(gpu: &Gpu, item: &Wallpaper, format: TextureFormat) -> Result<Self> {
        let allow_passthrough = gpu
            .device
            .features()
            .contains(Features::PASSTHROUGH_SHADERS);
        let code = Code::read(item, allow_passthrough)?;
        let d = &gpu.device;
        let errors = d.push_error_scope(ErrorFilter::Validation);
        let (vertex, fragment) = match &code {
            Code::Wgsl(wgsl) => (
                d.create_shader_module(ShaderModuleDescriptor {
                    label: Some("Fullscreen triangle"),
                    source: ShaderSource::Wgsl(VERTEX.into()),
                }),
                d.create_shader_module(ShaderModuleDescriptor {
                    label: Some(&item.title),
                    source: ShaderSource::Wgsl(Cow::Borrowed(wgsl)),
                }),
            ),
            Code::SpirV(words) => (
                d.create_shader_module(ShaderModuleDescriptor {
                    label: Some("Fullscreen triangle"),
                    source: ShaderSource::Wgsl(VERTEX.into()),
                }),
                d.create_shader_module(ShaderModuleDescriptor {
                    label: Some(&item.title),
                    source: ShaderSource::SpirV(Cow::Borrowed(words)),
                }),
            ),
            Code::Hlsl(hlsl) => {
                // SAFETY: Both HLSL shaders have been validated (no null bytes / #include) and
                // match the fixed M7Uniforms cbuffer (b0) and SV_VertexID/TEXCOORD0 signature.
                unsafe {
                    (
                        d.create_shader_module_passthrough(ShaderModuleDescriptorPassthrough {
                            label: Some("Fullscreen triangle HLSL"),
                            entry_points: Cow::Borrowed(&[PassthroughShaderEntryPoint {
                                name: Cow::Borrowed("vs_main"),
                                workgroup_size: (0, 0, 0),
                            }]),
                            hlsl: Some(Cow::Borrowed(VERTEX_HLSL)),
                            ..Default::default()
                        }),
                        d.create_shader_module_passthrough(ShaderModuleDescriptorPassthrough {
                            label: Some(&item.title),
                            entry_points: Cow::Borrowed(&[PassthroughShaderEntryPoint {
                                name: Cow::Borrowed("fs_main"),
                                workgroup_size: (0, 0, 0),
                            }]),
                            hlsl: Some(Cow::Borrowed(hlsl)),
                            ..Default::default()
                        }),
                    )
                }
            }
        };
        let uniforms = d.create_buffer(&BufferDescriptor {
            label: Some("Wallpaper uniforms"),
            size: 80,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: BufferSize::new(80),
                },
                count: None,
            }],
        });
        let group = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let pipeline_layout = d.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = d.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some(&item.title),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &vertex,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &fragment,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        if let Some(error) = pollster::block_on(errors.pop()) {
            bail!("{}: {error}", item.title);
        }
        Ok(Self {
            pipeline,
            uniforms,
            group,
        })
    }

    fn draw(&self, gpu: &Gpu, target: &Texture, data: [f32; 20], encoder: &mut CommandEncoder) {
        gpu.queue
            .write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&data));
        let view = target.create_view(&TextureViewDescriptor::default());
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

pub struct DesktopShader {
    hwnd: HWND,
    surface: Surface<'static>,
    surface_config: SurfaceConfiguration,
    shader: Shader,
    gpu: Arc<Gpu>,
    started: Instant,
    source_aspect: f32,
    origin: [i32; 2],
    window_size: [u32; 2],
    occlusion: Cell<(Instant, bool)>,
}

fn capped_render_size(width: u32, height: u32, lite: bool, max_dim: u32) -> (u32, u32) {
    let (max_w, max_h) = if lite { (1280, 720) } else { (1920, 1080) };
    let max_w = max_w.min(max_dim.max(1));
    let max_h = max_h.min(max_dim.max(1));
    let w = width.max(1);
    let h = height.max(1);
    if w <= max_w && h <= max_h {
        return (w, h);
    }
    let scale = (max_w as f64 / w as f64).min(max_h as f64 / h as f64);
    (
        ((w as f64 * scale).round() as u32).clamp(1, max_dim.max(1)),
        ((h as f64 * scale).round() as u32).clamp(1, max_dim.max(1)),
    )
}

impl DesktopShader {
    pub fn new(
        shared_gpu: Option<&Arc<Gpu>>,
        hwnd: HWND,
        bounds: Bounds,
        item: &Wallpaper,
        lite: bool,
    ) -> Result<(Self, Arc<Gpu>)> {
        let hwnd_raw = hwnd;
        let hwnd = NonZeroIsize::new(hwnd.0 as isize).context("Missing desktop window")?;
        let instance = shared_gpu.map_or_else(Gpu::instance, |g| g.instance.clone());
        // SAFETY: The window and renderer outlive this surface.
        let surface = unsafe {
            instance.create_surface_unsafe(SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                raw_window_handle: RawWindowHandle::Win32(Win32WindowHandle::new(hwnd)),
            })
        }?;
        let gpu = match shared_gpu {
            Some(existing) if existing.adapter.is_surface_supported(&surface) => existing.clone(),
            _ => Arc::new(Gpu::new(instance, Some(&surface))?),
        };
        let info = gpu.adapter.get_info();
        let effective_lite = lite
            || matches!(
                info.device_type,
                DeviceType::IntegratedGpu | DeviceType::Cpu | DeviceType::VirtualGpu
            );
        let max_dim = gpu.device.limits().max_texture_dimension_2d;
        let (render_w, render_h) =
            capped_render_size(bounds.width, bounds.height, effective_lite, max_dim);
        let mut surface_config = surface
            .get_default_config(&gpu.adapter, render_w, render_h)
            .context("Wallpaper surface is incompatible with this GPU")?;
        let caps = surface.get_capabilities(&gpu.adapter);
        if caps.alpha_modes.contains(&CompositeAlphaMode::Opaque) {
            surface_config.alpha_mode = CompositeAlphaMode::Opaque;
        }
        surface_config.desired_maximum_frame_latency = 1;
        surface_config.present_mode = PresentMode::Fifo;
        surface.configure(&gpu.device, &surface_config);
        let shader = Shader::new(&gpu, item, surface_config.format)?;
        Ok((
            Self {
                hwnd: hwnd_raw,
                surface,
                surface_config,
                shader,
                gpu: gpu.clone(),
                started: Instant::now(),
                source_aspect: item.width as f32 / item.height.max(1) as f32,
                origin: [bounds.x, bounds.y],
                window_size: [bounds.width.max(1), bounds.height.max(1)],
                occlusion: Cell::new((Instant::now() - OCCLUSION_POLL_INTERVAL, false)),
            },
            gpu,
        ))
    }

    fn is_occluded(&self) -> bool {
        let (last_at, last_val) = self.occlusion.get();
        if last_at.elapsed() < OCCLUSION_POLL_INTERVAL {
            return last_val;
        }
        let occluded = governor::is_hwnd_occluded(self.hwnd);
        self.occlusion.set((Instant::now(), occluded));
        occluded
    }

    pub fn draw(&self, config: &Config, audio: [f32; 4]) -> Result<()> {
        if self.surface_config.width == 0 || self.surface_config.height == 0 || self.is_occluded() {
            return Ok(());
        }
        use CurrentSurfaceTexture::*;
        let frame = match self.surface.get_current_texture() {
            Success(frame) | Suboptimal(frame) => frame,
            Timeout | Occluded => return Ok(()),
            Outdated | Lost => {
                self.surface
                    .configure(&self.gpu.device, &self.surface_config);
                return Ok(());
            }
            Validation => bail!("The desktop graphics surface failed validation"),
        };
        let (w, h) = (self.surface_config.width, self.surface_config.height);
        let mouse = cursor_uniform(self.origin, self.window_size);
        let data = uniforms(
            [w, h],
            self.started.elapsed().as_secs_f32() * config.shader_speed,
            config.shader_color,
            audio,
            mouse,
            config.scaling,
            self.source_aspect,
        );
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.shader
            .draw(&self.gpu, &frame.texture, data, &mut encoder);
        self.gpu.queue.submit([encoder.finish()]);
        self.gpu.queue.present(frame);
        Ok(())
    }
}

fn cursor_uniform(origin: [i32; 2], dimensions: [u32; 2]) -> [f32; 4] {
    let mut point = POINT::default();
    // SAFETY: The pointer is a valid writable Win32 point.
    if unsafe { GetCursorPos(&mut point) }.is_err() {
        return [0.0; 4];
    }
    let [width, height] = dimensions;
    let x = point.x - origin[0];
    let y = point.y - origin[1];
    let inside = x >= 0 && y >= 0 && x < width as i32 && y < height as i32;
    [
        x as f32 / width.max(1) as f32,
        y as f32 / height.max(1) as f32,
        // SAFETY: This query only reads the left mouse-button state.
        (unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) } as u16 & 0x8000 != 0) as u8 as f32,
        inside as u8 as f32,
    ]
}

pub fn thumbnail(item: &Wallpaper, path: &Path) -> Result<()> {
    const W: u32 = 640;
    const H: u32 = 360;
    let gpu = Gpu::new(Gpu::instance(), None)?;
    let format = TextureFormat::Rgba8Unorm;
    let shader = Shader::new(&gpu, item, format)?;
    let size = Extent3d {
        width: W,
        height: H,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let buffer = gpu.device.create_buffer(&BufferDescriptor {
        label: None,
        size: (W * H * 4) as u64,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    shader.draw(
        &gpu,
        &texture,
        uniforms(
            [W, H],
            0.65,
            [255; 3],
            [0.0; 4],
            [0.0; 4],
            Scaling::Fill,
            16.0 / 9.0,
        ),
        &mut encoder,
    );
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(W * 4),
                rows_per_image: Some(H),
            },
        },
        size,
    );
    let index = gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = mpsc::channel();
    buffer.slice(..).map_async(MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    gpu.device.poll(PollType::Wait {
        submission_index: index,
        timeout: Some(Duration::from_secs(5)),
    })?;
    rx.recv_timeout(Duration::from_secs(2))??;
    let pixels = buffer.slice(..).get_mapped_range()?;
    save_png(path, W, H, &pixels)
}

pub fn save_png(path: &Path, width: u32, height: u32, pixels: &[u8]) -> Result<()> {
    let file = fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels)?;
    Ok(())
}
