use std::ffi::CString;
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use owpe_sdk::{OwpeFrameContext, OwpeVertex3D};
use siftgl::{
    BlendFactor, Buffer, BufferDesc, Capability, ClearColor, ClearMask, ContextDesc, DataType,
    GlContext, IndexType, PrimitiveMode, Program, Texture, Texture2DDesc, VertexArray,
    VertexAttribDesc, Viewport,
};
use windows::core::PCSTR;
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows::Win32::Graphics::OpenGL::{
    wglCreateContext, wglDeleteContext, wglGetProcAddress, wglMakeCurrent, ChoosePixelFormat,
    SetPixelFormat, SwapBuffers, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW, PFD_MAIN_PLANE,
    PFD_SUPPORT_OPENGL, PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress, LoadLibraryA};

use crate::clock_overlay::ClockRasterizer;
use crate::config::{WallpaperItem, WallpaperKind, WallpaperParams};
use crate::dx12_engine::{
    as_byte_slice, mat4_look_at_rh, mat4_mul, mat4_perspective_rh, mat4_rot_x, mat4_rot_y,
    resolve_3d_scene_colors, shader_index, AddonRuntimeSpec, VideoPipe, WorkerMsg,
};
use crate::osavm::{NativeDllAddon, OwpeSecureVm};
use crate::win32;

const GL_VS_FULLSCREEN: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 p = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    gl_Position = vec4(p, 0.0, 1.0);
    v_uv = vec2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
}
"#;

const GL_FS_SHADER: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 fragColor;

uniform float u_time;
uniform vec2  u_res;
uniform float u_density;
uniform int   u_palette;
uniform int   u_shader;

void get_palette(int idx, out vec3 bg, out vec3 fg, out vec3 muted, out vec3 accent) {
    if (idx == 1) {
        bg = vec3(0.949, 0.937, 0.910); fg = vec3(0.106, 0.102, 0.094);
        muted = vec3(0.812, 0.788, 0.737); accent = vec3(0.851, 0.263, 0.149);
    } else if (idx == 2) {
        bg = vec3(0.078, 0.098, 0.122); fg = vec3(0.863, 0.890, 0.918);
        muted = vec3(0.165, 0.212, 0.259); accent = vec3(0.878, 0.478, 0.247);
    } else if (idx == 3) {
        bg = vec3(0.071, 0.067, 0.055); fg = vec3(0.941, 0.706, 0.294);
        muted = vec3(0.200, 0.173, 0.118); accent = vec3(0.910, 0.416, 0.173);
    } else if (idx == 4) {
        bg = vec3(0.082, 0.102, 0.086); fg = vec3(0.847, 0.878, 0.835);
        muted = vec3(0.169, 0.212, 0.180); accent = vec3(0.788, 0.416, 0.231);
    } else {
        bg = vec3(0.086, 0.086, 0.078); fg = vec3(0.902, 0.886, 0.847);
        muted = vec3(0.239, 0.231, 0.212); accent = vec3(0.851, 0.263, 0.149);
    }
}

float hash21(vec2 p) {
    ivec2 ip = ivec2(floor(p + 0.5));
    uint n = uint(ip.x * 374761393 + ip.y * 668265263);
    n = (n ^ (n >> 13u)) * 1274126177u;
    n = n ^ (n >> 16u);
    return float(n & 0x00FFFFFFu) / 16777216.0;
}

float noise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = p - i;
    vec2 u = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + vec2(1.0, 0.0));
    float c = hash21(i + vec2(0.0, 1.0));
    float d = hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

float fbm(vec2 p, float t) {
    float v = 0.0, amp = 0.55, freq = 1.0;
    for (int i = 0; i < 4; i++) {
        v += amp * noise2(p * freq + vec2(t * 0.12 * float(i + 1), -t * 0.08 * float(i + 1)));
        freq *= 2.03;
        amp *= 0.48;
    }
    return v;
}

