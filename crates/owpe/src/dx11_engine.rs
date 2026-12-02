use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use owpe_sdk::{OwpeFrameContext, OwpeVertex3D};
use siftx11::{
    compile_hlsl, BindFlags, BlendDesc, BlendMode, Buffer, BufferDesc, ClearColor,
    ClearDepthStencilFlags, CullMode, Device, DeviceContext, DeviceCreateFlags, DxgiFactory,
    FeatureLevel, FillMode, IndexFormat, InputElementDesc, MapMode, PixelFormat, PixelShader,
    PrimitiveTopology, RasterizerDesc, ShaderResourceView, ShaderStage, SwapChain, SwapChainDesc,
    Texture2DDesc, Usage, Viewport,
};

use crate::clock_overlay::ClockRasterizer;
use crate::config::{WallpaperItem, WallpaperKind, WallpaperParams};
use crate::dx12_engine::{
    as_byte_slice, mat4_look_at_rh, mat4_mul, mat4_perspective_rh, mat4_rot_x, mat4_rot_y,
    mat4_transpose, resolve_3d_scene_colors, shader_index, AddonRuntimeSpec, Scene3DCb, VideoPipe,
    WorkerMsg, ADDON_HLSL_PRELUDE, HLSL_3D_SOURCE, HLSL_SOURCE,
};
use crate::osavm::{NativeDllAddon, OwpeSecureVm};
use crate::win32;

fn update_dynamic_buf(ctx: &mut DeviceContext, buf: &mut Buffer, bytes: &[u8]) {
    if let Ok(mut mapped) = ctx.map_buffer_write(buf, MapMode::WriteDiscard) {
        let n = bytes.len().min(mapped.len());
        mapped[..n].copy_from_slice(&bytes[..n]);
    }
}

fn create_structured_srv(
    device: &Device,
    num_u32s: u32,
) -> Result<(Buffer, ShaderResourceView), String> {
    let desc = BufferDesc::structured(
        num_u32s.max(1),
        4,
        Usage::Dynamic,
        BindFlags::SHADER_RESOURCE,
    )
    .map_err(|e| format!("siftx11 BufferDesc(structured) failed: {e}"))?;
    let buf = device
        .create_buffer(&desc, None)
        .map_err(|e| format!("siftx11 create_buffer(structured) failed: {e}"))?;
    let srv = device
        .create_buffer_srv(&buf)
        .map_err(|e| format!("siftx11 create_buffer_srv failed: {e}"))?;
    Ok((buf, srv))
}

