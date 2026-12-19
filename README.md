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

## ⚡ Performance (measured on real hardware)

Windows 11 · RTX 3050 · 1920×1080 · 4K/30 FPS source played through its cached 1080p proxy:

| Metric | Result |
|:--|:--|
| Playback | **29.6 FPS** average (30 FPS source) |
| Daemon CPU | **~0.4 %** (normalized across 12 logical processors) |
| RAM working set | **~85 MiB** average, ~101 MiB peak |
| Dedicated VRAM | **~91 MiB** |
| Paused CPU | **~0.1 %** — the render loop fully sleeps |

Older reference (GTX 1660 SUPER): 4K direct peaked at 312 MiB VRAM; through the proxy it dropped to ~91–103 MiB. Verification covers one Windows PC so far — treat these as real measurements on that machine, not universal guarantees.

## 📥 Download & install

Grab the finished installer:

```
dist\LumenWall-Setup.exe
```

Per-user install (no admin), Start-menu shortcut, automatic start at sign-in, clean uninstall. Idhar se seedha chalao — **Install** → Studio khulta hai → apna video import karo → wallpaper set ho gaya. 🎉

## 🚀 Quick start

1. Run `LumenWall-Setup.exe` (or start `lumenwall-studio.exe` from a release folder).
2. Click **＋ Import** and pick videos or shaders from your disk.
3. Hover a card for a live preview, click it to apply.
4. Close Studio whenever — the daemon keeps playing. Stop it anytime from the tray icon (**Exit**).

Settings, library and thumbnails live in `%APPDATA%\LumenWall`. Oversized videos are converted to a display-sized proxy in the background at Windows background priority; playback switches only after the proxy passes a first-frame decode check, and the original file is never touched.

## 🖥️ Requirements

- **Windows 11 x64** (Windows 10 22H2 intended, not yet verified)
- Direct3D 12-capable GPU for shaders
- Media Foundation codecs for video (support varies with installed codecs)
- [Microsoft VC++ x64 runtime](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist/) on a clean Windows install

Windows ARM64, macOS and Linux are not supported.

## 🔨 Build from source

Needs Rust 1.95+, Visual Studio C++ Build Tools and a Windows SDK. In an x64 Developer PowerShell:

```powershell
rustup target add x86_64-pc-windows-msvc
cargo fmt --all -- --check
cargo check --workspace --locked --target x86_64-pc-windows-msvc
cargo build --workspace --release --locked --target x86_64-pc-windows-msvc
```

Executables land in `target\x86_64-pc-windows-msvc\release`. The logo, tray icon and multi-size app icon are generated reproducibly from `assets\brand\lumen_mark.svg` during the build.

### Build the installer

Install [Inno Setup 7](https://jrsoftware.org/inno-setup/downloads), download the Windows archive from the [DXC v1.10.2611 release](https://github.com/microsoft/DirectXShaderCompiler/releases/tag/v1.10.2611), put `dxc.exe`, `dxcompiler.dll` and the license files in one folder, then:

```powershell
.\installer\build.ps1 -DxcDirectory "C:\path\to\dxc" -InnoCompiler "C:\Program Files (x86)\Inno Setup 7\ISCC.exe"
```

Output: **`dist\LumenWall-Setup.exe`**. (Inno Setup has separate commercial-use terms — check before commercial builds. The LumenWall source stays MIT.)

## 🗂️ Project layout

```
crates/
  daemon/   wallpaper engine, tray, Media Foundation playback, shaders, audio
  studio/   library & settings UI (separate process, talks over named pipe)
  shared/   config, display helpers, IPC protocol
assets/     brand artwork + UI icons (all local, reproducible)
installer/  per-user Windows setup (Inno Setup)
```

Closing Studio leaves the daemon alive; all mutations go through the shared named-pipe protocol.

## 🤝 Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Short version: keep playback + tray in the daemon, Studio separate, validate media before it can replace the active wallpaper, and don't claim resource numbers without measuring through the shipped executables.

## 📄 License

MIT — see [LICENSE](LICENSE). Third-party libraries and the bundled DXC compiler keep their own licenses: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

<div align="center">
  <br>
  Made by <a href="https://github.com/vxt90s">vxt90s</a>
</div>
