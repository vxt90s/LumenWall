#![windows_subsystem = "windows"]

mod live_preview;
mod style;
mod video_preview;
mod views;

use std::{
    collections::HashMap,
    fs,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command as Process, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align2, Color32, Context, Image, Rect, Ui, Vec2, ViewportCommand, pos2, vec2,
};
use lumenwall_shared::{
    Command, Config, Reply, Snapshot, Wallpaper, config_dir, dpi_awareness, send,
    validate_thumbnail_path,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND},
    Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
    System::Threading::{CreateMutexW, ReleaseMutex},
    UI::{
        Shell::ShellExecuteW,
        WindowsAndMessaging::{
            FindWindowW, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
        },
    },
};
use windows::core::{PCWSTR, w};

use style::{MUTED, TEXT, Tone, button, child, icon, rect, text};

fn main() {
    dpi_awareness();
    if let Err(error) = launch() {
        eprintln!("{error}");
        if let Ok(dir) = config_dir() {
            let _ = fs::create_dir_all(&dir);
            let _ = fs::write(dir.join("studio-error.log"), error.to_string());
        }
    }
}

fn launch() -> eframe::Result {
    // The daemon and Studio use separate singleton mutexes.
    let mutex = match unsafe { CreateMutexW(None, true, w!("Local\\LumenWallStudio")) } {
        Ok(handle) => handle,
        Err(error) => {
            eprintln!("Could not enforce one Studio window: {error}");
            return Ok(());
        }
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        focus_existing_studio();
        let _ = unsafe { CloseHandle(mutex) };
        return Ok(());
    }
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 680.0])
            .with_min_inner_size([960.0, 580.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_drag_and_drop(true),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(ref mut create_new) =
        options.wgpu_options.wgpu_setup
    {
        create_new.power_preference = wgpu::PowerPreference::LowPower;
        let base_descriptor = create_new.device_descriptor.clone();
        create_new.device_descriptor = Arc::new(move |adapter| {
            let mut desc = base_descriptor(adapter);
            if adapter
                .features()
                .contains(wgpu::Features::PASSTHROUGH_SHADERS)
            {
                desc.required_features |= wgpu::Features::PASSTHROUGH_SHADERS;
                // SAFETY: Passthrough shaders only run validated local HLSL via D3DCompile.
                desc.experimental_features = unsafe { wgpu::ExperimentalFeatures::enabled() };
            }
            desc
        });
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!(
        "../../../assets/brand/lumenwall_logo_512.png"
    )) {
        options.viewport = options.viewport.with_icon(icon);
    }
    let result = eframe::run_native(
        "LumenWall",
        options,
        Box::new(|cc| {
            style::style(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let _ = window_vibrancy::apply_acrylic(cc, Some((18, 15, 28, 215)));
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(win32) = handle.as_raw()
            {
                // SAFETY: eframe owns this HWND; DWM copies the preference.
                let _ = unsafe {
                    DwmSetWindowAttribute(
                        HWND(win32.hwnd.get() as *mut _),
                        DWMWA_WINDOW_CORNER_PREFERENCE,
                        (&DWMWCP_ROUND
                            as *const windows::Win32::Graphics::Dwm::DWM_WINDOW_CORNER_PREFERENCE)
                            .cast(),
                        4,
                    )
                };
            }
            Ok(Box::new(Studio::new(
                &cc.egui_ctx,
                cc.wgpu_render_state.clone(),
            )))
        }),
    );
    // SAFETY: This process holds the mutex until its window loop exits.
    unsafe {
        let _ = ReleaseMutex(mutex);
        let _ = CloseHandle(mutex);
    }
    result
}

fn focus_existing_studio() {
    for _ in 0..20 {
        if let Ok(window) = unsafe { FindWindowW(PCWSTR::null(), w!("LumenWall")) }
            && !window.0.is_null()
        {
            // SAFETY: FindWindowW returned the window used to focus Studio.
            unsafe {
                let _ = ShowWindow(window, SW_RESTORE);
                let _ = SetForegroundWindow(window);
            }
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn open_discord() -> anyhow::Result<()> {
    let url: Vec<u16> = "https://github.com/vxt90s/LumenWall\0".encode_utf16().collect();
    // SAFETY: The operation and URL are null-terminated buffers kept live for the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as usize <= 32 {
        anyhow::bail!("Windows could not open the LumenWall GitHub page.");
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Library,
    Shaders,
    Audio,
    Displays,
    Settings,
}

impl Page {
    const ITEMS: [(Self, &'static str, &'static str); 4] = [
        (Self::Library, "Library", "library"),
        (Self::Shaders, "HLSL Shaders", "shaders"),
        (Self::Audio, "Audio Reactive", "audio"),
        (Self::Displays, "Displays", "displays"),
    ];

    fn title(self) -> &'static str {
        if self == Self::Settings {
            return "Settings";
        }
        Self::ITEMS
            .iter()
            .find(|item| item.0 == self)
            .map_or("", |item| item.1)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Filter {
    All,
    Videos,
    Shaders,
    Favorites,
}

enum Dialog {
    Rename { id: String, title: String },
    Remove { id: String, title: String },
}

struct Studio {
    page: Page,
    filter: Filter,
    search: String,
    selected: String,
    target: String,
    snapshot: Snapshot,
    connected: bool,
    connection_error: Option<String>,
    importing: bool,
    notice: Option<(String, bool, Instant)>,
    dialog: Option<Dialog>,
    previews: HashMap<String, Arc<[u8]>>,
    live: Option<live_preview::Preview>,
    requests: mpsc::Sender<Command>,
    replies: mpsc::Receiver<(bool, anyhow::Result<Reply>)>,
    volume: u8,
    gain: f32,
    speed: f32,
    color: [u8; 3],
}

impl Studio {
    fn new(ctx: &Context, render: Option<eframe::egui_wgpu::RenderState>) -> Self {
        let config = Config::default();
        let (requests, input) = mpsc::channel();
        let (output, replies) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || connection(input, output, ctx));
        Self {
            page: Page::Library,
            filter: Filter::All,
            search: String::new(),
            selected: config.current.clone(),
            target: String::new(),
            volume: config.volume,
            gain: config.audio_gain,
            speed: config.shader_speed,
            color: config.shader_color,
            snapshot: Snapshot {
                config,
                ..Default::default()
            },
            connected: false,
            connection_error: None,
            importing: false,
            notice: None,
            dialog: None,
            previews: HashMap::new(),
            live: render.map(live_preview::Preview::new),
            requests,
            replies,
        }
    }

    fn command(&mut self, command: Command) {
        if !self.connected {
            self.notice = Some((
                "Waiting for the wallpaper daemon".into(),
                true,
                Instant::now(),
            ));
            return;
        }
        if matches!(command, Command::Import(_)) {
            self.importing = true;
        }
        if self.requests.send(command).is_err() {
            self.importing = false;
            self.notice = Some(("The daemon connection closed".into(), true, Instant::now()));
        }
    }

    fn pick(&mut self, shaders: bool) {
        if self.importing {
            return;
        }
        let picker = rfd::FileDialog::new().set_title("Add wallpaper");
        let picker = if shaders {
            picker.add_filter("Shaders", &["wgsl", "hlsl"])
        } else {
            picker.add_filter("Wallpapers", &["mp4", "webm", "mkv", "wgsl", "hlsl"])
        };
        if let Some(paths) = picker.pick_files() {
            self.command(Command::Import(paths));
        }
    }

    fn select_or_apply(&mut self, id: String, apply: bool) {
        self.selected = id.clone();
        if apply {
            self.command(Command::Apply {
                id,
                display: self.target.clone(),
            });
        }
    }

    fn receive(&mut self, ctx: &Context, ui_active: bool) {
        while let Ok((import, reply)) = self.replies.try_recv() {
            if import {
                self.importing = false;
            }
            match reply {
                Ok(reply) => {
                    let config = &reply.snapshot.config;
                    if config.library.len() < self.snapshot.config.library.len() {
                        self.previews.retain(|id, _| {
                            if config.wallpaper(id).is_some() {
                                return true;
                            }
                            ctx.forget_image(&format!("bytes://m7-preview-{id}.png"));
                            false
                        });
                        if config.library.is_empty()
                            && let Some(live) = &mut self.live
                        {
                            live.clear();
                        }
                    }
                    if config.wallpaper(&self.selected).is_none() {
                        self.selected = if config.wallpaper(&config.current).is_some() {
                            config.current.clone()
                        } else {
                            config
                                .library
                                .first()
                                .map_or_else(String::new, |item| item.id.clone())
                        };
                    }
                    if !self.target.is_empty()
                        && !reply
                            .snapshot
                            .displays
                            .iter()
                            .any(|display| display.id == self.target)
                    {
                        self.target.clear();
                    }
                    if !self.connected || !ui_active {
                        self.volume = config.volume;
                        self.gain = config.audio_gain;
                        self.speed = config.shader_speed;
                        self.color = config.shader_color;
                    }
                    self.connected = true;
                    self.connection_error = None;
                    self.snapshot = reply.snapshot;
                    if let Some(error) = reply.error {
                        self.notice = Some((error, true, Instant::now()));
                    } else if let Some(message) = reply.message {
                        self.notice = Some((message, false, Instant::now()));
                    }
                }
                Err(error) => {
                    let message = format!("Daemon connection lost. {error}");
                    if self.connected || import {
                        self.notice = Some((message.clone(), true, Instant::now()));
                    }
                    self.connection_error = Some(message);
                    self.connected = false;
                }
            }
        }
    }

    fn preview(&mut self, ui: &Ui, r: Rect, item: &Wallpaper, radius: egui::CornerRadius) {
        ui.painter()
            .rect_filled(r, radius, Color32::from_rgb(28, 22, 47));
        let bytes = self.previews.entry(item.id.clone()).or_insert_with(|| {
            item.thumbnail
                .as_deref()
                .and_then(validate_thumbnail_path)
                .filter(|path| fs::metadata(path).is_ok_and(|meta| meta.len() <= 10 * 1024 * 1024))
                .and_then(|path| fs::read(path).ok())
                .map(Arc::<[u8]>::from)
                .unwrap_or_default()
        });
        if !bytes.is_empty() {
            let ratio = r.width() / r.height();
            let source_ratio = if item.kind.shader() {
                16.0 / 9.0
            } else {
                item.width as f32 / item.height.max(1) as f32
            };
            let factor = ratio / source_ratio;
            let uv = Rect::from_center_size(
                pos2(0.5, 0.5),
                vec2(factor.min(1.0), factor.recip().min(1.0)),
            );
            Image::from_bytes(format!("bytes://m7-preview-{}.png", item.id), bytes.clone())
                .uv(uv)
                .corner_radius(radius)
                .paint_at(ui, r);
        } else {
            icon(
                ui,
                Rect::from_center_size(r.center(), Vec2::splat(30.0)),
                if item.kind.shader() {
                    "shaders"
                } else {
                    "play"
                },
            );
        }
    }

    fn header(&self, ui: &mut Ui, r: Rect) {
        let size = 27.0;
        let mark = rect(r.left() + 18.0, r.center().y - size * 0.5, size, size);
        ui.put(
            mark,
            Image::from_bytes(
                "bytes://lumenwall-brand-header.png",
                include_bytes!("../../../assets/brand/lumenwall_logo_512.png"),
            )
            .fit_to_exact_size(mark.size())
            .corner_radius(7),
        );
        ui.put(
            rect(r.left() + 54.0, r.center().y - 13.0, 157.0, 26.0),
            egui::Label::new(
                egui::RichText::new("LumenWall")
                    .size(20.0)
                    .strong()
                    .color(TEXT),
            )
            .selectable(false),
        );

        let p = ui.painter();
        let t = &self.snapshot.telemetry;
        let pill = Rect::from_center_size(r.center(), vec2(397.0, 30.0));
        style::panel(p, pill, 8);
        let online = if self.connected {
            Color32::from_rgb(67, 228, 146)
        } else {
            MUTED
        };
        p.circle_filled(pos2(pill.left() + 15.0, pill.center().y), 3.5, online);
        let fmt = |value: Option<f64>, unit: &str, precision| {
            value.map_or("—".into(), |v| format!("{v:.precision$}{unit}"))
        };
        let values = [
            format!("CPU {}", fmt(t.cpu, "%", 1)),
            format!("GPU {}", fmt(t.gpu, "%", 1)),
            format!("VRAM {}", fmt(t.vram_mb, " MB", 0)),
            format!("RAM {}", fmt(t.ram_mb, " MB", 0)),
        ];
        for (i, label) in values.iter().enumerate() {
            let x = pill.left() + 26.0 + i as f32 * 92.0;
            if i != 0 {
                p.line_segment(
                    [
                        pos2(x - 9.0, pill.top() + 8.0),
                        pos2(x - 9.0, pill.bottom() - 8.0),
                    ],
                    egui::Stroke::new(1.0, style::EDGE),
                );
            }
            text(
                p,
                pos2(x, pill.center().y),
                Align2::LEFT_CENTER,
                label,
                12.5,
                TEXT,
            );
        }
        let button_width = 42.0;
        style::drag_region(
            ui,
            rect(
                r.left(),
                r.top(),
                r.width() - button_width * 3.0 - 3.0,
                r.height(),
            ),
        );
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        let chrome = [
            ("win_minimize", "Minimize", ViewportCommand::Minimized(true)),
            (
                if maximized {
                    "win_restore"
                } else {
                    "win_maximize"
                },
                if maximized { "Restore" } else { "Maximize" },
                ViewportCommand::Maximized(!maximized),
            ),
            ("win_close", "Close Studio", ViewportCommand::Close),
        ];
        for (i, (symbol, tip, command)) in chrome.into_iter().enumerate() {
            let r = rect(
                r.right() - (3 - i) as f32 * button_width,
                r.top() + 2.0,
                button_width,
                r.height() - 4.0,
            );
            if button(ui, r, "", Some(symbol), Tone::Bare)
                .on_hover_text(tip)
                .clicked()
            {
                ui.ctx().send_viewport_cmd(command);
            }
        }
    }
}

impl eframe::App for Studio {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn logic(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if ctx.input(|i| i.pointer.hover_pos().is_none() || i.viewport().minimized == Some(true))
            && let Some(live) = &mut self.live
        {
            live.clear();
        }
        self.receive(ctx, ctx.input(|i| i.pointer.any_down()));
        let drops = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_owned())
                .collect::<Vec<_>>()
        });
        if !drops.is_empty() && !self.importing {
            self.command(Command::Import(drops));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let root = ui.max_rect();
        let nav_width = (root.width() * 0.154).clamp(148.0, 190.0);
        let inspector_width = (root.width() * 0.278).clamp(278.0, 325.0);
        let header = rect(root.left(), root.top(), root.width(), 46.0);
        let nav = rect(
            root.left(),
            header.bottom(),
            nav_width,
            root.height() - header.height(),
        );
        let inspector = rect(
            root.right() - inspector_width,
            nav.top(),
            inspector_width,
            nav.height(),
        );
        let content = Rect::from_min_max(
            pos2(nav.right(), nav.top()),
            pos2(inspector.left(), root.bottom()),
        );
        style::background(ui.painter(), root, nav, inspector, header);
        self.header(&mut child(ui, header, "header"), header);
        let mut nav_ui = child(ui, nav, "nav");
        for (i, (page, title, symbol)) in Page::ITEMS.into_iter().enumerate() {
            let r = rect(
                nav.left() + 9.0,
                nav.top() + 25.0 + i as f32 * 44.0,
                nav.width() - 18.0,
                38.0,
            );
            if style::navigation(&mut nav_ui, r, title, symbol, self.page == page).clicked() {
                self.page = page;
            }
        }
        let settings = rect(
            nav.left() + 9.0,
            nav.bottom() - 48.0,
            nav.width() - 18.0,
            38.0,
        );
        let discord = rect(nav.center().x - 19.0, settings.top() - 53.0, 38.0, 38.0);
        let discord_response = nav_ui
            .interact(
                discord,
                nav_ui.scope_id().with("discord-invite"),
                egui::Sense::click(),
            )
            .on_hover_text("Open LumenWall on GitHub");
        nav_ui
            .painter()
            .circle_filled(discord.center(), 18.0, Color32::from_rgb(88, 101, 242));
        nav_ui.put(
            rect(
                discord.center().x - 11.0,
                discord.center().y - 8.0,
                22.0,
                17.0,
            ),
            Image::from_bytes(
                "bytes://discord-official-brand.svg",
                include_bytes!("../../../assets/icons/discord.svg"),
            )
            .fit_to_exact_size(vec2(22.0, 17.0)),
        );
        if discord_response.clicked()
            && let Err(error) = open_discord()
        {
            self.external_error(error.to_string());
        }
        if style::navigation(
            &mut nav_ui,
            settings,
            "Settings",
            "settings",
            self.page == Page::Settings,
        )
        .clicked()
        {
            self.page = Page::Settings;
        }
        let center = content.shrink2(vec2(18.0, 16.0));
        self.content(&mut child(ui, center, self.page.title()), center);
        if let Some(live) = &mut self.live {
            live.finish_frame();
        }
        let right = inspector.shrink2(vec2(14.0, 15.0));
        self.inspector(&mut child(ui, right, "inspector"), right);
        self.draw_dialog(ui.ctx());
        self.notifications(ui, content);
        resize_border(ui, root);
    }
}

fn resize_border(ui: &mut Ui, root: Rect) {
    use egui::{CursorIcon, ResizeDirection as R};
    if ui.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let (x, y, w, h) = (root.left(), root.top(), root.width(), root.height());
    let edges = [
        (
            rect(x + 7.0, y, w - 14.0, 4.0),
            R::North,
            CursorIcon::ResizeVertical,
        ),
        (
            rect(x + 7.0, y + h - 4.0, w - 14.0, 4.0),
            R::South,
            CursorIcon::ResizeVertical,
        ),
        (
            rect(x, y + 7.0, 4.0, h - 14.0),
            R::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            rect(x + w - 4.0, y + 7.0, 4.0, h - 14.0),
            R::East,
            CursorIcon::ResizeHorizontal,
        ),
        (rect(x, y, 7.0, 7.0), R::NorthWest, CursorIcon::ResizeNwSe),
        (
            rect(x + w - 7.0, y, 7.0, 7.0),
            R::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            rect(x, y + h - 7.0, 7.0, 7.0),
            R::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            rect(x + w - 7.0, y + h - 7.0, 7.0, 7.0),
            R::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
    ];
    for (i, (r, direction, cursor)) in edges.into_iter().enumerate() {
        if ui
            .interact(r, ui.scope_id().with(("resize", i)), egui::Sense::drag())
            .on_hover_cursor(cursor)
            .drag_started()
        {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

fn connection(
    commands: mpsc::Receiver<Command>,
    replies: mpsc::Sender<(bool, anyhow::Result<Reply>)>,
    ctx: Context,
) {
    let mut first = true;
    let mut poll_at = Instant::now();
    let mut restart_at = Instant::now();
    loop {
        let command = match commands.recv_timeout(poll_at.saturating_duration_since(Instant::now()))
        {
            Ok(command) => command,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                poll_at = Instant::now() + Duration::from_secs(2);
                Command::Status
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let importing = matches!(command, Command::Import(_));
        let mut reply = send(&command);
        // Restart the daemon whenever it is unreachable, not just once, so a
        // crashed wallpaper engine comes back on its own. Cooldown prevents
        // process-spawn spam while it is starting up.
        if reply.is_err() && (first || restart_at.elapsed() >= Duration::from_secs(5)) {
            restart_at = Instant::now();
            reply = start_daemon().and_then(|mut child| {
                let until = Instant::now() + Duration::from_secs(8);
                loop {
                    match send(&Command::Status) {
                        Ok(status) => {
                            if matches!(command, Command::Status) {
                                break Ok(status);
                            }
                            break send(&command);
                        }
                        Err(_) => {
                            if let Ok(Some(exit)) = child.try_wait() {
                                let detail = last_daemon_log()
                                    .map(|line| format!(": {line}"))
                                    .unwrap_or_default();
                                anyhow::bail!("Wallpaper daemon exited ({exit}){detail}");
                            }
                            if Instant::now() >= until {
                                anyhow::bail!("Timed out waiting for the wallpaper daemon.");
                            }
                            thread::sleep(Duration::from_millis(150));
                        }
                    }
                }
            });
        }
        first = false;
        if replies.send((importing, reply)).is_err() {
            break;
        }
        ctx.request_repaint();
    }
}

fn start_daemon() -> anyhow::Result<Child> {
    let exe = std::env::current_exe()?.with_file_name("lumenwall-daemon.exe");
    let child = Process::new(exe)
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(child)
}

fn last_daemon_log() -> Option<String> {
    let path: PathBuf = config_dir().ok()?.join("lumenwall.log");
    let contents = fs::read_to_string(path).ok()?;
    contents
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(|line| line.trim().to_owned())
}