void main() {
    vec3 bg, fg, muted, accent;
    get_palette(u_palette, bg, fg, muted, accent);
    vec2 px = vec2(v_uv.x * u_res.x, v_uv.y * u_res.y);
    float t = u_time;
    vec3 col = bg;

    if (u_shader == 1) {
        vec2 aspect = vec2(u_res.x / max(u_res.y, 1.0), 1.0);
        vec2 p = (v_uv - 0.5) * aspect;
        float ang = -0.35 + sin(t * 0.18) * 0.22;
        float cs = cos(ang), sn = sin(ang);
        vec2 rp = vec2(p.x * cs - p.y * sn, p.x * sn + p.y * cs);
        float band = fract(rp.y * (6.0 + u_density * 10.0) + t * 0.06);
        float louver = smoothstep(0.02, 0.06, band) * (1.0 - smoothstep(0.42, 0.46, band));
        col = mix(col, fg, louver * 0.10);
        vec2 dialC = vec2(0.22 * aspect.x, 0.02);
        float rad = 0.26;
        col = mix(col, muted, (1.0 - smoothstep(0.0, 0.0025, abs(length(p - dialC) - rad))) * 0.7);
        vec2 sunP = dialC + vec2(cos(t * 0.25), sin(t * 0.25)) * rad;
        col = mix(col, accent, 1.0 - smoothstep(0.009, 0.013, length(p - sunP)));
    } else if (u_shader == 2) {
        vec2 g = abs(fract(v_uv * vec2(10.0, 8.0) - 0.5) - 0.5);
        col = mix(col, muted, (1.0 - smoothstep(0.0, 0.012, min(g.x, g.y))) * 0.35);
        float freq = 3.0 + u_density * 5.0;
        float wy = 0.5 + sin(v_uv.x * 6.28318 * freq + t * 1.9) * 0.14 * cos(v_uv.x * 6.28318 * 1.5 - t * 0.55);
        float d = abs(v_uv.y - wy);
        col = mix(col, fg, clamp(exp(-d * 210.0) + exp(-d * 45.0) * 0.25, 0.0, 1.0));
        float wy2 = 0.5 + cos(v_uv.x * 6.28318 * (freq * 0.5 + 1.0) - t * 1.3) * 0.09 * sin(v_uv.x * 6.28318 * 2.0 + t * 0.7);
        float d2 = abs(v_uv.y - wy2);
        col = mix(col, accent, clamp(exp(-d2 * 240.0) + exp(-d2 * 60.0) * 0.2, 0.0, 1.0) * 0.85);
    } else if (u_shader == 3) {
        if (v_uv.y > 0.64) col = mix(col, muted, 0.20);
        float cols = 22.0 + u_density * 38.0;
        vec2 st = v_uv * vec2(cols, cols * 0.18);
        float cid = floor(st.x);
        float spd = 0.45 + hash21(vec2(cid, 3.1)) * 0.9;
        float ys = st.y - t * spd - hash21(vec2(cid, 7.7)) * 10.0;
        float cy = floor(ys);
        vec2 f = vec2(st.x - cid - 0.5, ys - cy);
        float dx = f.x - (hash21(vec2(cid, cy)) - 0.5) * 0.55;
        float drop = 1.0 - smoothstep(0.08, 0.16, length(vec2(dx * 1.4, (f.y - 0.85) * 5.0)));
        float tail = (1.0 - smoothstep(0.0, 0.045, abs(dx))) * smoothstep(0.15, 0.85, f.y) * step(f.y, 0.86);
        bool isAcc = hash21(vec2(cid, cy + 19.0)) > 0.84;
        col = mix(col, fg, tail * 0.28);
        col = mix(col, isAcc ? accent : fg, drop * (isAcc ? 0.85 : 0.6));
    } else if (u_shader == 4) {
        vec2 aspect = vec2(u_res.x / max(u_res.y, 1.0), 1.0);
        vec2 p = (v_uv - 0.5) * aspect;
        float r = length(p);
        col = mix(col, accent, 1.0 - smoothstep(0.008, 0.011, r));
        int rings = 4 + int(u_density * 4.0);
        for (int i = 1; i <= 8; i++) {
            if (i > rings) break;
            float ri = (0.41 * float(i)) / float(rings);
            col = mix(col, muted, (1.0 - smoothstep(0.0, 0.0018, abs(r - ri))) * 0.65);
            float ang = t * (0.65 / (float(i) * 0.55 + 0.4)) + float(i) * 1.4;
            vec2 bp = vec2(cos(ang), sin(ang)) * ri;
            col = mix(col, (i == rings) ? accent : fg, 1.0 - smoothstep(0.006, 0.009, length(p - bp)));
        }
    } else if (u_shader == 5) {
        float spacing = max(24.0, 56.0 - u_density * 26.0);
        vec2 cell = floor(px / spacing);
        vec2 center = (cell + 0.5) * spacing;
        vec2 local = px - center;
        vec2 n = center / max(u_res, vec2(1.0));
        float angle = sin(n.x * 5.2 + t * 0.8) * cos(n.y * 4.1 - t * 0.6) * 3.14159;
        vec2 dir = vec2(cos(angle), sin(angle));
        float hl = spacing * 0.38;
        float dist = length(local - dir * clamp(dot(local, dir), -hl, hl));
        float emph = abs(sin(angle));
        float needle = 1.0 - smoothstep(0.5, 1.4, dist);
        col = mix(col, (emph > 0.92) ? accent : fg, needle * ((emph > 0.92) ? 0.92 : (0.35 + emph * 0.35)));
    } else {
        vec2 g = abs(fract(px / 96.0 - 0.5) - 0.5) * 96.0;
        col = mix(col, muted, (1.0 - smoothstep(0.0, 1.2, min(g.x, g.y))) * 0.22);
        float levels = 7.0 + u_density * 10.0;
        float h = fbm(px * 0.0026, t) * levels;
        float f = abs(fract(h - 0.5) - 0.5);
        float lineMask = 1.0 - smoothstep(0.0, max(fwidth(h), 0.001) * 1.45, f);
        float maj = abs(fract(h / 3.0 - 0.5) - 0.5);
        float majMask = 1.0 - smoothstep(0.0, max(fwidth(h / 3.0), 0.001) * 1.8, maj);
        col = mix(col, fg, lineMask * 0.34);
        col = mix(col, accent, majMask * 0.88);
    }

    fragColor = vec4(col, 1.0);
}
"#;

