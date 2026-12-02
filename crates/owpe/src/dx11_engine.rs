use std::ffi::CString;
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use owpe_sdk::{OwpeFrameContext, OwpeVertex3D};
use windows::core::{PCSTR, PSTR};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::{
    ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
    D3D_SRV_DIMENSION_BUFFER,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDeviceAndSwapChain, ID3D11Buffer, ID3D11DepthStencilView, ID3D11Device,
    ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState,
    ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_DEPTH_STENCIL, D3D11_BIND_INDEX_BUFFER,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC, D3D11_BUFFER_SRV,
    D3D11_BUFFER_SRV_0, D3D11_BUFFER_SRV_1, D3D11_CLEAR_DEPTH, D3D11_CPU_ACCESS_WRITE,
    D3D11_CREATE_DEVICE_FLAG, D3D11_CULL_NONE, D3D11_DEPTH_STENCIL_VIEW_DESC,
    D3D11_DSV_DIMENSION_TEXTURE2D, D3D11_FILL_SOLID, D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_VERTEX_DATA, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RASTERIZER_DESC, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SDK_VERSION,
    D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_SUBRESOURCE_DATA,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_R32_UINT,
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_MODE_DESC, DXGI_RATIONAL,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGISwapChain, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};

use crate::config::{WallpaperItem, WallpaperKind, WallpaperParams};
use crate::dx12_engine::{
    as_byte_slice, mat4_look_at_rh, mat4_mul, mat4_perspective_rh, mat4_rot_x, mat4_rot_y,
    mat4_transpose, resolve_3d_scene_colors, shader_index, AddonRuntimeSpec, Scene3DCb, VideoPipe,
    WorkerMsg, ADDON_HLSL_PRELUDE, HLSL_3D_SOURCE, HLSL_SOURCE,
};
use crate::osavm::{NativeDllAddon, OwpeSecureVm};
use crate::win32;

fn compile_hlsl_blob(source: &str, entry: &str, target: &str) -> Result<Vec<u8>, String> {
    let c_entry = CString::new(entry).map_err(|_| "Invalid entry name".to_string())?;
    let c_target = CString::new(target).map_err(|_| "Invalid shader target".to_string())?;
    let mut code: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    unsafe {
        let res = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(c_entry.as_ptr().cast()),
            PCSTR(c_target.as_ptr().cast()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut err),
        );
        if res.is_err() {
            if let Some(eb) = err {
                let ptr = eb.GetBufferPointer().cast::<u8>();
                let len = eb.GetBufferSize();
                let msg = String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).to_string();
                return Err(format!("DX11 HLSL compile error: {msg}"));
            }
            return Err("DX11 D3DCompile failed".into());
        }
        let blob = code.ok_or_else(|| "DX11 D3DCompile returned null blob".to_string())?;
        let ptr = blob.GetBufferPointer().cast::<u8>();
        let len = blob.GetBufferSize();
        Ok(std::slice::from_raw_parts(ptr, len).to_vec())
    }
}

fn create_dynamic_cb(device: &ID3D11Device, byte_width: u32) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        ..Default::default()
    };
    let mut out = None;
    unsafe {
        device
            .CreateBuffer(&desc, None, Some(&mut out))
            .map_err(|e| format!("DX11 CreateBuffer(CB) failed: {e}"))?;
    }
    out.ok_or_else(|| "DX11 CreateBuffer(CB) returned null".into())
}

fn update_dynamic_buf(ctx: &ID3D11DeviceContext, buf: &ID3D11Buffer, bytes: &[u8]) {
    unsafe {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if ctx
            .Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
            .is_ok()
        {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), mapped.pData.cast::<u8>(), bytes.len());
            ctx.Unmap(buf, 0);
        }
    }
}

