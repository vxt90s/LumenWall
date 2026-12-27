<div align="center">

<img src="logo.png" width="128" alt="LumenWall logo">

# ✨ LumenWall

**Your desktop, alive.** Zero-copy native Windows x64 live wallpaper, desktop tools & widget engine built in pure Rust, Direct3D 11, Direct2D, and Media Foundation.

<p>
  <a href="https://github.com/vxt90s/LumenWall/actions/workflows/ci.yml">
    <img src="https://github.com/vxt90s/LumenWall/actions/workflows/ci.yml/badge.svg" alt="Windows CI">
  </a>
  <img src="https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square&logo=windows" alt="Windows 10/11 x64">
  <img src="https://img.shields.io/badge/Rust-Pure%20Native-DEA584?style=flat-square&logo=rust" alt="Pure Rust">
</p>

<a href="https://github.com/vxt90s/LumenWall/releases/latest">Download Latest Release</a> ·
<a href="https://github.com/vxt90s/LumenWall">GitHub</a>

</div>

---

## 🌟 Highlights

* **Zero-Copy Hardware Video:** Pure Win32 + Direct3D 11 + Media Foundation + Direct2D — zero Electron, WebView2, or Chromium overhead.
* **Adaptive 3-Tier Engine:** Zero-copy DXVA NV12 (`H.264`, `HEVC`, `AV1`, `VP8`, `VP9`) on modern GPUs with automatic fallback and closed-loop CPU/FPS scaling on older hardware.
* **Decoupled Dual-Process Design:** Closing the configuration UI exits it completely (`0 MB` UI memory), leaving only the lightweight headless runtime driving your wallpaper and desktop tools.
* **Desktop Tools & Widgets:** Glass Taskbar styler (`Clear`, `Pill`, `Split`, `Shelf`, `Prism`), Compact Glass Start Menu, Live Taskbar Stats HUD, Liquid-Glass Radial App Wheel (`Ctrl+Alt+Space`), 31 native Direct2D desktop widgets, and smooth GPU crossfade transitions.
* **Static-CRT Portability:** Compiled with `+crt-static` into self-contained Windows x64 binaries requiring no VC++ redistributable downloads or admin rights.

## 📥 Download & Install

1. Open the **[Releases page](https://github.com/vxt90s/LumenWall/releases/latest)** (or download the `ci-package` artifact from **Actions** → **Windows CI**).
2. Run the guided **Setup.exe** installer or extract the portable **windows-x64.zip**.
3. If Windows SmartScreen appears on an unsigned build, click **More info** → **Run anyway**.

## 🔨 Build from Source (Windows x64)

```powershell
git clone https://github.com/vxt90s/LumenWall.git
cd LumenWall

cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

$env:RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release --workspace
```

<div align="center">
  <br>
  Made by <a href="https://github.com/vxt90s">vxt90s</a>
</div>
