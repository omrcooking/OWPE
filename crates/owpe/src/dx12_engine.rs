use std::collections::HashMap;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use siftx12::{
    compile_hlsl, BlendMode, Buffer, BufferDesc, ClearColor, CommandListType, CullMode,
    DescriptorHeapType, Device, DxgiFactory, FeatureLevel, GraphicsPipelineDesc, HeapType,
    IndexFormat, InputElementDesc, PipelineState, PixelFormat, PrimitiveTopology, ResourceState,
    RootSignatureBuilder, ScissorRect, ShaderStage, ShaderVisibility, SwapChain, SwapChainDesc,
    Texture2DDesc, Viewport,
};

use crate::clock_overlay::ClockRasterizer;
use crate::config::{GraphicsApi, WallpaperItem, WallpaperKind, WallpaperParams};
use crate::dx11_engine;
use crate::gl_engine;
use crate::osavm::{AddonPermissions, NativeDllAddon, OwpeSecureVm};
use crate::vulkan_engine;
use crate::win32;
use owpe_sdk::{OwpeFrameContext, OwpeVertex3D};

pub(crate) const HLSL_SOURCE: &str = include_str!("shaders.hlsl");
pub(crate) const HLSL_3D_SOURCE: &str = include_str!("shader_3d.hlsl");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Scene3DCb {
    pub(crate) mvp: [[f32; 4]; 4],
    pub(crate) model: [[f32; 4]; 4],
    pub(crate) cam_pos: [f32; 4],
    pub(crate) base_col: [f32; 4],
    pub(crate) rim_col: [f32; 4],
    pub(crate) bg_col: [f32; 4],
    pub(crate) pad0: [f32; 4],
    pub(crate) pad1: [f32; 4],
}

pub(crate) fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = a[r][0] * b[0][c]
                + a[r][1] * b[1][c]
                + a[r][2] * b[2][c]
                + a[r][3] * b[3][c];
        }
    }
    out
}

pub(crate) fn mat4_transpose(m: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = m[c][r];
        }
    }
    out
}