const GL_FS_MEDIA: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 fragColor;
uniform sampler2D u_tex;
uniform vec2 u_res;
uniform vec2 u_media;
uniform int  u_fit;

void main() {
    if (u_media.x < 1.0 || u_media.y < 1.0) {
        fragColor = vec4(0.086, 0.086, 0.078, 1.0);
        return;
    }
    vec2 uv = v_uv;
    float sa = u_res.x / max(u_res.y, 1.0);
    float ma = u_media.x / max(u_media.y, 1.0);
    if (u_fit == 0) {
        if (sa > ma) uv.y = (uv.y - 0.5) * (ma / sa) + 0.5;
        else uv.x = (uv.x - 0.5) * (sa / ma) + 0.5;
    } else if (u_fit == 1) {
        if (sa > ma) uv.x = (uv.x - 0.5) * (sa / ma) + 0.5;
        else uv.y = (uv.y - 0.5) * (ma / sa) + 0.5;
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            fragColor = vec4(0.086, 0.086, 0.078, 1.0);
            return;
        }
    }
    fragColor = texture(u_tex, clamp(uv, 0.0, 1.0));
}
"#;

const GL_VS_3D: &str = r#"#version 330 core
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_nrm;
uniform mat4 u_mvp;
uniform mat4 u_model;
out vec3 v_world_pos;
out vec3 v_world_nrm;
void main() {
    vec4 wp = u_model * vec4(a_pos, 1.0);
    v_world_pos = wp.xyz;
    v_world_nrm = normalize(mat3(u_model) * a_nrm);
    gl_Position = u_mvp * vec4(a_pos, 1.0);
}
"#;

const GL_FS_3D: &str = r#"#version 330 core
in vec3 v_world_pos;
in vec3 v_world_nrm;
out vec4 fragColor;
uniform vec4 u_cam_pos;
uniform vec4 u_base_col;
uniform vec4 u_rim_col;
uniform vec4 u_bg_col;