#[allow(clippy::too_many_arguments)]
pub fn run_dx11_worker(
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

    // siftx11 uses modern flip-discard swap chains (compatible with WorkerW host window)
    let hwnd = match win32::create_worker_host_window(x, y, width, height) {
        Ok(h) => h,
        Err(e) => {
            let _ = init_tx.send(Err(e));
            return;
        }
    };

    let init_res = (|| -> Result<_, String> {
        let factory = DxgiFactory::new(false)
            .map_err(|e| format!("siftx11 DxgiFactory::new failed: {e}"))?;
        let adapter = factory
            .best_hardware_or_warp_adapter()
            .map_err(|e| format!("siftx11 adapter lookup failed: {e}"))?;
        let (device, context) =
            Device::new(&adapter, FeatureLevel::D3D11_0, DeviceCreateFlags::default())
                .map_err(|e| format!("siftx11 Device::new failed: {e}"))?;

        let sc_desc = SwapChainDesc::new(w_u32, h_u32, 2)
            .map_err(|e| format!("siftx11 SwapChainDesc failed: {e}"))?;
        let swap_chain = unsafe { SwapChain::new_for_hwnd(&factory, &device, hwnd, &sc_desc) }
            .map_err(|e| format!("siftx11 SwapChain::new_for_hwnd failed: {e}"))?;

        let back_buf = swap_chain
            .back_buffer()
            .map_err(|e| format!("siftx11 back_buffer failed: {e}"))?;
        let rtv = device
            .create_render_target_view(&back_buf)
            .map_err(|e| format!("siftx11 create_render_target_view failed: {e}"))?;

        let depth_desc = Texture2DDesc::depth_stencil(w_u32, h_u32, PixelFormat::D32Float)
            .map_err(|e| format!("siftx11 Texture2DDesc(depth) failed: {e}"))?;
        let depth_tex = device
            .create_texture_2d(&depth_desc, None)
            .map_err(|e| format!("siftx11 create_texture_2d(depth) failed: {e}"))?;
        let dsv = device
            .create_depth_stencil_view(&depth_tex)
            .map_err(|e| format!("siftx11 create_depth_stencil_view failed: {e}"))?;

        let rast_desc = RasterizerDesc::default()
            .with_fill_mode(FillMode::Solid)
            .with_cull_mode(CullMode::None)
            .with_depth_clip(true);
        let rast_state = device
            .create_rasterizer_state(&rast_desc)
            .map_err(|e| format!("siftx11 create_rasterizer_state failed: {e}"))?;

        let vs_bc = compile_hlsl(HLSL_SOURCE, "vs_main", ShaderStage::Vertex, false)
            .map_err(|e| format!("siftx11 compile vs_main: {e}"))?;
        let ps_shader_bc = compile_hlsl(HLSL_SOURCE, "ps_shader", ShaderStage::Pixel, false)
            .map_err(|e| format!("siftx11 compile ps_shader: {e}"))?;
        let ps_media_bc = compile_hlsl(HLSL_SOURCE, "ps_media", ShaderStage::Pixel, false)
            .map_err(|e| format!("siftx11 compile ps_media: {e}"))?;
        let vs_3d_bc = compile_hlsl(HLSL_3D_SOURCE, "vs_3d", ShaderStage::Vertex, false)
            .map_err(|e| format!("siftx11 compile vs_3d: {e}"))?;
        let ps_3d_bc = compile_hlsl(HLSL_3D_SOURCE, "ps_3d", ShaderStage::Pixel, false)
            .map_err(|e| format!("siftx11 compile ps_3d: {e}"))?;

        let vs = device
            .create_vertex_shader(&vs_bc)
            .map_err(|e| format!("siftx11 create_vertex_shader: {e}"))?;
        let ps_shader = device
            .create_pixel_shader(&ps_shader_bc)
            .map_err(|e| format!("siftx11 create_pixel_shader(shader): {e}"))?;
        let ps_media = device
            .create_pixel_shader(&ps_media_bc)
            .map_err(|e| format!("siftx11 create_pixel_shader(media): {e}"))?;
        let vs_3d = device
            .create_vertex_shader(&vs_3d_bc)
            .map_err(|e| format!("siftx11 create_vertex_shader(3d): {e}"))?;
        let ps_3d = device
            .create_pixel_shader(&ps_3d_bc)
            .map_err(|e| format!("siftx11 create_pixel_shader(3d): {e}"))?;

        let elements = [
            InputElementDesc::per_vertex("POSITION", 0, PixelFormat::R32G32B32Float, 0, Some(0))
                .map_err(|e| format!("siftx11 InputElementDesc(POS): {e}"))?,
            InputElementDesc::per_vertex("NORMAL", 0, PixelFormat::R32G32B32Float, 0, Some(12))
                .map_err(|e| format!("siftx11 InputElementDesc(NRM): {e}"))?,
        ];
        let layout_3d = device
            .create_input_layout(&elements, &vs_3d_bc)
            .map_err(|e| format!("siftx11 create_input_layout(3d): {e}"))?;

        let cb_2d = device
            .create_buffer(
                &BufferDesc::constant_buffer(64, true)
                    .map_err(|e| format!("siftx11 CB2D desc: {e}"))?,
                None,
            )
            .map_err(|e| format!("siftx11 CB2D create: {e}"))?;
        let cb_3d = device
            .create_buffer(
                &BufferDesc::constant_buffer(256, true)
                    .map_err(|e| format!("siftx11 CB3D desc: {e}"))?,
                None,
            )
            .map_err(|e| format!("siftx11 CB3D create: {e}"))?;

        let (_dummy_buf, dummy_srv) = create_structured_srv(&device, 1)?;
        let blend_alpha = device
            .create_blend_state(&BlendDesc::from_mode(BlendMode::AlphaBlend))
            .map_err(|e| format!("siftx11 blend_alpha create: {e}"))?;

        let floor_verts: [OwpeVertex3D; 4] = [
            OwpeVertex3D { pos: [-7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [ 7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [ 7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [-7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
        ];
        let floor_indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
        let floor_vb = device
            .create_buffer(
                &BufferDesc::vertex(std::mem::size_of_val(&floor_verts) as u32, Usage::Default)
                    .map_err(|e| format!("siftx11 floor_vb desc: {e}"))?,
                Some(as_byte_slice(&floor_verts)),
            )
            .map_err(|e| format!("siftx11 floor_vb create: {e}"))?;
        let floor_ib = device
            .create_buffer(
                &BufferDesc::index(std::mem::size_of_val(&floor_indices) as u32, Usage::Default)
                    .map_err(|e| format!("siftx11 floor_ib desc: {e}"))?,
                Some(as_byte_slice(&floor_indices)),
            )
            .map_err(|e| format!("siftx11 floor_ib create: {e}"))?;

        Ok((
            swap_chain,
            device,
            context,
            rtv,
            dsv,
            rast_state,
            vs,
            ps_shader,
            ps_media,
            vs_3d,
            ps_3d,
            layout_3d,
            cb_2d,
            cb_3d,
            _dummy_buf,
            dummy_srv,
            blend_alpha,
            floor_vb,
            floor_ib,
        ))
    })();

    let (
        swap_chain,
        device,
        mut context,
        rtv,
        dsv,
        rast_state,
        vs,
        ps_shader,
        ps_media,
        vs_3d,
        ps_3d,
        layout_3d,
        mut cb_2d,
        mut cb_3d,
        _dummy_buf,
        dummy_srv,
        blend_alpha,
        floor_vb,
        floor_ib,
    ) = match init_res {
        Ok(v) => {
            let _ = init_tx.send(Ok(()));
            v
        }
        Err(e) => {
            win32::destroy_worker_host_window(hwnd);
            let _ = init_tx.send(Err(e));
            return;
        }
    };

    let mut media_pair: Option<(Buffer, ShaderResourceView)> = None;
    let mut media_dims: (u32, u32) = (0, 0);
    let mut video_pipe: Option<VideoPipe> = None;
    let mut addon_dll: Option<NativeDllAddon> = None;
    let mut addon_vm: Option<OwpeSecureVm> = None;
    let mut addon_ps: Option<PixelShader> = None;
    let mut addon_uniforms: [f32; 4] = [0.0; 4];
    let mut dll_rgba_buf: Vec<u8> = Vec::new();
    let mut gpu_vb: Option<Buffer> = None;
    let mut gpu_ib: Option<Buffer> = None;
    let mut gpu_index_count: u32 = 0;
    let mut gpu_mesh_rev: u64 = 0;
    let mut smooth_mx: f32 = 0.5;
    let mut smooth_my: f32 = 0.5;
    let mut loaded_source = String::new();
    let mut sim_time: f32 = 0.0;
    let mut last_tick = Instant::now();
    let mut needs_static_redraw = true;
    let mut clock_raster = ClockRasterizer::new(w_u32, h_u32);
    let mut clock_pair: Option<(Buffer, ShaderResourceView)> = None;

    let vp = Viewport::new(0.0, 0.0, w_u32 as f32, h_u32 as f32, 0.0, 1.0).unwrap_or_else(|_| {
        Viewport::new(0.0, 0.0, 1.0, 1.0, 0.0, 1.0).expect("valid fallback viewport")
    });

    loop {
        win32::pump_thread_messages();

        let mut should_stop = false;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                WorkerMsg::Update {
                    item: ni,
                    params: np,
                    fps: nf,
                    addon: na,
                } => {
                    item = ni;
                    params = np;
                    fps = nf.clamp(15, 60);
                    addon_spec = na;
                    needs_static_redraw = true;
                }
                WorkerMsg::SetPaused(p) => {
                    paused = p;
                    last_tick = Instant::now();
                }
                WorkerMsg::Stop => should_stop = true,
            }
        }
        if should_stop {
            break;
        }

        if loaded_source != item.source {
            loaded_source = item.source.clone();
            video_pipe = None;
            media_pair = None;
            media_dims = (0, 0);
            addon_dll = None;
            addon_vm = None;
            addon_ps = None;
            addon_uniforms = [0.0; 4];
            gpu_vb = None;
            gpu_ib = None;
            gpu_index_count = 0;
            gpu_mesh_rev = 0;
            needs_static_redraw = true;

            match item.kind {
                WallpaperKind::Image => {
                    if let Ok(img) = image::open(&item.source) {
                        let rgba = img.to_rgba8();
                        let (iw, ih) = rgba.dimensions();
                        if let Ok((mut buf, srv)) = create_structured_srv(&device, iw * ih) {
                            update_dynamic_buf(&mut context, &mut buf, rgba.as_raw());
                            media_pair = Some((buf, srv));
                            media_dims = (iw, ih);
                        }
                    }
                }
                WallpaperKind::Video => {
                    let target_w = w_u32.min(1920);
                    let target_h = h_u32.min(1080);
                    if let Ok(mut vp_pipe) = VideoPipe::spawn(&item.source, target_w, target_h, fps)
                    {
                        let _ = vp_pipe.read_next_frame();
                        if let Ok((mut buf, srv)) =
                            create_structured_srv(&device, vp_pipe.width * vp_pipe.height)
                        {
                            update_dynamic_buf(&mut context, &mut buf, &vp_pipe.frame_buf);
                            media_dims = (vp_pipe.width, vp_pipe.height);
                            media_pair = Some((buf, srv));
                            video_pipe = Some(vp_pipe);
                        }
                    }
                }
                WallpaperKind::Addon => {
                    if let Some(spec) = addon_spec.as_ref() {
                        if let Some(dp) = spec.dll_path.as_deref() {
                            if let Ok(dll) = NativeDllAddon::load(dp) {
                                if !dll.is_gpu_3d() {
                                    let dw = (w_u32 / 2).clamp(320, 960);
                                    let dh = (h_u32 / 2).clamp(180, 540);
                                    dll_rgba_buf.resize((dw * dh * 4) as usize, 0);
                                    if let Ok(pair) = create_structured_srv(&device, dw * dh) {
                                        media_pair = Some(pair);
                                        media_dims = (dw, dh);
                                    }
                                }
                                addon_dll = Some(dll);
                            }
                        }
                        if addon_dll.is_none() {
                            if let Some(sp) = spec.script_path.as_deref() {
                                if let Ok(vm) = OwpeSecureVm::load_from_file(sp, &spec.permissions)
                                {
                                    addon_vm = Some(vm);
                                }
                            }
                            if let Some(shp) = spec.shader_path.as_deref() {
                                if let Ok(raw) = std::fs::read_to_string(shp) {
                                    let full = if shp
                                        .extension()
                                        .and_then(|e| e.to_str())
                                        .map(|e| e.eq_ignore_ascii_case("owsl"))
                                        .unwrap_or(false)
                                    {
                                        owpe_sl::compile_owsl(&raw).ok().map(|c| c.hlsl)
                                    } else {
                                        Some(format!("{ADDON_HLSL_PRELUDE}\n{raw}"))
                                    };
                                    if let Some(hlsl_src) = full {
                                        if let Ok(bc) = compile_hlsl(
                                            &hlsl_src,
                                            "ps_addon",
                                            ShaderStage::Pixel,
                                            false,
                                        ) {
                                            if let Ok(ps) = device.create_pixel_shader(&bc) {
                                                addon_ps = Some(ps);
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
            if clock_pair.is_none() {
                if let Ok(pair) = create_structured_srv(&device, w_u32.saturating_mul(h_u32)) {
                    clock_pair = Some(pair);
                }
            }
            if clock_changed {
                if let Some((buf, _)) = clock_pair.as_mut() {
                    update_dynamic_buf(&mut context, buf, bytes);
                }
            }
        } else {
            clock_pair = None;
        }

        if (paused || (item.kind == WallpaperKind::Image && !needs_static_redraw))
            && !clock_changed
        {
            thread::sleep(Duration::from_millis(80));
            last_tick = Instant::now();
            continue;
        }

        let frame_start = Instant::now();
        let dt = last_tick.elapsed().as_secs_f32().min(0.1);
        last_tick = frame_start;
        sim_time += dt * params.speed.clamp(0.0, 4.0);

        let mut render_gpu_3d = false;
        let mut mesh_cb_data: Option<Scene3DCb> = None;
        let mut floor_cb_data: Option<Scene3DCb> = None;

        if item.kind == WallpaperKind::Addon {
            if let Some(dll) = addon_dll.as_mut() {
                let (mx, my, mdown) = win32::get_cursor_normalized(x, y, width, height);
                let frame_ctx = OwpeFrameContext {
                    time: sim_time,
                    dt,
                    width: if dll.is_gpu_3d() { w_u32 } else { media_dims.0 },
                    height: if dll.is_gpu_3d() { h_u32 } else { media_dims.1 },
                    speed: params.speed,
                    density: params.density,
                    custom: params.custom,
                    palette: params.palette_index(),
                    mouse_x: mx,
                    mouse_y: my,
                    mouse_down: u32::from(mdown),
                    asset_path_ptr: if params.asset_path.is_empty() {
                        std::ptr::null()
                    } else {
                        params.asset_path.as_ptr()
                    },
                    asset_path_len: params.asset_path.len(),
                };
                if dll.is_gpu_3d() {
                    if let Some(view) = dll.get_mesh_3d(&frame_ctx) {
                        if view.revision != gpu_mesh_rev
                            && !view.vertices_ptr.is_null()
                            && !view.indices_ptr.is_null()
                            && view.vertex_count > 0
                            && view.index_count > 0
                        {
                            let v_bytes =
                                (view.vertex_count as usize) * std::mem::size_of::<OwpeVertex3D>();
                            let i_bytes = (view.index_count as usize) * std::mem::size_of::<u32>();
                            let v_slice = unsafe {
                                std::slice::from_raw_parts(view.vertices_ptr.cast::<u8>(), v_bytes)
                            };
                            let i_slice = unsafe {
                                std::slice::from_raw_parts(view.indices_ptr.cast::<u8>(), i_bytes)
                            };
                            if let (Ok(vb_desc), Ok(ib_desc)) = (
                                BufferDesc::vertex(v_bytes as u32, Usage::Default),
                                BufferDesc::index(i_bytes as u32, Usage::Default),
                            ) {
                                if let (Ok(vb), Ok(ib)) = (
                                    device.create_buffer(&vb_desc, Some(v_slice)),
                                    device.create_buffer(&ib_desc, Some(i_slice)),
                                ) {
                                    gpu_vb = Some(vb);
                                    gpu_ib = Some(ib);
                                    gpu_index_count = view.index_count;
                                    gpu_mesh_rev = view.revision;
                                }
                            }
                        }
                    }
                    let follow = (dt * 6.0).clamp(0.05, 0.35);
                    smooth_mx += (mx - smooth_mx) * follow;
                    smooth_my += (my - smooth_my) * follow;
                    let yaw = sim_time * 0.42 + (smooth_mx - 0.5) * 2.5;
                    let pitch = 0.22 + (smooth_my - 0.5) * 1.1;
                    let cam_pos = [0.0, 0.35, params.custom.clamp(1.8, 5.5)];
                    let aspect = w_u32 as f32 / h_u32.max(1) as f32;
                    let proj = mat4_perspective_rh(45.0_f32.to_radians(), aspect, 0.1, 80.0);
                    let view_m = mat4_look_at_rh(cam_pos, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
                    let vp_m = mat4_mul(proj, view_m);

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
                    let mut model_mesh = mat4_mul(mat4_rot_x(pitch), mat4_rot_y(yaw * spin_mul));
                    for r in 0..3 {
                        for c in 0..3 {
                            model_mesh[r][c] *= pulse_scale;
                        }
                    }
                    model_mesh[1][3] += bob_y;
                    let model_floor = mat4_rot_y(yaw * 0.25);
                    let contour_sheen = ((params.density - 0.75) / 0.25).clamp(0.0, 1.0);
                    let rim_boost = (params.density + audio_lvl * 0.65).clamp(0.0, 1.5);

                    mesh_cb_data = Some(Scene3DCb {
                        mvp: mat4_transpose(mat4_mul(vp_m, model_mesh)),
                        model: mat4_transpose(model_mesh),
                        cam_pos: [cam_pos[0], cam_pos[1], cam_pos[2], sim_time],
                        base_col: [base_rgb[0], base_rgb[1], base_rgb[2], contour_sheen],
                        rim_col: [rim_rgb[0], rim_rgb[1], rim_rgb[2], rim_boost],
                        bg_col: [bg_rgb[0], bg_rgb[1], bg_rgb[2], 0.0],
                        pad0: [0.0; 4],
                        pad1: [0.0; 4],
                    });
                    floor_cb_data = Some(Scene3DCb {
                        mvp: mat4_transpose(mat4_mul(vp_m, model_floor)),
                        model: mat4_transpose(model_floor),
                        cam_pos: [cam_pos[0], cam_pos[1], cam_pos[2], sim_time],
                        base_col: [base_rgb[0], base_rgb[1], base_rgb[2], 0.0],
                        rim_col: [rim_rgb[0], rim_rgb[1], rim_rgb[2], 0.0],
                        bg_col: [bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0],
                        pad0: [0.0; 4],
                        pad1: [0.0; 4],
                    });
                    render_gpu_3d = gpu_vb.is_some() && gpu_ib.is_some();
                } else if let Some((buf, _)) = media_pair.as_mut() {
                    dll.render_rgba(&frame_ctx, &mut dll_rgba_buf);
                    update_dynamic_buf(&mut context, buf, &dll_rgba_buf);
                }
            } else if let Some(vm) = addon_vm.as_ref() {
                if let Ok(vals) = vm.eval_frame(sim_time, dt, params.speed, params.density, params.custom) {
                    addon_uniforms = vals;
                }
            }
        }

        if item.kind == WallpaperKind::Video && !paused {
            if let (Some(pipe), Some((buf, _))) = (video_pipe.as_mut(), media_pair.as_mut()) {
                if pipe.read_next_frame() {
                    update_dynamic_buf(&mut context, buf, &pipe.frame_buf);
                }
            }
        }

        let _ = context.set_viewports(&[vp]);
        context.set_rasterizer_state(Some(&rast_state));
        let _ = context.set_blend_state(None, [0.0; 4], 0xFFFF_FFFF);
        context.set_primitive_topology(PrimitiveTopology::TriangleList);

        if render_gpu_3d {
            let (bg_rgb, _, _, _, _, _) =
                resolve_3d_scene_colors(params.palette_index(), &params.asset_path);
            let clear = ClearColor::new(bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0)
                .unwrap_or_else(|_| ClearColor::new(0.086, 0.086, 0.078, 1.0).unwrap());
            let _ = context.set_render_targets(&[Some(&rtv)], Some(&dsv));
            context.clear_render_target_view(&rtv, clear);
            let _ = context.clear_depth_stencil_view(&dsv, ClearDepthStencilFlags::Depth, 1.0, 0);
            context.set_input_layout(Some(&layout_3d));
            context.set_vertex_shader(Some(&vs_3d));
            context.set_pixel_shader(Some(&ps_3d));

            let stride = std::mem::size_of::<OwpeVertex3D>() as u32;
            if let Some(fcb) = floor_cb_data.as_ref() {
                update_dynamic_buf(&mut context, &mut cb_3d, as_byte_slice(fcb));
                let _ = context.vs_set_constant_buffers(0, &[Some(&cb_3d)]);
                let _ = context.ps_set_constant_buffers(0, &[Some(&cb_3d)]);
                let _ = context.set_vertex_buffer(0, &floor_vb, stride, 0);
                let _ = context.set_index_buffer(&floor_ib, IndexFormat::U32, 0);
                let _ = context.draw_indexed(6, 0, 0);
            }
            if let (Some(mcb), Some(vb), Some(ib)) =
                (mesh_cb_data.as_ref(), gpu_vb.as_ref(), gpu_ib.as_ref())
            {
                update_dynamic_buf(&mut context, &mut cb_3d, as_byte_slice(mcb));
                let _ = context.vs_set_constant_buffers(0, &[Some(&cb_3d)]);
                let _ = context.ps_set_constant_buffers(0, &[Some(&cb_3d)]);
                let _ = context.set_vertex_buffer(0, vb, stride, 0);
                let _ = context.set_index_buffer(ib, IndexFormat::U32, 0);
                let _ = context.draw_indexed(gpu_index_count, 0, 0);
            }
        } else {
            let clear = ClearColor::new(0.086, 0.086, 0.078, 1.0).unwrap();
            let _ = context.set_render_targets(&[Some(&rtv)], None);
            context.clear_render_target_view(&rtv, clear);
            context.set_input_layout(None);
            context.set_vertex_shader(Some(&vs));

            let active_ps = match item.kind {
                WallpaperKind::Video | WallpaperKind::Image => &ps_media,
                WallpaperKind::Addon => {
                    if addon_dll.is_some() {
                        &ps_media
                    } else {
                        addon_ps.as_ref().unwrap_or(&ps_shader)
                    }
                }
                WallpaperKind::Shader => &ps_shader,
            };
            context.set_pixel_shader(Some(active_ps));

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
            update_dynamic_buf(&mut context, &mut cb_2d, as_byte_slice(&constants));
            let _ = context.ps_set_constant_buffers(0, &[Some(&cb_2d)]);
            let srv = media_pair.as_ref().map(|(_, s)| s).unwrap_or(&dummy_srv);
            let _ = context.ps_set_shader_resources(0, &[Some(srv)]);
            let _ = context.draw(3, 0);
        }

        if let Some((_, clock_srv)) = clock_pair.as_ref() {
            let _ = context.set_render_targets(&[Some(&rtv)], None);
            context.set_input_layout(None);
            context.set_vertex_shader(Some(&vs));
            context.set_pixel_shader(Some(&ps_media));
            let _ = context.set_blend_state(Some(&blend_alpha), [0.0; 4], 0xFFFF_FFFF);
            let clock_constants: [u32; 16] = [
                sim_time.to_bits(),
                (w_u32 as f32).to_bits(),
                (h_u32 as f32).to_bits(),
                params.speed.to_bits(),
                params.density.to_bits(),
                params.palette_index(),
                shader_index(&item.source),
                w_u32,
                h_u32,
                2, // Stretch 1:1
                0,
                0,
                0,
                0,
                0,
                0,
            ];
            update_dynamic_buf(&mut context, &mut cb_2d, as_byte_slice(&clock_constants));
            let _ = context.ps_set_constant_buffers(0, &[Some(&cb_2d)]);
            let _ = context.ps_set_shader_resources(0, &[Some(clock_srv)]);
            let _ = context.draw(3, 0);
            let _ = context.set_blend_state(None, [0.0; 4], 0xFFFF_FFFF);
        }

        let _ = swap_chain.present(1);

        needs_static_redraw = false;
        let target_frame = Duration::from_secs_f64(1.0 / f64::from(fps.clamp(15, 60)));
        let elapsed = frame_start.elapsed();
        if elapsed < target_frame {
            thread::sleep(target_frame - elapsed);
        }
    }

    drop(video_pipe);
    win32::destroy_worker_host_window(hwnd);
}
