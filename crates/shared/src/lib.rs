use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use interprocess::local_socket::{
    GenericNamespaced, ListenerOptions, Stream, ToNsName, prelude::*,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

mod desktop;
pub use desktop::{Display, displays, dpi_awareness, set_startup, startup_enabled};
pub mod playback_cache;
pub mod shaders;

pub const PIPE_NAME: &str = "lumenwall_ipc";
pub const ALL_DISPLAYS: &str = "";
pub const RESUME_MESSAGE: &str = "Wallpaper playing";
const MAX_MESSAGE: u64 = 2 * 1024 * 1024;
const REMOVED_STARTER_WALLPAPERS: [&str; 8] = [
    "cyber_grid",
    "aurora_borealis",
    "rain_on_glass",
    "synthwave_drive",
    "starfield",
    "pixel-cat-neighbourhood",
    "painted-little-things",
    "windowlight",
];

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Fps {
    #[default]
    Auto,
    Thirty,
    Sixty,
}

impl Fps {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Thirty, Self::Sixty];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Thirty => "30 FPS",
            Self::Sixty => "60 FPS",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Scaling {
    #[default]
    Fill,
    Fit,
    Stretch,
    Span,
}

impl Scaling {
    pub const ALL: [Self; 4] = [Self::Fill, Self::Fit, Self::Stretch, Self::Span];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fill => "Fill",
            Self::Fit => "Fit",
            Self::Stretch => "Stretch",
            Self::Span => "Span",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Kind {
    Builtin,
    Wgsl,
    Hlsl,
    Mp4,
    Webm,
    Mkv,
}

impl Kind {
    pub fn from_path(path: &Path) -> Result<Self> {
        Ok(
            match path
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "wgsl" => Self::Wgsl,
                "hlsl" => Self::Hlsl,
                "mp4" => Self::Mp4,
                "webm" => Self::Webm,
                "mkv" => Self::Mkv,
                _ => bail!("Choose an MP4, WebM, MKV, WGSL, or HLSL file."),
            },
        )
    }

    pub fn shader(self) -> bool {
        matches!(self, Self::Wgsl | Self::Hlsl)
    }

    pub fn video(self) -> bool {
        matches!(self, Self::Mp4 | Self::Webm | Self::Mkv)
    }

    pub fn builtin(self) -> bool {
        matches!(self, Self::Builtin)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Builtin => "Built-in",
            Self::Wgsl => "WGSL",
            Self::Hlsl => "HLSL",
            Self::Mp4 => "MP4",
            Self::Webm => "WebM",
            Self::Mkv => "MKV",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Wallpaper {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub path: Option<PathBuf>,
    pub favorite: bool,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f32>,
    pub thumbnail: Option<PathBuf>,
}

impl Wallpaper {
    pub fn resolution(&self) -> String {
        format!("{} × {}", self.width, self.height)
    }

    pub fn frame_rate(&self) -> String {
        self.fps
            .map_or_else(|| "Auto".into(), |fps| format!("{fps:.0} FPS"))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub library: Vec<Wallpaper>,
    pub current: String,
    pub assignments: BTreeMap<String, String>,
    pub paused: bool,
    pub muted: bool,
    pub volume: u8,
    pub fps: Fps,
    pub scaling: Scaling,
    pub audio_reactive: bool,
    pub audio_gain: f32,
    pub shader_speed: f32,
    pub shader_color: [u8; 3],
    pub hotkey: bool,
    /// Hold the wallpaper while a fullscreen app is in the foreground.
    pub pause_fullscreen: bool,
    /// Hold the wallpaper while the device runs on battery.
    pub pause_battery: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            library: Vec::new(),
            current: String::new(),
            assignments: BTreeMap::new(),
            paused: false,
            muted: false,
            volume: 80,
            fps: Fps::Auto,
            scaling: Scaling::Fill,
            audio_reactive: false,
            audio_gain: 1.0,
            shader_speed: 1.0,
            shader_color: [255; 3],
            hotkey: true,
            pause_fullscreen: true,
            pause_battery: false,
        }
    }
}

impl Config {
    pub fn wallpaper(&self, id: &str) -> Option<&Wallpaper> {
        self.library.iter().find(|item| item.id == id)
    }

    pub fn assigned(&self, monitor: &str) -> &str {
        if self.scaling != Scaling::Span {
            return self
                .assignments
                .get(monitor)
                .map_or(&self.current, String::as_str);
        }
        &self.current
    }

    pub fn has_selection(&self, displays: &[Display]) -> bool {
        displays.iter().any(|d| !self.assigned(&d.id).is_empty())
    }

    pub fn next(&self) -> Option<String> {
        if self.library.is_empty() {
            return None;
        }
        let index = self.library.iter().position(|item| item.id == self.current);
        Some(
            self.library[index.map_or(0, |i| (i + 1) % self.library.len())]
                .id
                .clone(),
        )
    }

    pub fn load() -> Result<Self> {
        let path = config_dir()?.join("config.json");
        let mut config = match File::open(&path) {
            Ok(file) => {
                let over_limit = file
                    .metadata()
                    .is_ok_and(|meta| meta.len() > 16 * 1024 * 1024);
                if over_limit {
                    let _ = fs::copy(&path, path.with_extension("json.corrupt"));
                    Self::default()
                } else {
                    match serde_json::from_reader(file) {
                        Ok(config) => config,
                        Err(_) => {
                            // A damaged settings file must never keep the daemon from
                            // starting; back it up and continue with defaults.
                            let _ = fs::copy(&path, path.with_extension("json.corrupt"));
                            Self::default()
                        }
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error).with_context(|| format!("Open {}", path.display())),
        };
        let sanitized = config.sanitize();
        let changed = config.remove_starter_wallpapers() || sanitized;
        if changed {
            config.save()?;
        }
        Ok(config)
    }

    /// Normalize and validate persisted settings to guard against tampered or
    /// non-finite values without discarding offline external-drive items.
    fn sanitize(&mut self) -> bool {
        let mut changed = false;
        let clamped_volume = self.volume.min(100);
        if clamped_volume != self.volume {
            self.volume = clamped_volume;
            changed = true;
        }
        let clean_gain = if self.audio_gain.is_finite() {
            self.audio_gain.clamp(0.0, 3.0)
        } else {
            1.0
        };
        if (clean_gain - self.audio_gain).abs() > f32::EPSILON || !self.audio_gain.is_finite() {
            self.audio_gain = clean_gain;
            changed = true;
        }
        let clean_speed = if self.shader_speed.is_finite() {
            self.shader_speed.clamp(0.1, 3.0)
        } else {
            1.0
        };
        if (clean_speed - self.shader_speed).abs() > f32::EPSILON || !self.shader_speed.is_finite()
        {
            self.shader_speed = clean_speed;
            changed = true;
        }
        let before_lib = self.library.len();
        self.library.retain_mut(|item| {
            if !validate_safe_id(&item.id) {
                return false;
            }
            let trimmed: String = item.title.trim().chars().take(100).collect();
            if trimmed.is_empty() {
                return false;
            }
            if trimmed != item.title {
                item.title = trimmed;
                changed = true;
            }
            let valid_fps = item
                .fps
                .filter(|fps| fps.is_finite() && *fps > 0.0 && *fps <= 240.0);
            if valid_fps != item.fps {
                item.fps = valid_fps;
                changed = true;
            }
            if item.kind == Kind::Builtin {
                if item.path.is_some() {
                    item.path = None;
                    changed = true;
                }
            } else {
                let Some(path) = item.path.as_deref() else {
                    return false;
                };
                if !is_safe_syntactic_local_path(path)
                    || Kind::from_path(path).ok() != Some(item.kind)
                {
                    return false;
                }
            }
            if let Some(thumb) = item.thumbnail.as_deref()
                && validate_thumbnail_path(thumb).is_none()
            {
                item.thumbnail = None;
                changed = true;
            }
            true
        });
        if self.library.len() != before_lib {
            changed = true;
        }
        let before_assign = self.assignments.len();
        self.assignments.retain(|display, id| {
            !display.is_empty()
                && display.len() <= 128
                && !display.contains('\0')
                && validate_safe_id(id)
                && self.library.iter().any(|item| item.id == *id)
        });
        if self.assignments.len() != before_assign {
            changed = true;
        }
        if !self.current.is_empty()
            && (!validate_safe_id(&self.current)
                || !self.library.iter().any(|item| item.id == self.current))
        {
            self.current.clear();
            changed = true;
        }
        changed
    }

    fn remove_starter_wallpapers(&mut self) -> bool {
        let old_len = self.library.len();
        let old_current = self.current.clone();
        let old_assignments = self.assignments.len();
        self.library.retain(|item| {
            !(item.path.is_none() && REMOVED_STARTER_WALLPAPERS.contains(&item.id.as_str()))
        });
        self.assignments
            .retain(|_, id| self.library.iter().any(|item| item.id == *id));
        if !self.current.is_empty()
            && !self.library.iter().any(|item| item.id == self.current)
            && REMOVED_STARTER_WALLPAPERS.contains(&self.current.as_str())
        {
            self.current.clear();
        }
        old_len != self.library.len()
            || old_current != self.current
            || old_assignments != self.assignments.len()
    }

    pub fn save(&self) -> Result<()> {
        let directory = config_dir()?;
        fs::create_dir_all(&directory)?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist(directory.join("config.json"))?;
        Ok(())
    }
}

pub fn config_dir() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("LUMENWALL_CONFIG_DIR") {
        anyhow::ensure!(
            !path.is_empty() && !has_control_or_nul(&path),
            "Invalid LUMENWALL_CONFIG_DIR"
        );
        return Ok(path.into());
    }
    Ok(
        PathBuf::from(std::env::var_os("APPDATA").context("APPDATA is unavailable")?)
            .join("LumenWall"),
    )
}

/// Strip Windows verbatim (`\\?\`) and verbatim UNC prefixes for clean paths.
pub fn regular_path(path: &Path) -> PathBuf {
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    const UNC: &[u16] = &[92, 92, 63, 92, 85, 78, 67, 92];
    const VERBATIM: &[u16] = &[92, 92, 63, 92];
    if let Some(rest) = units.strip_prefix(UNC) {
        let name: Vec<_> = [92, 92].into_iter().chain(rest.iter().copied()).collect();
        PathBuf::from(std::ffi::OsString::from_wide(&name))
    } else if let Some(rest) = units.strip_prefix(VERBATIM)
        && rest.get(1) == Some(&(b':' as u16))
    {
        PathBuf::from(std::ffi::OsString::from_wide(rest))
    } else {
        path.to_owned()
    }
}

pub fn validate_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn has_control_or_nul(value: &std::ffi::OsStr) -> bool {
    value.encode_wide().any(|unit| unit < 0x20 || unit == 0x7F)
}

fn has_ads_colon(path: &Path) -> bool {
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    let skip = if units.len() >= 2
        && units[0] < 128
        && (units[0] as u8).is_ascii_alphabetic()
        && units[1] == u16::from(b':')
    {
        2
    } else {
        0
    };
    units[skip..].contains(&u16::from(b':'))
}

fn is_drive_rooted(path: &Path) -> bool {
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    units.len() >= 3
        && units[0] < 128
        && (units[0] as u8).is_ascii_alphabetic()
        && units[1] == u16::from(b':')
        && (units[2] == u16::from(b'\\') || units[2] == u16::from(b'/'))
}

fn is_safe_syntactic_local_path(path: &Path) -> bool {
    if path.as_os_str().is_empty() || has_control_or_nul(path.as_os_str()) {
        return false;
    }
    let clean = regular_path(path);
    if !is_drive_rooted(&clean) || has_ads_colon(&clean) {
        return false;
    }
    !clean
        .components()
        .any(|component| matches!(component, Component::ParentDir))
}

/// Canonicalize and validate that `path` points to a non-empty local regular
/// file (no UNC shares, Windows device namespaces, or Alternate Data Streams).
pub fn validate_local_file(path: &Path, max_bytes: Option<u64>) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        bail!("File path is empty");
    }
    if has_control_or_nul(path.as_os_str()) {
        bail!("File path contains invalid control characters");
    }
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    const DEVICE: &[u16] = &[92, 92, 46, 92];
    const VERBATIM_UNC: &[u16] = &[92, 92, 63, 92, 85, 78, 67, 92];
    const DOUBLE_SLASH: &[u16] = &[92, 92];
    if units.starts_with(DEVICE)
        || units.starts_with(VERBATIM_UNC)
        || units.starts_with(DOUBLE_SLASH) && !units.starts_with(&[92, 92, 63, 92])
    {
        bail!("Network and device paths are not supported");
    }
    let stripped_input = regular_path(path);
    if has_ads_colon(&stripped_input) {
        bail!("Alternate data streams are not allowed");
    }
    let canonical = fs::canonicalize(path)
        .with_context(|| format!("The file is unavailable: {}", path.display()))?;
    let canon_units: Vec<_> = canonical.as_os_str().encode_wide().collect();
    if canon_units.starts_with(VERBATIM_UNC) {
        bail!("Network (UNC) paths are not supported");
    }
    let clean = regular_path(&canonical);
    if !is_drive_rooted(&clean) || has_ads_colon(&clean) {
        bail!("Only local drive file paths are supported");
    }
    let meta = fs::metadata(&clean)?;
    if !meta.is_file() {
        bail!("The selected path is not a regular file");
    }
    if meta.len() == 0 {
        bail!("The file is empty");
    }
    if let Some(limit) = max_bytes
        && meta.len() > limit
    {
        bail!("File exceeds the maximum allowed size of {limit} bytes");
    }
    Ok(clean)
}

/// Validate that a thumbnail path stays strictly inside `<config_dir>/thumbnails`.
pub fn validate_thumbnail_path(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() || has_control_or_nul(path.as_os_str()) {
        return None;
    }
    let thumb_dir = config_dir().ok()?.join("thumbnails");
    let file_name = path.file_name()?;
    let ext = path.extension().and_then(|e| e.to_str())?;
    if !ext.eq_ignore_ascii_case("png") {
        return None;
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    let candidate = thumb_dir.join(file_name);
    if path != candidate {
        return None;
    }
    if candidate.exists() {
        let canon_dir = fs::canonicalize(&thumb_dir).ok()?;
        let canon_file = fs::canonicalize(&candidate).ok()?;
        if canon_file.parent()? != canon_dir.as_path() || !fs::metadata(&canon_file).ok()?.is_file()
        {
            return None;
        }
    }
    Some(candidate)
}

/// Resolve a trusted Windows executable inside `%SystemRoot%\System32` or `%SystemRoot%`.
pub fn system_executable(name: &str) -> Result<PathBuf> {
    if name.is_empty() || name.contains(['\\', '/', ':', '\0']) || name == "." || name == ".." {
        bail!("Invalid system executable name");
    }
    let root = std::env::var_os("SystemRoot").context("SystemRoot is unavailable")?;
    let root_path = PathBuf::from(&root);
    if !root_path.is_dir() {
        bail!("SystemRoot directory is invalid");
    }
    for candidate in [root_path.join("System32").join(name), root_path.join(name)] {
        if let Ok(validated) = validate_local_file(&candidate, None) {
            return Ok(validated);
        }
    }
    bail!("Windows system executable {name} is unavailable")
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Telemetry {
    pub cpu: Option<f64>,
    pub gpu: Option<f64>,
    pub vram_mb: Option<f64>,
    pub ram_mb: Option<f64>,
    pub audio: [f32; 4],
    pub status: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Snapshot {
    pub config: Config,
    pub displays: Vec<Display>,
    pub telemetry: Telemetry,
    pub startup: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Command {
    Status,
    Apply { id: String, display: String },
    Import(Vec<PathBuf>),
    Rename { id: String, title: String },
    Favorite(String),
    Remove(String),
    Pause(bool),
    Next,
    SetVolume(u8),
    SetMuted(bool),
    SetFps(Fps),
    SetScaling(Scaling),
    SetAudio(bool),
    SetAudioGain(f32),
    SetShaderSpeed(f32),
    SetShaderColor([u8; 3]),
    SetStartup(bool),
    SetHotkey(bool),
    SetFullscreenPause(bool),
    SetBatteryPause(bool),
    ClearAssignment(String),
    Exit,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Reply {
    pub snapshot: Snapshot,
    pub message: Option<String>,
    pub error: Option<String>,
}

fn pipe_name() -> Result<String> {
    let name = std::env::var("LUMENWALL_PIPE_NAME").unwrap_or_else(|_| PIPE_NAME.to_string());
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
        || name.contains("..")
    {
        bail!("Invalid LUMENWALL_PIPE_NAME");
    }
    Ok(name)
}

pub fn listen() -> Result<interprocess::local_socket::Listener> {
    Ok(ListenerOptions::new()
        .name(pipe_name()?.to_ns_name::<GenericNamespaced>()?)
        .create_sync()?)
}

pub fn send(command: &Command) -> Result<Reply> {
    let name = pipe_name()?.to_ns_name::<GenericNamespaced>()?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    let stream = loop {
        match Stream::connect(name.clone()) {
            Ok(stream) => break stream,
            Err(error)
                if (error.raw_os_error() == Some(231)
                    || error.kind() == std::io::ErrorKind::WouldBlock)
                    && Instant::now() < deadline =>
            {
                thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error.into()),
        }
    };
    write_message(&stream, command)?;
    read_message(&stream)
}

pub fn read_message<T: DeserializeOwned>(stream: &Stream) -> Result<T> {
    let mut line = Vec::new();
    BufReader::new(stream.take(MAX_MESSAGE)).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        bail!("Incomplete or oversized IPC message");
    }
    Ok(serde_json::from_slice(&line)?)
}

pub fn write_message<T: Serialize>(mut stream: &Stream, message: &T) -> Result<()> {
    let mut data = serde_json::to_vec(message)?;
    if data.len() as u64 >= MAX_MESSAGE {
        bail!("IPC message exceeds the size limit");
    }
    data.push(b'\n');
    stream.write_all(&data)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn safe_id_and_regular_path() {
        assert!(validate_safe_id("wall-123_abc"));
        assert!(!validate_safe_id(""));
        assert!(!validate_safe_id("../evil"));
        assert!(!validate_safe_id("a/b"));
        assert!(!validate_safe_id("a\\b"));
        assert_eq!(
            regular_path(Path::new(r"\\?\C:\Wallpapers\a.mp4")),
            PathBuf::from(r"C:\Wallpapers\a.mp4")
        );
    }

    #[test]
    fn validate_local_file_rejects_device_unc_and_ads() {
        assert!(validate_local_file(Path::new(""), None).is_err());
        assert!(validate_local_file(Path::new(r"\\.\NUL"), None).is_err());
        assert!(validate_local_file(Path::new(r"\\server\share\a.mp4"), None).is_err());
        assert!(validate_local_file(Path::new(r"C:\test.mp4:stream"), None).is_err());

        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        writeln!(tmp, "hello").unwrap();
        let ok = validate_local_file(tmp.path(), Some(1024)).unwrap();
        assert!(ok.is_file());
        assert!(validate_local_file(tmp.path(), Some(1)).is_err());
    }

    #[test]
    fn config_sanitize_clamps_nan_and_drops_bad_items() {
        let mut config = Config {
            volume: 250,
            audio_gain: f32::NAN,
            shader_speed: f32::INFINITY,
            current: "../bad".into(),
            library: vec![
                Wallpaper {
                    id: "../bad".into(),
                    title: "bad".into(),
                    kind: Kind::Wgsl,
                    path: Some(PathBuf::from(r"C:\good.wgsl")),
                    favorite: false,
                    width: 1920,
                    height: 1080,
                    fps: None,
                    thumbnail: None,
                },
                Wallpaper {
                    id: "good-1".into(),
                    title: "  Valid  ".into(),
                    kind: Kind::Wgsl,
                    path: Some(PathBuf::from(r"C:\good.wgsl")),
                    favorite: true,
                    width: 1920,
                    height: 1080,
                    fps: Some(f32::NAN),
                    thumbnail: Some(PathBuf::from(r"C:\Windows\System32\evil.png")),
                },
            ],
            ..Default::default()
        };
        assert!(config.sanitize());
        assert_eq!(config.volume, 100);
        assert_eq!(config.audio_gain, 1.0);
        assert_eq!(config.shader_speed, 1.0);
        assert!(config.current.is_empty());
        assert_eq!(config.library.len(), 1);
        assert_eq!(config.library[0].title, "Valid");
        assert_eq!(config.library[0].fps, None);
        assert_eq!(config.library[0].thumbnail, None);
    }

    #[test]
    fn hlsl_validation_blocks_includes_and_nulls() {
        assert!(
            shaders::validate_hlsl_source("float4 fs_main() : SV_Target { return 0; }").is_ok()
        );
        assert!(shaders::validate_hlsl_source("  #include \"C:/secret.txt\"").is_err());
        assert!(shaders::validate_hlsl_source("float4 x;\0").is_err());
        assert!(shaders::validate_hlsl_source("   ").is_err());
    }
}