void main() {
    if (u_bg_col.a > 0.5) {
        vec2 p = v_world_pos.xz * 2.2;
        vec2 grid = abs(fract(p - 0.5) - 0.5) / max(fwidth(p), 0.0005);
        float line_alpha = 1.0 - min(min(grid.x, grid.y), 1.0);
        float dist = length(v_world_pos.xz);
        float fade = exp(-dist * dist * 0.14);
        float shadow = exp(-dist * dist * 1.4) * 0.35;
        vec3 col = u_bg_col.rgb * (1.0 - shadow);
        col = mix(col, mix(u_bg_col.rgb, u_base_col.rgb, 0.32), line_alpha * fade * 0.65);
        fragColor = vec4(col, 1.0);
        return;
    }
    vec3 N = normalize(v_world_nrm);
    if (!gl_FrontFacing) N = -N;
    vec3 V = normalize(u_cam_pos.xyz - v_world_pos);
    vec3 L_key = normalize(vec3(0.55, 0.78, 0.52));
    vec3 L_fill = normalize(vec3(-0.65, 0.25, 0.35));
    vec3 L_rim = normalize(vec3(-0.45, 0.55, -0.75));
    float diff_key = max(dot(N, L_key), 0.0);
    float diff_fill = max(dot(N, L_fill), 0.0) * 0.26;
    float hemi = 0.16 + 0.18 * (N.y * 0.5 + 0.5);
    vec3 H = normalize(L_key + V);
    float spec = pow(max(dot(N, H), 0.0), 42.0) * (0.48 + 0.25 * u_rim_col.a);
    float fresnel = pow(1.0 - clamp(dot(N, V), 0.0, 1.0), 3.2);
    float rim = fresnel * (0.35 + 0.65 * max(dot(N, L_rim), 0.0));
    vec3 col = u_base_col.rgb * (hemi + diff_key * 0.84 + diff_fill)
             + u_rim_col.rgb * rim * 0.92
             + vec3(1.0, 0.98, 0.95) * spec;
    col = col / (col + vec3(0.18)) * 1.15;
    fragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
}
"#;

fn mat4_col_major(m: [[f32; 4]; 4]) -> [f32; 16] {
    [
        m[0][0], m[1][0], m[2][0], m[3][0],
        m[0][1], m[1][1], m[2][1], m[3][1],
        m[0][2], m[1][2], m[2][2], m[3][2],
        m[0][3], m[1][3], m[2][3], m[3][3],
    ]
}

fn set_u_f32(prog: &Program, name: &str, v: f32) {
    if let Ok(Some(loc)) = prog.uniform_location(name) {
        prog.set_f32(loc, v);
    }
}
fn set_u_i32(prog: &Program, name: &str, v: i32) {
    if let Ok(Some(loc)) = prog.uniform_location(name) {
        prog.set_i32(loc, v);
    }
}
fn set_u_vec2(prog: &Program, name: &str, v: [f32; 2]) {
    if let Ok(Some(loc)) = prog.uniform_location(name) {
        prog.set_vec2(loc, v);
    }
}
fn set_u_vec4(prog: &Program, name: &str, v: [f32; 4]) {
    if let Ok(Some(loc)) = prog.uniform_location(name) {
        prog.set_vec4(loc, v);
    }
}
fn set_u_mat4(prog: &Program, name: &str, m: &[f32; 16]) {
    if let Ok(Some(loc)) = prog.uniform_location(name) {
        prog.set_mat4(loc, m, false);
    }
}

fn build_mesh_vao(
    gl: &GlContext,
    v_bytes: &[u8],
    i_bytes: &[u8],
) -> Result<(VertexArray, Buffer, Buffer), String> {
    let vao = VertexArray::new(gl).map_err(|e| format!("siftgl VertexArray::new: {e}"))?;
    let vbo = Buffer::new(gl, &BufferDesc::vertex(v_bytes.len()))
        .map_err(|e| format!("siftgl Buffer::new(VBO): {e}"))?;
    vbo.write_bytes(0, v_bytes)
        .map_err(|e| format!("siftgl VBO write: {e}"))?;
    let ebo = Buffer::new(gl, &BufferDesc::index(i_bytes.len()))
        .map_err(|e| format!("siftgl Buffer::new(EBO): {e}"))?;
    ebo.write_bytes(0, i_bytes)
        .map_err(|e| format!("siftgl EBO write: {e}"))?;

    vao.set_attrib_pointer(
        &vbo,
        &VertexAttribDesc {
            location: 0,
            components: 3,
            data_type: DataType::F32,
            normalized: false,
            stride: 24,
            offset: 0,
        },
    )
    .map_err(|e| format!("siftgl attrib 0: {e}"))?;
    vao.set_attrib_pointer(
        &vbo,
        &VertexAttribDesc {
            location: 1,
            components: 3,
            data_type: DataType::F32,
            normalized: false,
            stride: 24,
            offset: 12,
        },
    )
    .map_err(|e| format!("siftgl attrib 1: {e}"))?;
    vao.set_index_buffer(&ebo)
        .map_err(|e| format!("siftgl set_index_buffer: {e}"))?;
    Ok((vao, vbo, ebo))
}

