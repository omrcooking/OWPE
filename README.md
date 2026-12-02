# OWPE — Open Wallpaper Engine

A lightweight, native Windows live wallpaper engine written in Rust, powered by [`siftx12`](https://github.com/omrcooking/siftx12) (DirectX 12) with zero Chromium/WebView2 runtime overhead.

## Features

- **Native DirectX 12 Desktop Rendering (`siftx12`):** Renders directly into Windows' `WorkerW` desktop layer behind desktop icons using triple-buffered `DXGI_SWAP_EFFECT_FLIP_DISCARD` swap chains and VSync.
- **6 Built-in Procedural HLSL Shaders:** *Topographic Field 04*, *Architectural Sun Study*, *Braun CRT Oscilloscope*, *Rain on Drafting Glass*, *Celestial Vernier Orrery*, and *Swiss Vector Field* — with live speed, density, color palette, and FPS cap controls.
- **Local Image & Video Wallpapers:** Supports PNG, JPG, WebP, GIF, BMP, and local video files (`.mp4`, `.webm`, `.mov`, `.mkv` via FFmpeg pipe to DX12 SRV) with Cover / Contain / Stretch scaling.
- **Multi-Monitor & Span Support:** Proportional physical monitor layout stage, per-monitor wallpaper assignment, or single canvas spanned across all displays.
- **System Tray & Auto-Pause:** Minimizes cleanly to the Windows system tray with 0% UI CPU usage, automatically pauses GPU rendering during fullscreen games/videos, and supports launching minimized with Windows.

## Build

Requires Windows 10/11 and Rust (MSVC toolchain).

```powershell
cargo build --release
.\target\release\owpe.exe
```

> Note: On the `native-dx12` branch, `Cargo.toml` references local `../siftx12` (`0.2.1`). You can also switch it to `siftx12 = "0.2"` from crates.io.

## Branches

- `native-dx12` — Native DirectX 12 (`siftx12`) + native Rust UI (zero WebView2).
- `main` — Initial WebView2 prototype.

## License

Licensed under the [MIT License](LICENSE).
