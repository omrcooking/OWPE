<p align="center">
  <img src="assets/owpe.png" width="96" alt="OWPE Icon" />
  &nbsp;&nbsp;&nbsp;
  <img src="assets/owpe-studio.png" width="96" alt="OWPE Studio Icon" />
</p>

# OWPE — Open Wallpaper Engine

Native Windows live wallpaper engine and standalone 3D scene studio written in Rust. Zero WebView2, zero Electron — renders directly onto the Windows `WorkerW` desktop layer across **DirectX 12**, **Vulkan**, **DirectX 11**, and **OpenGL**.

## Highlights

- **4 Native GPU Backends** (all powered by the zero/minimal-dependency `sift*` family, selectable live from Settings):
  - **DirectX 12 (Default)** powered by [`siftx12`](https://crates.io/crates/siftx12)
  - **Vulkan (High Performance)** powered by [`siftvulkan`](https://crates.io/crates/siftvulkan) with pure-Rust SPIR-V compilation via `naga`
  - **DirectX 11** powered by [`siftx11`](https://crates.io/crates/siftx11)
  - **OpenGL 3.3 Core** powered by [`siftgl`](https://crates.io/crates/siftgl)
- **OWSL (`owpe-sl`) Cross-API Shader Language**: Write one `.owsl` shader and compile it automatically to HLSL SM 5.0 (DX12/DX11), GLSL 330 (OpenGL), and Vulkan GLSL 450 / SPIR-V (Vulkan).
- **Hardware 3D Wallpapers & Standalone OWPE Studio (`owpe-studio.exe`)**:
  - Compose multi-object 3D scenes with parametric primitives or import **Wavefront `.obj`** and **glTF / `.glb`** models.
  - Customize per-object base color, stage background color, rim light color, spin speed, float bob, and audio reactivity.
  - Export directly to ready-to-run **`.owpe`** packages (`Content.toml` + `Content/scene.obj` + `Content/scene.json` + `Content/owpe_3d.dll`).
- **WASAPI Audio Reactive**: Lightweight background Windows audio loopback listener drives real-time bass/level response in 3D scenes (toggleable in Settings).
- **Sandboxed `.owpe` Addon System & Rust SDK (`owpe-sdk`)**:
  - Disabled by default with explicit security consent, ZIP-slip / ZIP-bomb protection, sandboxed Rhai scripting, and native `.dll` 2D/3D plugin ABI.
- **Desktop Ergonomics**: Multi-monitor targeting & span mode, fullscreen auto-pause (without pausing on empty desktop), system tray with near-zero idle CPU when hidden, and Windows startup toggle.

## Workspace Layout

| Path | Description |
| --- | --- |
| `crates/owpe/` | Main `owpe.exe` engine & Studio UI (DX12, Vulkan, DX11, OpenGL, WASAPI audio, OSAVM) |
| `crates/owpe-studio/` | Standalone `owpe-studio.exe` 3D scene authoring & `.owpe` exporter |
| `crates/owpe-sl/` | OWSL cross-API shader compiler (HLSL SM 5.0, GLSL 330, GLSL 450 + SPIR-V) |
| `crates/owpe-sdk/` | Public Rust SDK for authoring native 2D & GPU 3D `.dll` addons |
| `crates/owpe-3d/` | Official OWPE 3D GPU addon (`owpe_3d.dll` -> `examples/owpe_3d.owpe`) |
| `crates/owpe-installer/` | Native Windows Setup & Uninstaller (`owpe-setup.exe`) |
| `assets/` | Vector SVG, PNG, and multi-size Windows ICO icons for OWPE & OWPE Studio |
| `scripts/package-release.ps1` | Builds portable ZIP + self-contained `OWPE-Setup-v0.1.0-win64.exe` |

## Building

```powershell
cargo build --workspace --release
```

Outputs:
- `target\release\owpe.exe` — Main live wallpaper engine
- `target\release\owpe-studio.exe` — Standalone 3D wallpaper studio
- `target\release\owpe_3d.dll` — Official 3D GPU addon runtime

To bundle a portable Windows release ZIP:

```powershell
.\scripts\package-release.ps1
```

## License

MIT — see [LICENSE](LICENSE).