#[allow(clippy::too_many_arguments)]
pub fn run_gl_worker(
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
        unsafe {
            let hdc = GetDC(Some(hwnd));
            if hdc.0.is_null() {
                return Err("OpenGL GetDC failed".into());
            }
            let pfd = PIXELFORMATDESCRIPTOR {
                nSize: std::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                nVersion: 1,
                dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                iPixelType: PFD_TYPE_RGBA,
                cColorBits: 32,
                cDepthBits: 24,
                iLayerType: PFD_MAIN_PLANE.0 as u8,
                ..Default::default()
            };
            let pf = ChoosePixelFormat(hdc, &pfd);
            if pf == 0 {
                return Err("OpenGL ChoosePixelFormat failed".into());
            }
            SetPixelFormat(hdc, pf, &pfd).map_err(|e| format!("SetPixelFormat failed: {e}"))?;
            let hglrc =
                wglCreateContext(hdc).map_err(|e| format!("wglCreateContext failed: {e}"))?;
            wglMakeCurrent(hdc, hglrc).map_err(|e| format!("wglMakeCurrent failed: {e}"))?;

            let ogl_name = CString::new("opengl32.dll").unwrap();
            let ogl_mod = GetModuleHandleA(PCSTR(ogl_name.as_ptr().cast()))
                .or_else(|_| LoadLibraryA(PCSTR(ogl_name.as_ptr().cast())))
                .ok();

            let gl = GlContext::from_loader(
                |name| {
                    let c = match CString::new(name) {
                        Ok(c) => c,
                        Err(_) => return std::ptr::null(),
                    };
                    if let Some(p) = wglGetProcAddress(PCSTR(c.as_ptr().cast())) {
                        return p as *const std::ffi::c_void;
                    }
                    if let Some(m) = ogl_mod {
                        if let Some(p) = GetProcAddress(m, PCSTR(c.as_ptr().cast())) {
                            return p as *const std::ffi::c_void;
                        }
                    }
                    std::ptr::null()
                },
                &ContextDesc::default(),
            )
            .map_err(|e| format!("siftgl GlContext::from_loader failed: {e}"))?;

            let prog_shader = Program::from_vertex_fragment(&gl, GL_VS_FULLSCREEN, GL_FS_SHADER)
                .map_err(|e| format!("siftgl shader program: {e}"))?;
            let prog_media = Program::from_vertex_fragment(&gl, GL_VS_FULLSCREEN, GL_FS_MEDIA)
                .map_err(|e| format!("siftgl media program: {e}"))?;
            let prog_3d = Program::from_vertex_fragment(&gl, GL_VS_3D, GL_FS_3D)
                .map_err(|e| format!("siftgl 3D program: {e}"))?;
            let vao_empty =
                VertexArray::new(&gl).map_err(|e| format!("siftgl vao_empty: {e}"))?;

            let floor_verts: [OwpeVertex3D; 4] = [
                OwpeVertex3D { pos: [-7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
                OwpeVertex3D { pos: [ 7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
                OwpeVertex3D { pos: [ 7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
                OwpeVertex3D { pos: [-7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
            ];
            let floor_indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
            let (floor_vao, _floor_vbo, _floor_ebo) = build_mesh_vao(
                &gl,
                as_byte_slice(&floor_verts),
                as_byte_slice(&floor_indices),
            )?;

            Ok((
                hdc,
                hglrc,
                gl,
                prog_shader,
                prog_media,
                prog_3d,
                vao_empty,
                floor_vao,
                _floor_vbo,
                _floor_ebo,
            ))
        }
    })();

    let (
        hdc,
        hglrc,
        gl,
        prog_shader,
        prog_media,
        prog_3d,
        vao_empty,
        floor_vao,
        _floor_vbo,
        _floor_ebo,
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

    let mut tex_media: Option<Texture> = None;
    let mut media_dims: (u32, u32) = (0, 0);
    let mut video_pipe: Option<VideoPipe> = None;
    let mut addon_dll: Option<NativeDllAddon> = None;
    let mut addon_vm: Option<OwpeSecureVm> = None;
    let mut addon_prog: Option<Program> = None;
    let mut addon_uniforms: [f32; 4] = [0.0; 4];
    let mut dll_rgba_buf: Vec<u8> = Vec::new();
    let mut mesh_gpu: Option<(VertexArray, Buffer, Buffer)> = None;
    let mut mesh_index_count: u32 = 0;
    let mut mesh_rev: u64 = 0;
    let mut smooth_mx: f32 = 0.5;
    let mut smooth_my: f32 = 0.5;
    let mut loaded_source = String::new();
    let mut sim_time: f32 = 0.0;
    let mut last_tick = Instant::now();
    let mut needs_static_redraw = true;
    let mut clock_raster = ClockRasterizer::new(w_u32, h_u32);
    let mut clock_tex: Option<Texture> = None;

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
            tex_media = None;
            media_dims = (0, 0);
            addon_dll = None;
            addon_vm = None;
            addon_prog = None;
            addon_uniforms = [0.0; 4];
            mesh_gpu = None;
            mesh_index_count = 0;
            mesh_rev = 0;
            needs_static_redraw = true;

            match item.kind {
                WallpaperKind::Image => {
                    if let Ok(img) = image::open(&item.source) {
                        let rgba = img.to_rgba8();
                        let (iw, ih) = rgba.dimensions();
                        if let Ok(tex) =
                            Texture::new_2d(&gl, &Texture2DDesc::rgba8(iw, ih), Some(rgba.as_raw()))
                        {
                            tex_media = Some(tex);
                            media_dims = (iw, ih);
                        }
                    }
                }
                WallpaperKind::Video => {
                    let target_w = w_u32.min(1920);
                    let target_h = h_u32.min(1080);
                    if let Ok(mut vp) = VideoPipe::spawn(&item.source, target_w, target_h, fps) {
                        let _ = vp.read_next_frame();
                        if let Ok(tex) = Texture::new_2d(
                            &gl,
                            &Texture2DDesc::rgba8(vp.width, vp.height),
                            Some(&vp.frame_buf),
                        ) {
                            media_dims = (vp.width, vp.height);
                            tex_media = Some(tex);
                            video_pipe = Some(vp);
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
                                    if let Ok(tex) = Texture::new_2d(
                                        &gl,
                                        &Texture2DDesc::rgba8(dw, dh),
                                        Some(&dll_rgba_buf),
                                    ) {
                                        tex_media = Some(tex);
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
                                if shp
                                    .extension()
                                    .and_then(|e| e.to_str())
                                    .map(|e| e.eq_ignore_ascii_case("owsl"))
                                    .unwrap_or(false)
                                {
                                    if let Ok(raw) = std::fs::read_to_string(shp) {
                                        if let Ok(compiled) = owpe_sl::compile_owsl(&raw) {
                                            if let Ok(prog) = Program::from_vertex_fragment(
                                                &gl,
                                                GL_VS_FULLSCREEN,
                                                &compiled.glsl330,
                                            ) {
                                                addon_prog = Some(prog);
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
            if clock_tex.is_none() {
                clock_tex = Texture::new_2d(&gl, &Texture2DDesc::rgba8(w_u32, h_u32), Some(bytes)).ok();
            } else if clock_changed {
                if let Some(ctex) = clock_tex.as_ref() {
                    let _ = ctex.upload_sub_2d(
                        0,
                        0,
                        w_u32,
                        h_u32,
                        siftgl::PixelFormat::Rgba,
                        siftgl::PixelType::U8,
                        bytes,
                    );
                }
            }
        } else {
            clock_tex = None;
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

        let mut render_3d = false;
        let mut cam_pos = [0.0f32, 0.35, 3.2];
        let mut mvp_mesh_arr = [0.0f32; 16];
        let mut model_mesh_arr = [0.0f32; 16];
        let mut mvp_floor_arr = [0.0f32; 16];
        let mut model_floor_arr = [0.0f32; 16];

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
                        if view.revision != mesh_rev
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
                            if let Ok(bundle) = build_mesh_vao(&gl, v_slice, i_slice) {
                                mesh_gpu = Some(bundle);
                                mesh_index_count = view.index_count;
                                mesh_rev = view.revision;
                            }
                        }
                    }

                    let follow = (dt * 6.0).clamp(0.05, 0.35);
                    smooth_mx += (mx - smooth_mx) * follow;
                    smooth_my += (my - smooth_my) * follow;
                    let (_, _, _, spin_mul, bob_amp, audio_ok) =
                        resolve_3d_scene_colors(params.palette_index(), &params.asset_path);
                    let (_, audio_bass) = if audio_ok {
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
                    let yaw = sim_time * 0.42 + (smooth_mx - 0.5) * 2.5;
                    let pitch = 0.22 + (smooth_my - 0.5) * 1.1;
                    cam_pos = [0.0, 0.35, params.custom.clamp(1.8, 5.5)];
                    let aspect = w_u32 as f32 / h_u32.max(1) as f32;
                    let proj = mat4_perspective_rh(45.0_f32.to_radians(), aspect, 0.1, 80.0);
                    let view_m = mat4_look_at_rh(cam_pos, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
                    let vp_m = mat4_mul(proj, view_m);
                    let mut model_mesh = mat4_mul(mat4_rot_x(pitch), mat4_rot_y(yaw * spin_mul));
                    for r in 0..3 {
                        for c in 0..3 {
                            model_mesh[r][c] *= pulse_scale;
                        }
                    }
                    model_mesh[1][3] += bob_y;
                    let model_floor = mat4_rot_y(yaw * 0.25);

                    mvp_mesh_arr = mat4_col_major(mat4_mul(vp_m, model_mesh));
                    model_mesh_arr = mat4_col_major(model_mesh);
                    mvp_floor_arr = mat4_col_major(mat4_mul(vp_m, model_floor));
                    model_floor_arr = mat4_col_major(model_floor);
                    render_3d = mesh_gpu.is_some() && mesh_index_count > 0;
                } else if let Some(tex) = tex_media.as_ref() {
                    dll.render_rgba(&frame_ctx, &mut dll_rgba_buf);
                    let _ = tex.upload_sub_2d(
                        0,
                        0,
                        media_dims.0,
                        media_dims.1,
                        siftgl::PixelFormat::Rgba,
                        siftgl::PixelType::U8,
                        &dll_rgba_buf,
                    );
                }
            } else if let Some(vm) = addon_vm.as_ref() {
                if let Ok(vals) = vm.eval_frame(sim_time, dt, params.speed, params.density, params.custom) {
                    addon_uniforms = vals;
                }
            }
        }

        if item.kind == WallpaperKind::Video && !paused {
            if let (Some(pipe), Some(tex)) = (video_pipe.as_mut(), tex_media.as_ref()) {
                if pipe.read_next_frame() {
                    let _ = tex.upload_sub_2d(
                        0,
                        0,
                        pipe.width,
                        pipe.height,
                        siftgl::PixelFormat::Rgba,
                        siftgl::PixelType::U8,
                        &pipe.frame_buf,
                    );
                }
            }
        }

        let _ = gl.set_viewport(Viewport {
            x: 0,
            y: 0,
            width: w_u32,
            height: h_u32,
        });

        if render_3d {
            let (bg_rgb, base_rgb, rim_rgb, _, _, audio_ok) =
                resolve_3d_scene_colors(params.palette_index(), &params.asset_path);
            let (audio_lvl, _) = if audio_ok {
                crate::audio::current_level()
            } else {
                (0.0, 0.0)
            };
            gl.enable(Capability::DepthTest);
            gl.set_clear_color(ClearColor {
                r: bg_rgb[0],
                g: bg_rgb[1],
                b: bg_rgb[2],
                a: 1.0,
            });
            gl.clear(ClearMask::COLOR | ClearMask::DEPTH);
            prog_3d.bind();

            set_u_vec4(&prog_3d, "u_cam_pos", [cam_pos[0], cam_pos[1], cam_pos[2], sim_time]);
            set_u_vec4(&prog_3d, "u_base_col", [base_rgb[0], base_rgb[1], base_rgb[2], 0.0]);
            set_u_vec4(
                &prog_3d,
                "u_rim_col",
                [
                    rim_rgb[0],
                    rim_rgb[1],
                    rim_rgb[2],
                    (params.density + audio_lvl * 0.65).clamp(0.0, 1.5),
                ],
            );

            // Floor
            set_u_vec4(&prog_3d, "u_bg_col", [bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0]);
            set_u_mat4(&prog_3d, "u_mvp", &mvp_floor_arr);
            set_u_mat4(&prog_3d, "u_model", &model_floor_arr);
            floor_vao.bind();
            let _ = gl.draw_elements(PrimitiveMode::Triangles, 6, IndexType::U32, 0);

            // 3D Mesh
            if let Some((vao, _, _)) = mesh_gpu.as_ref() {
                set_u_vec4(&prog_3d, "u_bg_col", [bg_rgb[0], bg_rgb[1], bg_rgb[2], 0.0]);
                set_u_mat4(&prog_3d, "u_mvp", &mvp_mesh_arr);
                set_u_mat4(&prog_3d, "u_model", &model_mesh_arr);
                vao.bind();
                let _ = gl.draw_elements(
                    PrimitiveMode::Triangles,
                    mesh_index_count,
                    IndexType::U32,
                    0,
                );
            }
        } else {
            gl.disable(Capability::DepthTest);
            gl.set_clear_color(ClearColor {
                r: 0.086,
                g: 0.086,
                b: 0.078,
                a: 1.0,
            });
            gl.clear(ClearMask::COLOR);
            vao_empty.bind();

            let use_media = (matches!(item.kind, WallpaperKind::Image | WallpaperKind::Video)
                || (item.kind == WallpaperKind::Addon && addon_dll.is_some()))
                && tex_media.is_some();

            if use_media {
                prog_media.bind();
                if let Some(tex) = tex_media.as_ref() {
                    let _ = tex.bind_unit(0);
                }
                set_u_i32(&prog_media, "u_tex", 0);
                set_u_vec2(&prog_media, "u_res", [w_u32 as f32, h_u32 as f32]);
                set_u_vec2(&prog_media, "u_media", [media_dims.0 as f32, media_dims.1 as f32]);
                set_u_i32(&prog_media, "u_fit", params.fit.as_u32() as i32);
            } else if let Some(p) = (item.kind == WallpaperKind::Addon)
                .then_some(addon_prog.as_ref())
                .flatten()
            {
                p.bind();
                set_u_f32(p, "u_time", sim_time);
                set_u_vec2(p, "u_res", [w_u32 as f32, h_u32 as f32]);
                set_u_f32(p, "u_speed", params.speed);
                set_u_f32(p, "u_density", params.density);
                set_u_f32(p, "u_addon0", addon_uniforms[0]);
                set_u_f32(p, "u_addon1", addon_uniforms[1]);
                set_u_f32(p, "u_addon2", addon_uniforms[2]);
                set_u_f32(p, "u_addon3", addon_uniforms[3]);
            } else {
                prog_shader.bind();
                set_u_f32(&prog_shader, "u_time", sim_time);
                set_u_vec2(&prog_shader, "u_res", [w_u32 as f32, h_u32 as f32]);
                set_u_f32(&prog_shader, "u_density", params.density);
                set_u_i32(&prog_shader, "u_palette", params.palette_index() as i32);
                set_u_i32(&prog_shader, "u_shader", shader_index(&item.source) as i32);
            }
            let _ = gl.draw_arrays(PrimitiveMode::Triangles, 0, 3);
        }

        if let Some(ctex) = clock_tex.as_ref() {
            gl.disable(Capability::DepthTest);
            gl.enable(Capability::Blend);
            gl.set_blend_func(BlendFactor::SrcAlpha, BlendFactor::OneMinusSrcAlpha);
            vao_empty.bind();
            prog_media.bind();
            let _ = ctex.bind_unit(0);
            set_u_i32(&prog_media, "u_tex", 0);
            set_u_vec2(&prog_media, "u_res", [w_u32 as f32, h_u32 as f32]);
            set_u_vec2(&prog_media, "u_media", [w_u32 as f32, h_u32 as f32]);
            set_u_i32(&prog_media, "u_fit", 2);
            let _ = gl.draw_arrays(PrimitiveMode::Triangles, 0, 3);
            gl.disable(Capability::Blend);
        }

        unsafe {
            let _ = SwapBuffers(hdc);
        }

        needs_static_redraw = false;
        let target_frame = Duration::from_secs_f64(1.0 / f64::from(fps.clamp(15, 60)));
        let elapsed = frame_start.elapsed();
        if elapsed < target_frame {
            thread::sleep(target_frame - elapsed);
        }
    }

    // Explicitly drop siftgl resources before deleting WGL context
    drop(video_pipe);
    drop(clock_tex);
    drop(tex_media);
    drop(mesh_gpu);
    drop(addon_prog);
    drop(floor_vao);
    drop(_floor_vbo);
    drop(_floor_ebo);
    drop(vao_empty);
    drop(prog_3d);
    drop(prog_media);
    drop(prog_shader);
    drop(gl);

    unsafe {
        let _ = wglMakeCurrent(
            windows::Win32::Graphics::Gdi::HDC::default(),
            windows::Win32::Graphics::OpenGL::HGLRC::default(),
        );
        let _ = wglDeleteContext(hglrc);
        let _ = ReleaseDC(Some(hwnd), hdc);
    }
    win32::destroy_worker_host_window(hwnd);
}
