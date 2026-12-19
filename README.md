<div align="center">

<img src="assets/brand/lumenwall_logo_512.png" width="128" alt="LumenWall logo">

# ✨ LumenWall

**Your desktop, alive.**&nbsp; Videos and shaders as lightweight live wallpapers — native Rust, Direct3D 12, zero bloat.

<p>
  <a href="https://github.com/vxt90s/LumenWall/actions/workflows/windows-build.yml">
    <img src="https://github.com/vxt90s/LumenWall/actions/workflows/windows-build.yml/badge.svg" alt="Windows build">
  </a>
  <img src="https://img.shields.io/badge/Windows-11%20x64-0078D6?style=flat-square&logo=windows" alt="Windows 11 x64">
  <img src="https://img.shields.io/badge/Rust-2024-DEA584?style=flat-square&logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/License-MIT-green?style=flat-square" alt="MIT License">
</p>

<a href="https://github.com/vxt90s/LumenWall">GitHub</a>
</div>

---

LumenWall plays your own **videos and shaders** as desktop wallpapers. A tiny always-on daemon handles playback and the tray icon; **Studio** is a separate app for your library and settings — closing Studio never stops the wallpaper.

## 🌟 Features

| | |
|:--|:--|
| <img src="assets/icons/play.svg" width="20" alt=""> **Any video** | MP4, WebM and MKV via Windows Media Foundation hardware decoding |
| <img src="assets/icons/shaders.svg" width="20" alt=""> **Live shaders** | WGSL + HLSL (DXC) wallpapers that react to your mouse — position, clicks, on-display state |
| <img src="assets/icons/displays.svg" width="20" alt=""> **Per-display** | A different wallpaper on every monitor, or one spanned across all of them |
| <img src="assets/icons/bolt.svg" width="20" alt=""> **Feather-light** | Display-sized H.264 proxies are built in the background, so a 4K source sips resources instead of chugging |
| <img src="assets/icons/pause.svg" width="20" alt=""> **Never gets in the way** | Keeps playing fullscreen and on battery; pause/resume from tray or Studio in one click |
| <img src="assets/icons/audio.svg" width="20" alt=""> **Audio-reactive** | Shader uniforms fed by a live WASAPI loopback spectrum — auto-reconnects if your output device changes |
| <img src="assets/icons/settings.svg" width="20" alt=""> **Safe by design** | Broken media or shaders can never replace the wallpaper that's playing |
| <img src="assets/icons/check.svg" width="20" alt=""> **Starts with Windows** | Per-user scheduled task at sign-in, no admin rights needed |

Library cards show a **muted live preview on hover** — move away to stop it, click to apply. Three reactive HLSL examples ship in `shaders\examples` after install: `anime_multiverse` (night ocean, chakra orb, fire wisps), `nebula_drift` (parallax deep-space nebula) and `synthwave_grid` (retro sun + perspective grid).

<div align="center">
  <img src="assets/screenshots/studio.png" width="860" alt="LumenWall Studio — live wallpaper library">
</div>

## ⚡ Performance

LumenWall is designed to stay out of the way while you work or game:

* **Two-process design:** Only the background daemon (`lumenwall-daemon.exe`) runs after you close Studio, keeping idle memory and CPU usage minimal.
* **Smart playback:** Renders natively through Direct3D 12 and Windows Media Foundation, with high-bitrate proxy caching built on a low-priority background thread.
* **Automatic sleep:** When paused (manually, on battery saver, or during a fullscreen app/game), the render loop goes to sleep so GPU work drops off.
* **Live telemetry:** Check real-time CPU, GPU, VRAM, and RAM usage directly inside the Studio top bar.

## 📥 Download & Install

Get the latest pre-built Windows installer directly from GitHub Releases—no Rust or developer tools required:

1. Go to the **[LumenWall Releases page](https://github.com/vxt90s/LumenWall/releases/latest)**.
2. Download **`LumenWall-Setup.exe`** (and optionally **`SHA256SUMS.txt`** to verify the download).
3. Double-click `LumenWall-Setup.exe` to install for your Windows user (no administrator rights needed).
4. If Windows SmartScreen appears, click **More info** → **Run anyway**.

To verify the installer integrity in PowerShell:

```powershell
(Get-FileHash .\LumenWall-Setup.exe -Algorithm SHA256).Hash -eq (Get-Content .\SHA256SUMS.txt).Split(' ')[0].ToUpper()
```

## 🚀 Quick Start

1. Launch **LumenWall Studio** from your Start Menu.
2. Click **+ Add Wallpaper** and choose any local video (`.mp4`, `.webm`, `.mkv`) or shader (`.wgsl`, `.hlsl`).
3. Hover over a library card for a muted live preview, and click it to apply it to your desktop.
4. Use the right-hand panel to toggle **Pause/Resume**, adjust **Volume**, pick **FPS**, switch **Scaling** (`Fill`, `Fit`, `Stretch`, `Span`), or target a specific monitor.
5. Close Studio whenever you're done—the background daemon keeps your wallpaper running and sits in your system tray (right-click the tray icon to pause, skip, or exit).

All settings, thumbnails, and cached playback proxies are stored locally in `%APPDATA%\LumenWall`.

## 🖥️ Requirements

* **OS:** Windows 11 x64 or Windows 10 x64 (22H2+)
* **GPU:** Direct3D 12–compatible graphics adapter (required for live shaders)
* **Codecs:** Standard Windows Media Foundation codecs for video playback
* **Runtime:** [Microsoft VC++ x64 Redistributable](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist/) (already present on most Windows PCs)

## 🔨 Build from Source

To compile LumenWall yourself on Windows x64, install **Rust (1.95+)** with the `x86_64-pc-windows-msvc` target, **Visual Studio C++ Build Tools**, and the **Windows SDK**:

```powershell
git clone https://github.com/vxt90s/LumenWall.git
cd LumenWall

rustup target add x86_64-pc-windows-msvc
cargo check --workspace --target x86_64-pc-windows-msvc
cargo test -p lumenwall-shared --target x86_64-pc-windows-msvc
cargo build --workspace --release --target x86_64-pc-windows-msvc
```

Compiled binaries are output to `target\x86_64-pc-windows-msvc\release\`.

To package `dist\LumenWall-Setup.exe`, install **Inno Setup** and **DirectX Shader Compiler (DXC)**, then run:

```powershell
.\installer\build.ps1 -DxcDirectory "C:\path\to\dxc" -InnoCompiler "C:\Program Files (x86)\Inno Setup 7\ISCC.exe"
```

## 🗂️ Project Layout

```text
LumenWall/
├── .github/workflows/   # Automated Windows CI build & installer checks
├── assets/
│   ├── brand/           # App logo, tray icon, and multi-size ICO assets
│   ├── icons/           # Local SVG icons for the Studio interface
│   ├── screenshots/     # README preview screenshots
│   └── shaders/         # Bundled HLSL example shaders & WGSL helpers
├── crates/
│   ├── daemon/          # Background engine, DX12/MF rendering, WASAPI audio & tray
│   ├── studio/          # Separate egui/eframe control panel & live previews
│   └── shared/          # Config persistence, display info & named-pipe IPC
├── installer/           # Inno Setup script & PowerShell packaging scripts
└── tools/dxc/           # DirectX Shader Compiler notices & licenses
```

## 🤝 Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Short version: keep playback + tray in the daemon, Studio separate, validate media before it can replace the active wallpaper, and don't claim resource numbers without measuring through the shipped executables.

## 📄 License

MIT — see [LICENSE](LICENSE). Third-party libraries and the bundled DXC compiler keep their own licenses: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

<div align="center">
  <br>
  Made by <a href="https://github.com/vxt90s">vxt90s</a>
</div>