fn create_structured_srv(
    device: &ID3D11Device,
    num_u32s: u32,
) -> Result<(ID3D11Buffer, ID3D11ShaderResourceView), String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: num_u32s.max(1) * 4,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
        StructureByteStride: 4,
    };
    let mut buf = None;
    unsafe {
        device
            .CreateBuffer(&desc, None, Some(&mut buf))
            .map_err(|e| format!("DX11 CreateBuffer(SRV) failed: {e}"))?;
    }
    let buf = buf.ok_or_else(|| "DX11 structured buffer null".to_string())?;
    let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D_SRV_DIMENSION_BUFFER,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Buffer: D3D11_BUFFER_SRV {
                Anonymous1: D3D11_BUFFER_SRV_0 { FirstElement: 0 },
                Anonymous2: D3D11_BUFFER_SRV_1 {
                    NumElements: num_u32s.max(1),
                },
            },
        },
    };
    let mut srv = None;
    unsafe {
        device
            .CreateShaderResourceView(&buf, Some(&srv_desc), Some(&mut srv))
            .map_err(|e| format!("DX11 CreateShaderResourceView failed: {e}"))?;
    }
    let srv = srv.ok_or_else(|| "DX11 SRV null".to_string())?;
    Ok((buf, srv))
}

fn create_static_buf(
    device: &ID3D11Device,
    bytes: &[u8],
    bind_flag: u32,
) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes.len() as u32,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flag,
        ..Default::default()
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: bytes.as_ptr().cast(),
        ..Default::default()
    };
    let mut out = None;
    unsafe {
        device
            .CreateBuffer(&desc, Some(&init), Some(&mut out))
            .map_err(|e| format!("DX11 CreateBuffer(static) failed: {e}"))?;
    }
    out.ok_or_else(|| "DX11 static buffer null".into())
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

    let hwnd = match win32::create_worker_host_window_legacy(x, y, width, height) {
        Ok(h) => h,
        Err(e) => {
            let _ = init_tx.send(Err(e));
            return;
        }
    };

    let init_res = (|| -> Result<_, String> {
        let sc_desc = DXGI_SWAP_CHAIN_DESC {
            BufferDesc: DXGI_MODE_DESC {
                Width: w_u32,
                Height: h_u32,
                RefreshRate: DXGI_RATIONAL {
                    Numerator: 60,
                    Denominator: 1,
                },
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ..Default::default()
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            OutputWindow: hwnd,
            Windowed: true.into(),
            SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
            ..Default::default()
        };

        let mut swap_chain: Option<IDXGISwapChain> = None;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        let levels = [D3D_FEATURE_LEVEL_11_0];

        unsafe {
            D3D11CreateDeviceAndSwapChain(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                windows::Win32::Foundation::HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&sc_desc),
                Some(&mut swap_chain),
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(|e| format!("D3D11CreateDeviceAndSwapChain failed: {e}"))?;
        }

        let swap_chain = swap_chain.ok_or("DX11 swap chain null")?;
        let device = device.ok_or("DX11 device null")?;
        let context = context.ok_or("DX11 context null")?;

        let back_buf: ID3D11Texture2D = unsafe {
            swap_chain
                .GetBuffer(0)
                .map_err(|e| format!("DX11 GetBuffer failed: {e}"))?
        };
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe {
            device
                .CreateRenderTargetView(&back_buf, None, Some(&mut rtv))
                .map_err(|e| format!("DX11 CreateRenderTargetView failed: {e}"))?;
        }
        let rtv = rtv.ok_or("DX11 RTV null")?;

        let depth_desc = D3D11_TEXTURE2D_DESC {
            Width: w_u32,
            Height: h_u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_D32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
            ..Default::default()
        };
        let mut depth_tex: Option<ID3D11Texture2D> = None;
        let mut dsv: Option<ID3D11DepthStencilView> = None;
        unsafe {
            device
                .CreateTexture2D(&depth_desc, None, Some(&mut depth_tex))
                .map_err(|e| format!("DX11 CreateTexture2D(Depth) failed: {e}"))?;
            let dt = depth_tex.as_ref().ok_or("DX11 depth tex null")?;
            let dsv_desc = D3D11_DEPTH_STENCIL_VIEW_DESC {
                Format: DXGI_FORMAT_D32_FLOAT,
                ViewDimension: D3D11_DSV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            device
                .CreateDepthStencilView(dt, Some(&dsv_desc), Some(&mut dsv))
                .map_err(|e| format!("DX11 CreateDepthStencilView failed: {e}"))?;
        }
        let dsv = dsv.ok_or("DX11 DSV null")?;

        let rast_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let mut rast_state: Option<ID3D11RasterizerState> = None;
        unsafe {
            device
                .CreateRasterizerState(&rast_desc, Some(&mut rast_state))
                .map_err(|e| format!("DX11 CreateRasterizerState failed: {e}"))?;
        }

        let vs_bc = compile_hlsl_blob(HLSL_SOURCE, "vs_main", "vs_5_0")?;
        let ps_shader_bc = compile_hlsl_blob(HLSL_SOURCE, "ps_shader", "ps_5_0")?;
        let ps_media_bc = compile_hlsl_blob(HLSL_SOURCE, "ps_media", "ps_5_0")?;
        let vs_3d_bc = compile_hlsl_blob(HLSL_3D_SOURCE, "vs_3d", "vs_5_0")?;
        let ps_3d_bc = compile_hlsl_blob(HLSL_3D_SOURCE, "ps_3d", "ps_5_0")?;

        let mut vs: Option<ID3D11VertexShader> = None;
        let mut ps_shader: Option<ID3D11PixelShader> = None;
        let mut ps_media: Option<ID3D11PixelShader> = None;
        let mut vs_3d: Option<ID3D11VertexShader> = None;
        let mut ps_3d: Option<ID3D11PixelShader> = None;
        let mut layout_3d: Option<ID3D11InputLayout> = None;

        let pos_name = CString::new("POSITION").unwrap();
        let nrm_name = CString::new("NORMAL").unwrap();
        let elements = [
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(pos_name.as_ptr().cast()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32B32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 0,
                InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(nrm_name.as_ptr().cast()),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32G32B32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 12,
                InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            },
        ];

        unsafe {
            device
                .CreateVertexShader(&vs_bc, None, Some(&mut vs))
                .map_err(|e| format!("DX11 CreateVertexShader failed: {e}"))?;
            device
                .CreatePixelShader(&ps_shader_bc, None, Some(&mut ps_shader))
                .map_err(|e| format!("DX11 CreatePixelShader(shader) failed: {e}"))?;
            device
                .CreatePixelShader(&ps_media_bc, None, Some(&mut ps_media))
                .map_err(|e| format!("DX11 CreatePixelShader(media) failed: {e}"))?;
            device
                .CreateVertexShader(&vs_3d_bc, None, Some(&mut vs_3d))
                .map_err(|e| format!("DX11 CreateVertexShader(3d) failed: {e}"))?;
            device
                .CreatePixelShader(&ps_3d_bc, None, Some(&mut ps_3d))
                .map_err(|e| format!("DX11 CreatePixelShader(3d) failed: {e}"))?;
            device
                .CreateInputLayout(&elements, &vs_3d_bc, Some(&mut layout_3d))
                .map_err(|e| format!("DX11 CreateInputLayout failed: {e}"))?;
        }

        let cb_2d = create_dynamic_cb(&device, 64)?;
        let cb_3d = create_dynamic_cb(&device, 256)?;
        let (_dummy_buf, dummy_srv) = create_structured_srv(&device, 16)?;

        let floor_verts: [OwpeVertex3D; 4] = [
            OwpeVertex3D { pos: [-7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [ 7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [ 7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [-7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
        ];
        let floor_indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
        let floor_vb = create_static_buf(
            &device,
            as_byte_slice(&floor_verts),
            D3D11_BIND_VERTEX_BUFFER.0 as u32,
        )?;
        let floor_ib = create_static_buf(
            &device,
            as_byte_slice(&floor_indices),
            D3D11_BIND_INDEX_BUFFER.0 as u32,
        )?;

        Ok((
            swap_chain,
            device,
            context,
            rtv,
            dsv,
            rast_state,
            vs.unwrap(),
            ps_shader.unwrap(),
            ps_media.unwrap(),
            vs_3d.unwrap(),
            ps_3d.unwrap(),
            layout_3d.unwrap(),
            cb_2d,
            cb_3d,
            dummy_srv,
            floor_vb,
            floor_ib,
        ))
    })();

    let (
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
        dummy_srv,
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

    let _ = PSTR::null();
    let vp = D3D11_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: w_u32 as f32,
        Height: h_u32 as f32,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    };

    let mut media_pair: Option<(ID3D11Buffer, ID3D11ShaderResourceView)> = None;
    let mut media_dims: (u32, u32) = (0, 0);
    let mut video_pipe: Option<VideoPipe> = None;
    let mut addon_ps: Option<ID3D11PixelShader> = None;
    let mut addon_vm: Option<OwpeSecureVm> = None;
    let mut addon_dll: Option<NativeDllAddon> = None;
    let mut dll_rgba_buf: Vec<u8> = Vec::new();
    let mut gpu_vb: Option<ID3D11Buffer> = None;
    let mut gpu_ib: Option<ID3D11Buffer> = None;
    let mut gpu_index_count: u32 = 0;
    let mut gpu_mesh_rev: u64 = 0;
    let mut smooth_mx: f32 = 0.5;
    let mut smooth_my: f32 = 0.5;
    let mut addon_uniforms: [f32; 4] = [0.0; 4];
    let mut loaded_source = String::new();
    let mut sim_time: f32 = 0.0;
    let mut last_tick = Instant::now();
    let mut needs_static_redraw = true;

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
            addon_ps = None;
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
                        if let Ok((buf, srv)) = create_structured_srv(&device, (raw.len() / 4) as u32) {
                            update_dynamic_buf(&context, &buf, &raw);
                            media_pair = Some((buf, srv));
                            media_dims = (iw, ih);
                        }
                    }
                }
                WallpaperKind::Video => {
                    if let Ok(pipe) = VideoPipe::spawn(&item.source, w_u32, h_u32, fps) {
                        if let Ok((buf, srv)) =
                            create_structured_srv(&device, (pipe.frame_buf.len() / 4) as u32)
                        {
                            media_dims = (pipe.width, pipe.height);
                            media_pair = Some((buf, srv));
                            video_pipe = Some(pipe);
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
                                    let aspect = (w_u32 as f32 / h_u32.max(1) as f32).clamp(0.5, 3.0);
                                    let dw = ((720.0 * aspect).round() as u32).clamp(480, 1600) & !1;
                                    let dh = 720u32;
                                    if let Ok((buf, srv)) = create_structured_srv(&device, dw * dh) {
                                        dll_rgba_buf = vec![0u8; (dw * dh * 4) as usize];
                                        media_dims = (dw, dh);
                                        media_pair = Some((buf, srv));
                                        addon_dll = Some(dll);
                                    }
                                }
                            }
                        }
                        if addon_dll.is_none() {
                            if let Some(sp) = spec.script_path.as_deref() {
                                if let Ok(vm) = OwpeSecureVm::load_from_file(sp, &spec.permissions) {
                                    addon_vm = Some(vm);
                                }
                            }
                            if let Some(shp) = spec.shader_path.as_deref() {
                                if let Ok(raw_shader) = std::fs::read_to_string(shp) {
                                    let user_hlsl = if shp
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
                                        let full = format!("{ADDON_HLSL_PRELUDE}\n{user_hlsl}");
                                        if let Ok(bc) = compile_hlsl_blob(&full, "ps_addon", "ps_5_0") {
                                            let mut ps_out = None;
                                            unsafe {
                                                if device
                                                    .CreatePixelShader(&bc, None, Some(&mut ps_out))
                                                    .is_ok()
                                                {
                                                    addon_ps = ps_out;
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

        if paused && !needs_static_redraw {
            thread::sleep(Duration::from_millis(80));
            last_tick = Instant::now();
            continue;
        }
        if item.kind == WallpaperKind::Image && !needs_static_redraw {
            thread::sleep(Duration::from_millis(120));
            continue;
        }

        let frame_start = Instant::now();
        let dt = last_tick.elapsed().as_secs_f32().min(0.05);
        last_tick = frame_start;
        if !paused {
            sim_time += dt * params.speed.clamp(0.05, 3.0);
        }

        let mut render_gpu_3d = false;
        let mut mesh_cb_data: Option<Scene3DCb> = None;
        let mut floor_cb_data: Option<Scene3DCb> = None;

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
                            let v_bytes =
                                (view.vertex_count as usize) * std::mem::size_of::<OwpeVertex3D>();
                            let i_bytes = (view.index_count as usize) * std::mem::size_of::<u32>();
                            let v_slice = unsafe {
                                std::slice::from_raw_parts(view.vertices_ptr.cast::<u8>(), v_bytes)
                            };
                            let i_slice = unsafe {
                                std::slice::from_raw_parts(view.indices_ptr.cast::<u8>(), i_bytes)
                            };
                            if let (Ok(vb), Ok(ib)) = (
                                create_static_buf(&device, v_slice, D3D11_BIND_VERTEX_BUFFER.0 as u32),
                                create_static_buf(&device, i_slice, D3D11_BIND_INDEX_BUFFER.0 as u32),
                            ) {
                                gpu_vb = Some(vb);
                                gpu_ib = Some(ib);
                                gpu_index_count = view.index_count;
                                gpu_mesh_rev = view.revision;
                            }
                        }
                    }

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
                } else if let Some((buf, _)) = media_pair.as_ref() {
                    dll.render_rgba(&frame_ctx, &mut dll_rgba_buf);
                    update_dynamic_buf(&context, buf, &dll_rgba_buf);
                }
            } else if let Some(vm) = addon_vm.as_ref() {
                if let Ok(vals) = vm.eval_frame(sim_time, dt, params.speed, params.density, params.custom) {
                    addon_uniforms = vals;
                }
            }
        }

        if item.kind == WallpaperKind::Video && !paused {
            if let (Some(pipe), Some((buf, _))) = (video_pipe.as_mut(), media_pair.as_ref()) {
                if pipe.read_next_frame() {
                    update_dynamic_buf(&context, buf, &pipe.frame_buf);
                }
            }
        }

        unsafe {
            context.RSSetViewports(Some(&[vp]));
            if let Some(rs) = rast_state.as_ref() {
                context.RSSetState(rs);
            }
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);

            if render_gpu_3d {
                let (bg_rgb, _, _, _, _, _) =
                    resolve_3d_scene_colors(params.palette_index(), &params.asset_path);
                let clear_col = [bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0];
                context.OMSetRenderTargets(Some(&[Some(rtv.clone())]), &dsv);
                context.ClearRenderTargetView(&rtv, &clear_col);
                context.ClearDepthStencilView(&dsv, D3D11_CLEAR_DEPTH.0 as u32, 1.0, 0);
                context.IASetInputLayout(&layout_3d);
                context.VSSetShader(&vs_3d, None);
                context.PSSetShader(&ps_3d, None);

                let stride = std::mem::size_of::<OwpeVertex3D>() as u32;
                let offset = 0u32;

                if let Some(fcb) = floor_cb_data.as_ref() {
                    update_dynamic_buf(&context, &cb_3d, as_byte_slice(fcb));
                    context.VSSetConstantBuffers(0, Some(&[Some(cb_3d.clone())]));
                    context.PSSetConstantBuffers(0, Some(&[Some(cb_3d.clone())]));
                    context.IASetVertexBuffers(0, 1, Some(&Some(floor_vb.clone())), Some(&stride), Some(&offset));
                    context.IASetIndexBuffer(&floor_ib, DXGI_FORMAT_R32_UINT, 0);
                    context.DrawIndexed(6, 0, 0);
                }
                if let (Some(mcb), Some(vb), Some(ib)) =
                    (mesh_cb_data.as_ref(), gpu_vb.as_ref(), gpu_ib.as_ref())
                {
                    update_dynamic_buf(&context, &cb_3d, as_byte_slice(mcb));
                    context.VSSetConstantBuffers(0, Some(&[Some(cb_3d.clone())]));
                    context.PSSetConstantBuffers(0, Some(&[Some(cb_3d.clone())]));
                    context.IASetVertexBuffers(0, 1, Some(&Some(vb.clone())), Some(&stride), Some(&offset));
                    context.IASetIndexBuffer(ib, DXGI_FORMAT_R32_UINT, 0);
                    context.DrawIndexed(gpu_index_count, 0, 0);
                }
            } else {
                let clear_col = [0.086, 0.086, 0.078, 1.0];
                context.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
                context.ClearRenderTargetView(&rtv, &clear_col);
                context.IASetInputLayout(None);
                context.VSSetShader(&vs, None);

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
                context.PSSetShader(active_ps, None);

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
                update_dynamic_buf(&context, &cb_2d, as_byte_slice(&constants));
                context.PSSetConstantBuffers(0, Some(&[Some(cb_2d.clone())]));
                let srv = media_pair.as_ref().map(|(_, s)| s).unwrap_or(&dummy_srv);
                context.PSSetShaderResources(0, Some(&[Some(srv.clone())]));
                context.Draw(3, 0);
            }

            let _ = swap_chain.Present(1, DXGI_PRESENT(0));
        }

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