pub(crate) fn mat4_rot_y(a: f32) -> [[f32; 4]; 4] {
    let (s, c) = a.sin_cos();
    [
        [c, 0.0, s, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [-s, 0.0, c, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

pub(crate) fn mat4_rot_x(a: f32) -> [[f32; 4]; 4] {
    let (s, c) = a.sin_cos();
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, c, -s, 0.0],
        [0.0, s, c, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

pub(crate) fn mat4_perspective_rh(fov_y: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fov_y * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect.max(0.1), 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, near * far * nf],
        [0.0, 0.0, -1.0, 0.0],
    ]
}

pub(crate) fn mat4_look_at_rh(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let norm = |a: [f32; 3]| {
        let l = dot(a, a).sqrt().max(1e-6);
        [a[0] / l, a[1] / l, a[2] / l]
    };

    let f = norm(sub(target, eye));
    let s = norm(cross(f, up));
    let u = cross(s, f);

    [
        [s[0], s[1], s[2], -dot(s, eye)],
        [u[0], u[1], u[2], -dot(u, eye)],
        [-f[0], -f[1], -f[2], dot(f, eye)],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

#[derive(Debug, Clone, serde::Deserialize)]
pub(crate) struct SceneStyle {
    pub bg_color: [f32; 3],
    pub base_color: [f32; 3],
    pub rim_color: [f32; 3],
    #[allow(dead_code)]
    #[serde(default = "default_rim")]
    pub rim_strength: f32,
    #[serde(default = "default_spin")]
    pub spin_speed: f32,
    #[serde(default)]
    pub bob_amp: f32,
    #[serde(default = "default_true_b")]
    pub audio_react: bool,
    #[serde(default)]
    pub clock: crate::clock_overlay::ClockOverlayConfig,
}

fn default_rim() -> f32 {
    0.45
}
fn default_spin() -> f32 {
    1.0
}
fn default_true_b() -> bool {
    true
}

pub(crate) fn load_scene_style(asset_path: &str) -> Option<SceneStyle> {
    if asset_path.is_empty() {
        return None;
    }
    let style_path = std::path::Path::new(asset_path).with_file_name("scene.json");
    let raw = std::fs::read_to_string(style_path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub(crate) fn resolve_3d_scene_colors(
    palette_idx: u32,
    asset_path: &str,
) -> ([f32; 3], [f32; 3], [f32; 3], f32, f32, bool) {
    if let Some(st) = load_scene_style(asset_path) {
        return (
            st.bg_color,
            st.base_color,
            st.rim_color,
            st.spin_speed,
            st.bob_amp,
            st.audio_react,
        );
    }
    let (bg, base, rim) = palette_3d_colors(palette_idx);
    (bg, base, rim, 1.0, 0.0, true)
}

pub(crate) fn palette_3d_colors(idx: u32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    match idx {
        1 => (
            [0.949, 0.937, 0.910], // paper bg
            [0.24, 0.23, 0.21],    // base surface
            [0.851, 0.263, 0.149], // vermilion rim
        ),
        2 => (
            [0.078, 0.098, 0.122], // slate
            [0.58, 0.65, 0.72],
            [0.878, 0.478, 0.247],
        ),
        3 => (
            [0.071, 0.067, 0.055], // amber
            [0.76, 0.59, 0.30],
            [0.910, 0.416, 0.173],
        ),
        4 => (
            [0.082, 0.102, 0.086], // moss
            [0.60, 0.67, 0.59],
            [0.788, 0.416, 0.231],
        ),
        _ => (
            [0.086, 0.086, 0.078], // charcoal
            [0.74, 0.72, 0.68],
            [0.851, 0.263, 0.149],
        ),
    }
}

pub(crate) fn as_byte_slice<T>(val: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((val as *const T).cast::<u8>(), std::mem::size_of::<T>()) }
}

pub(crate) const ADDON_HLSL_PRELUDE: &str = r#"
cbuffer FrameParams : register(b0) {
    float u_time;
    float u_width;
    float u_height;
    float u_speed;
    float u_density;
    uint  u_palette;
    uint  u_shader;
    uint  u_media_w;
    uint  u_media_h;
    uint  u_fit;
    float u_addon0;
    float u_addon1;
    float u_addon2;
    float u_addon3;
    uint  u_pad0;
    uint  u_pad1;
};
struct VSOut {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};
"#;

#[derive(Debug, Clone)]
pub struct AddonRuntimeSpec {
    pub shader_path: Option<PathBuf>,
    pub script_path: Option<PathBuf>,
    pub dll_path: Option<PathBuf>,
    pub permissions: AddonPermissions,
}

#[derive(Debug, Clone)]
pub(crate) enum WorkerMsg {
    Update {
        item: WallpaperItem,
        params: WallpaperParams,
        fps: u32,
        addon: Option<AddonRuntimeSpec>,
    },
    SetPaused(bool),
    Stop,
}

struct WorkerHandle {
    api: GraphicsApi,
    tx: Sender<WorkerMsg>,
    join: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    fn stop(mut self) {
        let _ = self.tx.send(WorkerMsg::Stop);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

pub struct Dx12Engine {
    workers: HashMap<String, WorkerHandle>,
}

impl Dx12Engine {
    pub fn new() -> Self {
        Self {
            workers: HashMap::new(),
        }
    }

    pub fn active_count(&self) -> usize {
        self.workers.len()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        target: &str,
        rect: (i32, i32, i32, i32),
        item: WallpaperItem,
        params: WallpaperParams,
        paused: bool,
        fps: u32,
        addon: Option<AddonRuntimeSpec>,
        api: GraphicsApi,
    ) -> Result<(), String> {
        if target == "span" {
            let to_remove: Vec<String> = self
                .workers
                .keys()
                .filter(|k| k.as_str() != "span")
                .cloned()
                .collect();
            for k in to_remove {
                if let Some(w) = self.workers.remove(&k) {
                    w.stop();
                }
            }
        } else if let Some(w) = self.workers.remove("span") {
            w.stop();
        }

        // If backend Graphics API changed, stop old worker and recreate on new API
        if let Some(existing) = self.workers.get(target) {
            if existing.api == api {
                let _ = existing.tx.send(WorkerMsg::Update {
                    item,
                    params,
                    fps,
                    addon,
                });
                let _ = existing.tx.send(WorkerMsg::SetPaused(paused));
                return Ok(());
            }
            if let Some(old) = self.workers.remove(target) {
                old.stop();
            }
        }

        let (tx, rx) = mpsc::channel();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), String>>();
        let (x, y, width, height) = rect;

        let join = thread::Builder::new()
            .name(format!("owpe-gpu-{target}"))
            .spawn(move || match api {
                GraphicsApi::Dx11 => dx11_engine::run_dx11_worker(
                    x, y, width, height, item, params, paused, fps, addon, rx, init_tx,
                ),
                GraphicsApi::OpenGl => gl_engine::run_gl_worker(
                    x, y, width, height, item, params, paused, fps, addon, rx, init_tx,
                ),
                GraphicsApi::Dx12 => run_dx12_worker(
                    x, y, width, height, item, params, paused, fps, addon, rx, init_tx,
                ),
                GraphicsApi::Vulkan => vulkan_engine::run_vulkan_worker(
                    x, y, width, height, item, params, paused, fps, addon, rx, init_tx,
                ),
            })
            .map_err(|e| format!("Failed to spawn GPU render thread: {e}"))?;

        match init_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => {
                self.workers.insert(
                    target.to_string(),
                    WorkerHandle {
                        api,
                        tx,
                        join: Some(join),
                    },
                );
                Ok(())
            }
            Ok(Err(err)) => {
                let _ = join.join();
                Err(err)
            }
            Err(_) => Err("Timed out initializing GPU wallpaper host.".into()),
        }
    }

    pub fn update_params(
        &self,
        target: &str,
        item: WallpaperItem,
        params: WallpaperParams,
        fps: u32,
        addon: Option<AddonRuntimeSpec>,
    ) {
        if let Some(w) = self.workers.get(target) {
            let _ = w.tx.send(WorkerMsg::Update {
                item,
                params,
                fps,
                addon,
            });
        }
    }

    pub fn set_all_paused(&self, paused: bool) {
        for w in self.workers.values() {
            let _ = w.tx.send(WorkerMsg::SetPaused(paused));
        }
    }

    pub fn stop_target(&mut self, target: &str) {
        if let Some(w) = self.workers.remove(target) {
            w.stop();
        }
        if self.workers.is_empty() {
            win32::refresh_desktop_wallpaper();
        }
    }

    pub fn stop_all(&mut self) {
        for (_, w) in self.workers.drain() {
            w.stop();
        }
        win32::refresh_desktop_wallpaper();
    }
}

impl Drop for Dx12Engine {
    fn drop(&mut self) {
        self.stop_all();
    }
}

pub(crate) fn shader_index(key: &str) -> u32 {
    match key {
        "sun-study" => 1,
        "oscilloscope" => 2,
        "rain-glass" => 3,
        "orrery" => 4,
        "kinetic-grid" => 5,
        _ => 0,
    }
}

pub(crate) struct VideoPipe {
    child: Child,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) frame_buf: Vec<u8>,
}

impl VideoPipe {
    pub(crate) fn spawn(path: &str, max_w: u32, max_h: u32, fps: u32) -> Result<Self, String> {
        // Keep video decode resolution crisp and memory-light (capped at 1280x720)
        let w = max_w.min(1280) & !1;
        let h = max_h.min(720) & !1;
        let scale = format!("scale={w}:{h}:force_original_aspect_ratio=decrease,pad=ceil(iw/2)*2:ceil(ih/2)*2");
        let _ = scale;
        let vf = format!("fps={},scale={w}:{h}", fps.clamp(15, 60));

        let child = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "quiet",
                "-stream_loop",
                "-1",
                "-re",
                "-i",
                path,
                "-vf",
                &vf,
                "-an",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Failed to start ffmpeg for video playback: {e}"))?;

        let frame_bytes = (w as usize) * (h as usize) * 4;
        Ok(Self {
            child,
            width: w,
            height: h,
            frame_buf: vec![0u8; frame_bytes],
        })
    }

    pub(crate) fn read_next_frame(&mut self) -> bool {
        if let Some(stdout) = self.child.stdout.as_mut() {
            stdout.read_exact(&mut self.frame_buf).is_ok()
        } else {
            false
        }
    }
}

impl Drop for VideoPipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_dx12_worker(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    mut item: WallpaperItem,
    mut params: WallpaperParams,
    mut paused: bool,
    mut fps: u32,
    mut addon_spec: Option<AddonRuntimeSpec>,
    rx: Receiver<WorkerMsg>,
    init_tx: Sender<Result<(), String>>,
) {
    let w_u32 = width.max(1) as u32;
    let h_u32 = height.max(1) as u32;

    let hwnd = match win32::create_worker_host_window(x, y, width, height) {
        Ok(h) => h,
        Err(e) => {
            let _ = init_tx.send(Err(e));
            return;
        }
    };

    let init_result = (|| -> siftx12::Result<_> {
        let factory = DxgiFactory::new(false)?;
        let adapter = factory.best_hardware_or_warp_adapter()?;
        let device = Device::new(&adapter, FeatureLevel::D3D12_0)?;
        let queue = device.create_command_queue(CommandListType::Direct)?;
        let allocator = device.create_command_allocator(CommandListType::Direct)?;
        let cmd_list = device.create_command_list(CommandListType::Direct, &allocator)?;
        let fence = device.create_fence(0)?;

        let sc_desc = SwapChainDesc::new(w_u32, h_u32, 3)?;
        // SAFETY: `hwnd` is a live Win32 window created on this thread and destroyed only after
        // `swap_chain` is dropped at the end of `run_dx12_worker`.
        let swap_chain = unsafe { SwapChain::new_for_hwnd(&factory, &queue, hwnd, &sc_desc)? };

        let rtv_heap = device.create_descriptor_heap(DescriptorHeapType::Rtv, 3, false)?;
        let back_buffers = [
            swap_chain.back_buffer(0)?,
            swap_chain.back_buffer(1)?,
            swap_chain.back_buffer(2)?,
        ];
        device.create_render_target_view_raw(&back_buffers[0], rtv_heap.cpu_handle(0)?)?;
        device.create_render_target_view_raw(&back_buffers[1], rtv_heap.cpu_handle(1)?)?;
        device.create_render_target_view_raw(&back_buffers[2], rtv_heap.cpu_handle(2)?)?;

        let vs = compile_hlsl(HLSL_SOURCE, "vs_main", ShaderStage::Vertex, false)?;
        let ps_shader = compile_hlsl(HLSL_SOURCE, "ps_shader", ShaderStage::Pixel, false)?;
        let ps_media = compile_hlsl(HLSL_SOURCE, "ps_media", ShaderStage::Pixel, false)?;

        let mut rs_builder = RootSignatureBuilder::new();
        rs_builder.add_constants_32bit(0, 0, 16, ShaderVisibility::Pixel)?;
        rs_builder.add_srv(0, 0, ShaderVisibility::Pixel)?;
        let root_sig = rs_builder.build(&device)?;

        let shader_pso_desc =
            GraphicsPipelineDesc::new(&root_sig, &vs, &[PixelFormat::R8G8B8A8Unorm])?
                .with_pixel_shader(&ps_shader)
                .with_cull_mode(CullMode::None)
                .with_topology_type(PrimitiveTopology::TriangleList);
        let shader_pso = device.create_graphics_pipeline(&shader_pso_desc)?;

        let media_pso_desc =
            GraphicsPipelineDesc::new(&root_sig, &vs, &[PixelFormat::R8G8B8A8Unorm])?
                .with_pixel_shader(&ps_media)
                .with_cull_mode(CullMode::None)
                .with_topology_type(PrimitiveTopology::TriangleList);
        let media_pso = device.create_graphics_pipeline(&media_pso_desc)?;

        let clock_pso_desc =
            GraphicsPipelineDesc::new(&root_sig, &vs, &[PixelFormat::R8G8B8A8Unorm])?
                .with_pixel_shader(&ps_media)
                .with_cull_mode(CullMode::None)
                .with_topology_type(PrimitiveTopology::TriangleList)
                .with_blend_mode(BlendMode::AlphaBlend);
        let clock_pso = device.create_graphics_pipeline(&clock_pso_desc)?;

        // Dummy 64-byte upload buffer for shader mode so root SRV is always valid
        let dummy_srv = device.create_buffer(&BufferDesc::new(64, HeapType::Upload)?)?;

        // Hardware DirectX 12 3D pipeline (D32Float depth buffer + Vertex/Index Buffers)
        let depth_desc =
            Texture2DDesc::new(w_u32, h_u32, PixelFormat::D32Float)?.with_depth_stencil(Some(1.0))?;
        let depth_tex = device.create_texture_2d(&depth_desc)?;
        let dsv_heap = device.create_descriptor_heap(DescriptorHeapType::Dsv, 1, false)?;
        device.create_depth_stencil_view(&depth_tex, dsv_heap.cpu_handle(0)?)?;

        let vs_3d = compile_hlsl(HLSL_3D_SOURCE, "vs_3d", ShaderStage::Vertex, false)?;
        let ps_3d = compile_hlsl(HLSL_3D_SOURCE, "ps_3d", ShaderStage::Pixel, false)?;
        let mut rs3d_builder = RootSignatureBuilder::new();
        rs3d_builder.allow_input_assembler();
        rs3d_builder.add_cbv(0, 0, ShaderVisibility::All)?;
        let root_sig_3d = rs3d_builder.build(&device)?;

        let layout_3d = vec![
            InputElementDesc::new("POSITION", 0, PixelFormat::R32G32B32Float, 0, 0)?,
            InputElementDesc::new("NORMAL", 0, PixelFormat::R32G32B32Float, 0, 12)?,
        ];
        let pso_3d_desc = GraphicsPipelineDesc::new(&root_sig_3d, &vs_3d, &[PixelFormat::R8G8B8A8Unorm])?
            .with_pixel_shader(&ps_3d)
            .with_input_layout(layout_3d)
            .with_depth_format(PixelFormat::D32Float)?
            .with_cull_mode(CullMode::None)
            .with_topology_type(PrimitiveTopology::TriangleList);
        let pso_3d = device.create_graphics_pipeline(&pso_3d_desc)?;

        let cb_mesh = device.create_buffer(&BufferDesc::new(256, HeapType::Upload)?)?;
        let cb_floor = device.create_buffer(&BufferDesc::new(256, HeapType::Upload)?)?;

        let floor_verts: [OwpeVertex3D; 4] = [
            OwpeVertex3D { pos: [-7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [ 7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [ 7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [-7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
        ];
        let floor_indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
        let mut floor_vb = device.create_buffer(&BufferDesc::new(
            std::mem::size_of_val(&floor_verts) as u64,
            HeapType::Upload,
        )?)?;
        floor_vb.write_bytes(0, as_byte_slice(&floor_verts))?;
        let mut floor_ib = device.create_buffer(&BufferDesc::new(
            std::mem::size_of_val(&floor_indices) as u64,
            HeapType::Upload,
        )?)?;
        floor_ib.write_bytes(0, as_byte_slice(&floor_indices))?;

        Ok((
            device,
            queue,
            allocator,
            cmd_list,
            fence,
            swap_chain,
            rtv_heap,
            back_buffers,
            vs,
            root_sig,
            shader_pso,
            media_pso,
            clock_pso,
            dummy_srv,
            depth_tex,
            dsv_heap,
            root_sig_3d,
            pso_3d,
            cb_mesh,
            cb_floor,
            floor_vb,
            floor_ib,
        ))
    })();

    let (
        device,
        queue,
        mut allocator,
        mut cmd_list,
        mut fence,
        swap_chain,
        rtv_heap,
        back_buffers,
        vs_bytecode,
        root_sig,
        shader_pso,
        media_pso,
        clock_pso,
        dummy_srv,
        _depth_tex,
        dsv_heap,
        root_sig_3d,
        pso_3d,
        mut cb_mesh,
        mut cb_floor,
        floor_vb,
        floor_ib,
    ) = match init_result {
        Ok(v) => {
            let _ = init_tx.send(Ok(()));
            v
        }
        Err(e) => {
            win32::destroy_worker_host_window(hwnd);
            let _ = init_tx.send(Err(format!("siftx12 DX12 init failed: {e}")));
            return;
        }
    };

    let mut media_buffer: Option<Buffer> = None;
    let mut media_dims: (u32, u32) = (0, 0);
    let mut video_pipe: Option<VideoPipe> = None;
    let mut addon_pso: Option<PipelineState> = None;
    let mut addon_vm: Option<OwpeSecureVm> = None;
    let mut addon_dll: Option<NativeDllAddon> = None;
    let mut dll_rgba_buf: Vec<u8> = Vec::new();
    let mut gpu_vb: Option<Buffer> = None;
    let mut gpu_ib: Option<Buffer> = None;
    let mut gpu_index_count: u32 = 0;
    let mut gpu_mesh_rev: u64 = 0;
    let mut smooth_mx: f32 = 0.5;
    let mut smooth_my: f32 = 0.5;
    let mut addon_uniforms: [f32; 4] = [0.0; 4];
    let mut loaded_source = String::new();
    let mut sim_time: f32 = 0.0;
    let mut last_tick = Instant::now();
    let mut needs_static_redraw = true;
    let mut clock_raster = ClockRasterizer::new(w_u32, h_u32);
    let mut clock_buffer: Option<Buffer> = None;

    let viewport = Viewport::new(0.0, 0.0, w_u32 as f32, h_u32 as f32, 0.0, 1.0).ok();
    let scissor = ScissorRect::new(0, 0, w_u32 as i32, h_u32 as i32).ok();
    let clear = ClearColor::new(0.086, 0.086, 0.078, 1.0).ok();

    loop {
        win32::pump_thread_messages();

        // Drain incoming commands
        let mut should_stop = false;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                WorkerMsg::Update {
                    item: next_item,
                    params: next_params,
                    fps: next_fps,
                    addon: next_addon,
                } => {
                    item = next_item;
                    params = next_params;
                    fps = next_fps.clamp(15, 60);
                    addon_spec = next_addon;
                    needs_static_redraw = true;
                }
                WorkerMsg::SetPaused(p) => {
                    paused = p;
                    last_tick = Instant::now();
                }
                WorkerMsg::Stop => {
                    should_stop = true;
                }
            }
        }
        if should_stop {
            break;
        }

        // Load or switch media / addon resource when source changes
        if loaded_source != item.source {
            loaded_source = item.source.clone();
            video_pipe = None;
            media_buffer = None;
            media_dims = (0, 0);
            addon_pso = None;
            addon_vm = None;
            addon_dll = None;
            dll_rgba_buf.clear();
            gpu_vb = None;
            gpu_ib = None;
            gpu_index_count = 0;
            gpu_mesh_rev = 0;
            addon_uniforms = [0.0; 4];
            needs_static_redraw = true;

            match item.kind {
                WallpaperKind::Image => {
                    if let Ok(img) = image::open(&item.source) {
                        let rgba = img.to_rgba8();
                        let (iw, ih) = rgba.dimensions();
                        let raw = rgba.into_raw();
                        if let Ok(desc) = BufferDesc::new(raw.len() as u64, HeapType::Upload) {
                            if let Ok(mut buf) = device.create_buffer(&desc) {
                                if buf.write_bytes(0, &raw).is_ok() {
                                    media_buffer = Some(buf);
                                    media_dims = (iw, ih);
                                }
                            }
                        }
                    }
                }
                WallpaperKind::Video => {
                    if let Ok(pipe) = VideoPipe::spawn(&item.source, w_u32, h_u32, fps) {
                        let size = pipe.frame_buf.len() as u64;
                        if let Ok(desc) = BufferDesc::new(size, HeapType::Upload) {
                            if let Ok(buf) = device.create_buffer(&desc) {
                                media_dims = (pipe.width, pipe.height);
                                media_buffer = Some(buf);
                                video_pipe = Some(pipe);
                            }
                        }
                    }
                }
                WallpaperKind::Addon => {
                    if let Some(spec) = addon_spec.as_ref() {
                        if let Some(dll_path) = spec.dll_path.as_deref() {
                            if let Ok(dll) = NativeDllAddon::load(dll_path) {
                                if dll.is_gpu_3d() {
                                    addon_dll = Some(dll);
                                } else {
                                    // Software RGBA DLL fallback
                                    let aspect = (w_u32 as f32 / h_u32.max(1) as f32).clamp(0.5, 3.0);
                                    let dw = ((720.0 * aspect).round() as u32).clamp(480, 1600) & !1;
                                    let dh = 720u32;
                                    let byte_len = (dw as usize) * (dh as usize) * 4;
                                    if let Ok(desc) = BufferDesc::new(byte_len as u64, HeapType::Upload) {
                                        if let Ok(buf) = device.create_buffer(&desc) {
                                            dll_rgba_buf = vec![0u8; byte_len];
                                            media_dims = (dw, dh);
                                            media_buffer = Some(buf);
                                            addon_dll = Some(dll);
                                        }
                                    }
                                }
                            }
                        }
                        if addon_dll.is_none() {
                            if let Some(script_path) = spec.script_path.as_deref() {
                                if let Ok(vm) = OwpeSecureVm::load_from_file(script_path, &spec.permissions) {
                                    addon_vm = Some(vm);
                                }
                            }
                            if let Some(shader_path) = spec.shader_path.as_deref() {
                                if let Ok(raw_shader) = std::fs::read_to_string(shader_path) {
                                    let user_hlsl = if shader_path
                                        .extension()
                                        .and_then(|e| e.to_str())
                                        .map(|e| e.eq_ignore_ascii_case("owsl"))
                                        .unwrap_or(false)
                                    {
                                        owpe_sl::compile_owsl(&raw_shader)
                                            .map(|c| c.hlsl)
                                            .unwrap_or_default()
                                    } else {
                                        raw_shader
                                    };
                                    if !user_hlsl.is_empty() {
                                        let full_hlsl = format!("{ADDON_HLSL_PRELUDE}\n{user_hlsl}");
                                        if let Ok(ps) = compile_hlsl(&full_hlsl, "ps_addon", ShaderStage::Pixel, false) {
                                            if let Ok(desc) = GraphicsPipelineDesc::new(
                                                &root_sig,
                                                &vs_bytecode,
                                                &[PixelFormat::R8G8B8A8Unorm],
                                            ) {
                                                let desc = desc
                                                    .with_pixel_shader(&ps)
                                                    .with_cull_mode(CullMode::None)
                                                    .with_topology_type(PrimitiveTopology::TriangleList);
                                                if let Ok(pso) = device.create_graphics_pipeline(&desc) {
                                                    addon_pso = Some(pso);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                WallpaperKind::Shader => {}
            }
        }

        let (clock_changed, clock_bytes) = clock_raster.update(&params.asset_path);
        if let Some(bytes) = clock_bytes {
            if clock_buffer.is_none() {
                if let Ok(desc) = BufferDesc::new(bytes.len() as u64, HeapType::Upload) {
                    clock_buffer = device.create_buffer(&desc).ok();
                }
            }
            if clock_changed {
                if let Some(buf) = clock_buffer.as_mut() {
                    let _ = buf.write_bytes(0, bytes);
                }
            }
        } else {
            clock_buffer = None;
        }

        if paused && !needs_static_redraw && !clock_changed {
            thread::sleep(Duration::from_millis(80));
            last_tick = Instant::now();
            continue;
        }

        // Static image doesn't need 60fps redraws once presented
        if item.kind == WallpaperKind::Image && !needs_static_redraw && !clock_changed {
            thread::sleep(Duration::from_millis(120));
            continue;
        }

        let frame_start = Instant::now();
        let dt = last_tick.elapsed().as_secs_f32().min(0.05);
        last_tick = frame_start;
        if !paused {
            sim_time += dt * params.speed.clamp(0.05, 3.0);
        }

        // Execute addon script (OSAVM), GPU 3D mesh sync, or software RGBA DLL
        let mut render_gpu_3d = false;
        if item.kind == WallpaperKind::Addon {
            if let Some(dll) = addon_dll.as_mut() {
                let (mx, my, mdown) = win32::get_cursor_normalized(x, y, width, height);
                let asset_bytes = params.asset_path.as_bytes();
                let frame_ctx = OwpeFrameContext {
                    width: if dll.is_gpu_3d() { w_u32 } else { media_dims.0 },
                    height: if dll.is_gpu_3d() { h_u32 } else { media_dims.1 },
                    time: sim_time,
                    dt,
                    speed: params.speed,
                    density: params.density,
                    custom: params.custom,
                    palette: params.palette_index(),
                    mouse_x: mx,
                    mouse_y: my,
                    mouse_down: u32::from(mdown),
                    asset_path_ptr: if asset_bytes.is_empty() {
                        std::ptr::null()
                    } else {
                        asset_bytes.as_ptr()
                    },
                    asset_path_len: asset_bytes.len(),
                };

                if dll.is_gpu_3d() {
                    if let Some(view) = dll.get_mesh_3d(&frame_ctx) {
                        if view.revision != gpu_mesh_rev
                            && !view.vertices_ptr.is_null()
                            && !view.indices_ptr.is_null()
                            && view.vertex_count > 0
                            && view.index_count > 0
                        {
                            let v_bytes = (view.vertex_count as usize) * std::mem::size_of::<OwpeVertex3D>();
                            let i_bytes = (view.index_count as usize) * std::mem::size_of::<u32>();
                            if let (Ok(vdesc), Ok(idesc)) = (
                                BufferDesc::new(v_bytes as u64, HeapType::Upload),
                                BufferDesc::new(i_bytes as u64, HeapType::Upload),
                            ) {
                                if let (Ok(mut vb), Ok(mut ib)) =
                                    (device.create_buffer(&vdesc), device.create_buffer(&idesc))
                                {
                                    let v_slice = unsafe {
                                        std::slice::from_raw_parts(
                                            view.vertices_ptr.cast::<u8>(),
                                            v_bytes,
                                        )
                                    };
                                    let i_slice = unsafe {
                                        std::slice::from_raw_parts(
                                            view.indices_ptr.cast::<u8>(),
                                            i_bytes,
                                        )
                                    };
                                    if vb.write_bytes(0, v_slice).is_ok()
                                        && ib.write_bytes(0, i_slice).is_ok()
                                    {
                                        gpu_vb = Some(vb);
                                        gpu_ib = Some(ib);
                                        gpu_index_count = view.index_count;
                                        gpu_mesh_rev = view.revision;
                                    }
                                }
                            }
                        }
                    }

                    // Update smooth interactive camera & 3D constant buffers on RTX GPU
                    let follow = (dt * 6.0).clamp(0.05, 0.35);
                    smooth_mx += (mx - smooth_mx) * follow;
                    smooth_my += (my - smooth_my) * follow;

                    let yaw = sim_time * 0.42 + (smooth_mx - 0.5) * 2.5;
                    let pitch = 0.22 + (smooth_my - 0.5) * 1.1;
                    let cam_dist = params.custom.clamp(1.8, 5.5);
                    let cam_pos = [0.0, 0.35, cam_dist];

                    let aspect = w_u32 as f32 / h_u32.max(1) as f32;
                    let proj = mat4_perspective_rh(45.0_f32.to_radians(), aspect, 0.1, 80.0);
                    let view_m = mat4_look_at_rh(cam_pos, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
                    let vp = mat4_mul(proj, view_m);

                    let model_floor = mat4_rot_y(yaw * 0.25);
                    let mvp_floor = mat4_mul(vp, model_floor);

                    let (bg_rgb, base_rgb, rim_rgb, spin_mul, bob_amp, audio_ok) =
                        resolve_3d_scene_colors(params.palette_index(), &params.asset_path);
                    let (audio_lvl, audio_bass) = if audio_ok {
                        crate::audio::current_level()
                    } else {
                        (0.0, 0.0)
                    };
                    let pulse_scale = 1.0 + audio_bass * 0.14;
                    let bob_y = if bob_amp > 0.001 {
                        (sim_time * 1.8).sin() * bob_amp
                    } else {
                        0.0
                    };
                    let mut model_mesh = mat4_mul(
                        mat4_rot_x(pitch),
                        mat4_rot_y(yaw * spin_mul),
                    );
                    for r in 0..3 {
                        for c in 0..3 {
                            model_mesh[r][c] *= pulse_scale;
                        }
                    }
                    model_mesh[1][3] += bob_y;
                    let mvp_mesh = mat4_mul(vp, model_mesh);
                    let contour_sheen = ((params.density - 0.75) / 0.25).clamp(0.0, 1.0);
                    let rim_boost = (params.density + audio_lvl * 0.65).clamp(0.0, 1.5);

                    let mesh_cb_data = Scene3DCb {
                        mvp: mat4_transpose(mvp_mesh),
                        model: mat4_transpose(model_mesh),
                        cam_pos: [cam_pos[0], cam_pos[1], cam_pos[2], sim_time],
                        base_col: [base_rgb[0], base_rgb[1], base_rgb[2], contour_sheen],
                        rim_col: [rim_rgb[0], rim_rgb[1], rim_rgb[2], rim_boost],
                        bg_col: [bg_rgb[0], bg_rgb[1], bg_rgb[2], 0.0],
                        pad0: [0.0; 4],
                        pad1: [0.0; 4],
                    };
                    let floor_cb_data = Scene3DCb {
                        mvp: mat4_transpose(mvp_floor),
                        model: mat4_transpose(model_floor),
                        cam_pos: [cam_pos[0], cam_pos[1], cam_pos[2], sim_time],
                        base_col: [base_rgb[0], base_rgb[1], base_rgb[2], 0.0],
                        rim_col: [rim_rgb[0], rim_rgb[1], rim_rgb[2], 0.0],
                        bg_col: [bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0],
                        pad0: [0.0; 4],
                        pad1: [0.0; 4],
                    };
                    let _ = cb_mesh.write_bytes(0, as_byte_slice(&mesh_cb_data));
                    let _ = cb_floor.write_bytes(0, as_byte_slice(&floor_cb_data));
                    render_gpu_3d = gpu_vb.is_some() && gpu_ib.is_some();
                } else if let Some(buf) = media_buffer.as_mut() {
                    dll.render_rgba(&frame_ctx, &mut dll_rgba_buf);
                    let _ = buf.write_bytes(0, &dll_rgba_buf);
                }
            } else if let Some(vm) = addon_vm.as_ref() {
                if let Ok(vals) = vm.eval_frame(sim_time, dt, params.speed, params.density, params.custom) {
                    addon_uniforms = vals;
                }
            }
        }

        // Pull next video frame from FFmpeg if active
        if item.kind == WallpaperKind::Video && !paused {
            if let (Some(pipe), Some(buf)) = (video_pipe.as_mut(), media_buffer.as_mut()) {
                if pipe.read_next_frame() {
                    let _ = buf.write_bytes(0, &pipe.frame_buf);
                }
            }
        }

        let back_idx = swap_chain.current_back_buffer_index();
        let back_res = &back_buffers[back_idx as usize];

        let constants: [u32; 16] = [
            sim_time.to_bits(),
            (w_u32 as f32).to_bits(),
            (h_u32 as f32).to_bits(),
            params.speed.to_bits(),
            params.density.to_bits(),
            params.palette_index(),
            shader_index(&item.source),
            media_dims.0,
            media_dims.1,
            params.fit.as_u32(),
            addon_uniforms[0].to_bits(),
            addon_uniforms[1].to_bits(),
            addon_uniforms[2].to_bits(),
            addon_uniforms[3].to_bits(),
            0,
            0,
        ];

        let active_pso = match item.kind {
            WallpaperKind::Video | WallpaperKind::Image => &media_pso,
            WallpaperKind::Addon => {
                if addon_dll.is_some() {
                    &media_pso
                } else {
                    addon_pso.as_ref().unwrap_or(&shader_pso)
                }
            }
            WallpaperKind::Shader => &shader_pso,
        };

        let (bg_3d, _, _, _, _, _) =
            resolve_3d_scene_colors(params.palette_index(), &params.asset_path);
        let clear_3d = ClearColor::new(bg_3d[0], bg_3d[1], bg_3d[2], 1.0).ok();

        let render_ok = (|| -> siftx12::Result<()> {
            allocator.reset()?;
            let rtv = rtv_heap.cpu_handle(back_idx)?;
            let dsv = dsv_heap.cpu_handle(0)?;
            {
                let mut rec = cmd_list.begin(&allocator)?;
                rec.raw_resource_barrier(
                    back_res,
                    ResourceState::Present,
                    ResourceState::RenderTarget,
                )?;
                if let Some(vp) = viewport {
                    rec.set_viewports(&[vp]);
                }
                if let Some(sc) = scissor {
                    rec.set_scissor_rects(&[sc]);
                }

                if render_gpu_3d {
                    rec.set_render_targets(&[rtv], Some(dsv))?;
                    if let Some(c) = clear_3d {
                        rec.clear_render_target_view(rtv, c)?;
                    }
                    rec.clear_depth_stencil_view(dsv, 1.0)?;
                    rec.set_graphics_root_signature(&root_sig_3d)?;
                    rec.set_pipeline_state(&pso_3d);
                    rec.set_primitive_topology(PrimitiveTopology::TriangleList);

                    // Draw anti-aliased 3D studio floor grid
                    rec.set_graphics_root_cbv(0, &cb_floor)?;
                    rec.set_vertex_buffer(0, &floor_vb, std::mem::size_of::<OwpeVertex3D>() as u32)?;
                    rec.set_index_buffer(&floor_ib, IndexFormat::U32)?;
                    rec.draw_indexed_instanced(6, 1, 0, 0, 0)?;

                    // Draw hardware-accelerated 3D mesh
                    if let (Some(vb), Some(ib)) = (gpu_vb.as_ref(), gpu_ib.as_ref()) {
                        rec.set_graphics_root_cbv(0, &cb_mesh)?;
                        rec.set_vertex_buffer(0, vb, std::mem::size_of::<OwpeVertex3D>() as u32)?;
                        rec.set_index_buffer(ib, IndexFormat::U32)?;
                        rec.draw_indexed_instanced(gpu_index_count, 1, 0, 0, 0)?;
                    }
                } else {
                    rec.set_render_targets(&[rtv], None)?;
                    if let Some(c) = clear {
                        rec.clear_render_target_view(rtv, c)?;
                    }
                    rec.set_graphics_root_signature(&root_sig)?;
                    rec.set_pipeline_state(active_pso);
                    rec.set_graphics_root_32bit_constants(0, &constants, 0)?;
                    let srv_buf = media_buffer.as_ref().unwrap_or(&dummy_srv);
                    rec.set_graphics_root_srv(1, srv_buf)?;
                    rec.set_primitive_topology(PrimitiveTopology::TriangleList);
                    rec.draw_instanced(3, 1, 0, 0)?;
                }

                if let Some(clock_srv) = clock_buffer.as_ref() {
                    let mut clock_constants = constants;
                    clock_constants[7] = w_u32;
                    clock_constants[8] = h_u32;
                    clock_constants[9] = 2; // Stretch 1:1
                    rec.set_render_targets(&[rtv], None)?;
                    rec.set_graphics_root_signature(&root_sig)?;
                    rec.set_pipeline_state(&clock_pso);
                    rec.set_graphics_root_32bit_constants(0, &clock_constants, 0)?;
                    rec.set_graphics_root_srv(1, clock_srv)?;
                    rec.set_primitive_topology(PrimitiveTopology::TriangleList);
                    rec.draw_instanced(3, 1, 0, 0)?;
                }

                rec.raw_resource_barrier(
                    back_res,
                    ResourceState::RenderTarget,
                    ResourceState::Present,
                )?;
                rec.finish()?;
            }
            queue.execute(&[&cmd_list])?;
            swap_chain.present(1)?;
            fence.flush_queue(&queue)?;
            Ok(())
        })();

        if render_ok.is_err() {
            thread::sleep(Duration::from_millis(100));
        }

        needs_static_redraw = false;

        // Frame pacing
        let target_frame = Duration::from_secs_f64(1.0 / f64::from(fps.clamp(15, 60)));
        let elapsed = frame_start.elapsed();
        if elapsed < target_frame {
            thread::sleep(target_frame - elapsed);
        }
    }

    let _ = queue.wait_idle();
    drop(video_pipe);
    drop(media_buffer);
    drop(back_buffers);
    drop(swap_chain);
    win32::destroy_worker_host_window(hwnd);
}
