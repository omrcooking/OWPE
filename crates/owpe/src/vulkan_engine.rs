use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use owpe_sdk::{OwpeFrameContext, OwpeVertex3D};
use owpe_sl::SpirvStage;
use siftvulkan::{
    AccessFlags, AttachmentDesc, AttachmentRef, BlendFactor, BlendOp, Buffer, BufferDesc,
    BufferUsageFlags, ClearValue, ColorBlendAttachment, ColorComponentFlags,
    CommandBufferUsageFlags, CommandPool, CommandPoolCreateFlags, CompareOp, CompositeAlphaFlags,
    CullModeFlags, DescriptorPool, DescriptorPoolCreateFlags, DescriptorPoolSize,
    DescriptorSetLayout, DescriptorSetLayoutBinding, DescriptorType, Device, DeviceDesc, Entry,
    Extent2D, Fence, Format, Framebuffer, FrontFace, GraphicsPipeline, GraphicsPipelineDesc, Image,
    ImageAspectFlags, ImageDesc, ImageLayout, ImageUsageFlags, ImageViewDesc, ImageViewType,
    IndexType, Instance, InstanceDesc, LoadOp, MemoryPropertyFlags, Offset2D, PipelineBindPoint,
    PipelineLayout, PipelineStageFlags, PolygonMode, PresentMode, PrimitiveTopology,
    PushConstantRange, QueueFlags, Rect2D, RenderPass, RenderPassDesc, SampleCountFlags, Semaphore,
    ShaderModule, ShaderStageFlags, SpirvCode, StoreOp, SubmitInfo, SubpassDependency,
    SubpassDesc, Surface, Swapchain, SwapchainDesc, VertexInputAttribute, VertexInputBinding,
    VertexInputRate, Viewport,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

use crate::clock_overlay::ClockRasterizer;
use crate::config::{WallpaperItem, WallpaperKind, WallpaperParams};
use crate::dx12_engine::{
    as_byte_slice, mat4_look_at_rh, mat4_mul, mat4_perspective_rh, mat4_rot_x, mat4_rot_y,
    mat4_transpose, resolve_3d_scene_colors, shader_index, AddonRuntimeSpec, Scene3DCb, VideoPipe,
    WorkerMsg,
};
use crate::osavm::{NativeDllAddon, OwpeSecureVm};
use crate::win32;

const VK_VS_FULLSCREEN: &str = r#"#version 450
layout(location = 0) out vec2 v_uv;
void main() {
    vec2 p = vec2((gl_VertexIndex == 1) ? 3.0 : -1.0, (gl_VertexIndex == 2) ? 3.0 : -1.0);
    gl_Position = vec4(p, 0.0, 1.0);
    v_uv = vec2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
}
"#;

const VK_FS_SHADER: &str = r#"#version 450
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 fragColor;

layout(push_constant) uniform FrameParams {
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
} pc;

void get_palette(uint idx, out vec3 bg, out vec3 fg, out vec3 muted, out vec3 accent) {
    if (idx == 1u) {
        bg = vec3(0.949, 0.937, 0.910); fg = vec3(0.106, 0.102, 0.094);
        muted = vec3(0.812, 0.788, 0.737); accent = vec3(0.851, 0.263, 0.149);
    } else if (idx == 2u) {
        bg = vec3(0.078, 0.098, 0.122); fg = vec3(0.863, 0.890, 0.918);
        muted = vec3(0.165, 0.212, 0.259); accent = vec3(0.878, 0.478, 0.247);
    } else if (idx == 3u) {
        bg = vec3(0.071, 0.067, 0.055); fg = vec3(0.941, 0.706, 0.294);
        muted = vec3(0.200, 0.173, 0.118); accent = vec3(0.910, 0.416, 0.173);
    } else if (idx == 4u) {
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
    get_palette(pc.u_palette, bg, fg, muted, accent);
    vec2 res = vec2(max(pc.u_width, 1.0), max(pc.u_height, 1.0));
    vec2 px = v_uv * res;
    float t = pc.u_time;
    vec3 col = bg;

    if (pc.u_shader == 1u) {
        vec2 aspect = vec2(res.x / res.y, 1.0);
        vec2 p = (v_uv - 0.5) * aspect;
        float ang = -0.35 + sin(t * 0.18) * 0.22;
        float cs = cos(ang), sn = sin(ang);
        vec2 rp = vec2(p.x * cs - p.y * sn, p.x * sn + p.y * cs);
        float band = fract(rp.y * (6.0 + pc.u_density * 10.0) + t * 0.06);
        float louver = smoothstep(0.02, 0.06, band) * (1.0 - smoothstep(0.42, 0.46, band));
        col = mix(col, fg, louver * 0.10);
        vec2 dialC = vec2(0.22 * aspect.x, 0.02);
        float rad = 0.26;
        col = mix(col, muted, (1.0 - smoothstep(0.0, 0.0025, abs(length(p - dialC) - rad))) * 0.7);
        vec2 sunP = dialC + vec2(cos(t * 0.25), sin(t * 0.25)) * rad;
        col = mix(col, accent, 1.0 - smoothstep(0.009, 0.013, length(p - sunP)));
    } else if (pc.u_shader == 2u) {
        vec2 g = abs(fract(v_uv * vec2(10.0, 8.0) - 0.5) - 0.5);
        col = mix(col, muted, (1.0 - smoothstep(0.0, 0.012, min(g.x, g.y))) * 0.35);
        float freq = 3.0 + pc.u_density * 5.0;
        float wy = 0.5 + sin(v_uv.x * 6.28318 * freq + t * 1.9) * 0.14 * cos(v_uv.x * 6.28318 * 1.5 - t * 0.55);
        float d = abs(v_uv.y - wy);
        col = mix(col, fg, clamp(exp(-d * 210.0) + exp(-d * 45.0) * 0.25, 0.0, 1.0));
        float wy2 = 0.5 + cos(v_uv.x * 6.28318 * (freq * 0.5 + 1.0) - t * 1.3) * 0.09 * sin(v_uv.x * 6.28318 * 2.0 + t * 0.7);
        float d2 = abs(v_uv.y - wy2);
        col = mix(col, accent, clamp(exp(-d2 * 240.0) + exp(-d2 * 60.0) * 0.2, 0.0, 1.0) * 0.85);
    } else if (pc.u_shader == 3u) {
        if (v_uv.y > 0.64) col = mix(col, muted, 0.20);
        float cols = 22.0 + pc.u_density * 38.0;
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
    } else if (pc.u_shader == 4u) {
        vec2 aspect = vec2(res.x / res.y, 1.0);
        vec2 p = (v_uv - 0.5) * aspect;
        float r = length(p);
        col = mix(col, accent, 1.0 - smoothstep(0.008, 0.011, r));
        int rings = 4 + int(pc.u_density * 4.0);
        for (int i = 1; i <= 8; i++) {
            if (i > rings) break;
            float ri = (0.41 * float(i)) / float(rings);
            col = mix(col, muted, (1.0 - smoothstep(0.0, 0.0018, abs(r - ri))) * 0.65);
            float ang = t * (0.65 / (float(i) * 0.55 + 0.4)) + float(i) * 1.4;
            vec2 bp = vec2(cos(ang), sin(ang)) * ri;
            col = mix(col, (i == rings) ? accent : fg, 1.0 - smoothstep(0.006, 0.009, length(p - bp)));
        }
    } else if (pc.u_shader == 5u) {
        float spacing = max(24.0, 56.0 - pc.u_density * 26.0);
        vec2 cell = floor(px / spacing);
        vec2 center = (cell + 0.5) * spacing;
        vec2 local = px - center;
        vec2 n = center / res;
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
        float levels = 7.0 + pc.u_density * 10.0;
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

const VK_FS_MEDIA: &str = r#"#version 450
layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 fragColor;

layout(push_constant) uniform FrameParams {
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
} pc;

layout(std430, set = 0, binding = 0) readonly buffer MediaPixels {
    uint pixels[];
} media;

vec4 unpack_rgba(uint packed) {
    return vec4(
        float(packed & 255u) / 255.0,
        float((packed >> 8u) & 255u) / 255.0,
        float((packed >> 16u) & 255u) / 255.0,
        float((packed >> 24u) & 255u) / 255.0
    );
}

void main() {
    if (pc.u_media_w == 0u || pc.u_media_h == 0u) {
        fragColor = vec4(0.086, 0.086, 0.078, 1.0);
        return;
    }
    vec2 uv = v_uv;
    float win_ar = pc.u_width / max(pc.u_height, 1.0);
    float med_ar = float(pc.u_media_w) / max(float(pc.u_media_h), 1.0);

    if (pc.u_fit == 0u) {
        // Cover
        if (win_ar > med_ar) {
            float sc = med_ar / win_ar;
            uv.y = (uv.y - 0.5) * sc + 0.5;
        } else {
            float sc = win_ar / med_ar;
            uv.x = (uv.x - 0.5) * sc + 0.5;
        }
    } else if (pc.u_fit == 1u) {
        // Contain
        if (win_ar > med_ar) {
            float sc = win_ar / med_ar;
            uv.x = (uv.x - 0.5) * sc + 0.5;
        } else {
            float sc = med_ar / win_ar;
            uv.y = (uv.y - 0.5) * sc + 0.5;
        }
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            fragColor = vec4(0.086, 0.086, 0.078, 1.0);
            return;
        }
    }

    uv = clamp(uv, vec2(0.0), vec2(0.999999));
    uint px = min(uint(uv.x * float(pc.u_media_w)), pc.u_media_w - 1u);
    uint py = min(uint(uv.y * float(pc.u_media_h)), pc.u_media_h - 1u);
    uint idx = py * pc.u_media_w + px;
    fragColor = unpack_rgba(media.pixels[idx]);
}
"#;

const VK_VS_3D: &str = r#"#version 450
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_nrm;
layout(set = 0, binding = 0) uniform Scene3D {
    mat4 u_mvp;
    mat4 u_model;
    vec4 u_cam_pos;
    vec4 u_base_col;
    vec4 u_rim_col;
    vec4 u_bg_col;
    vec4 u_pad0;
    vec4 u_pad1;
} ubo;
layout(location = 0) out vec3 v_world_pos;
layout(location = 1) out vec3 v_world_nrm;
void main() {
    vec4 wp = ubo.u_model * vec4(a_pos, 1.0);
    v_world_pos = wp.xyz;
    v_world_nrm = normalize(mat3(ubo.u_model) * a_nrm);
    gl_Position = ubo.u_mvp * vec4(a_pos, 1.0);
}
"#;

const VK_FS_3D: &str = r#"#version 450
layout(location = 0) in vec3 v_world_pos;
layout(location = 1) in vec3 v_world_nrm;
layout(location = 0) out vec4 fragColor;
layout(set = 0, binding = 0) uniform Scene3D {
    mat4 u_mvp;
    mat4 u_model;
    vec4 u_cam_pos;
    vec4 u_base_col;
    vec4 u_rim_col;
    vec4 u_bg_col;
    vec4 u_pad0;
    vec4 u_pad1;
} ubo;
void main() {
    if (ubo.u_bg_col.a > 0.5) {
        vec2 p = v_world_pos.xz * 2.2;
        vec2 grid = abs(fract(p - 0.5) - 0.5) / max(fwidth(p), 0.0005);
        float line_alpha = 1.0 - min(min(grid.x, grid.y), 1.0);
        float dist = length(v_world_pos.xz);
        float fade = exp(-dist * dist * 0.14);
        float shadow = exp(-dist * dist * 1.4) * 0.35;
        vec3 col = ubo.u_bg_col.rgb * (1.0 - shadow);
        col = mix(col, mix(ubo.u_bg_col.rgb, ubo.u_base_col.rgb, 0.32), line_alpha * fade * 0.65);
        fragColor = vec4(col, 1.0);
        return;
    }
    vec3 N = normalize(v_world_nrm);
    if (!gl_FrontFacing) N = -N;
    vec3 V = normalize(ubo.u_cam_pos.xyz - v_world_pos);
    vec3 L_key = normalize(vec3(0.55, 0.78, 0.52));
    vec3 L_fill = normalize(vec3(-0.65, 0.25, 0.35));
    vec3 L_rim = normalize(vec3(-0.45, 0.55, -0.75));
    float diff_key = max(dot(N, L_key), 0.0);
    float diff_fill = max(dot(N, L_fill), 0.0) * 0.26;
    float hemi = 0.16 + 0.18 * (N.y * 0.5 + 0.5);
    vec3 H = normalize(L_key + V);
    float spec = pow(max(dot(N, H), 0.0), 42.0) * (0.48 + 0.25 * ubo.u_rim_col.a);
    float fresnel = pow(1.0 - clamp(dot(N, V), 0.0, 1.0), 3.2);
    float rim = fresnel * (0.35 + 0.65 * max(dot(N, L_rim), 0.0));
    vec3 col = ubo.u_base_col.rgb * (hemi + diff_key * 0.84 + diff_fill)
             + ubo.u_rim_col.rgb * rim * 0.92
             + vec3(1.0, 0.98, 0.95) * spec;
    col = col / (col + vec3(0.18)) * 1.15;
    fragColor = vec4(clamp(col, 0.0, 1.0), 1.0);
}
"#;

fn make_shader_module(device: &Device, glsl: &str, stage: SpirvStage) -> Result<ShaderModule, String> {
    let words = owpe_sl::glsl450_to_spirv(glsl, stage)?;
    let spv = SpirvCode::from_words(&words).map_err(|e| format!("SPIR-V validation failed: {e}"))?;
    ShaderModule::new(device, &spv).map_err(|e| format!("siftvulkan ShaderModule failed: {e}"))
}

#[allow(clippy::too_many_arguments)]
pub fn run_vulkan_worker(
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

    let init_res = (|| -> Result<_, String> {
        let entry = Entry::load().map_err(|e| format!("siftvulkan Entry::load failed: {e}"))?;
        let mut inst_desc = InstanceDesc::new("OWPE");
        inst_desc.enabled_extensions.push("VK_KHR_surface".into());
        inst_desc
            .enabled_extensions
            .push("VK_KHR_win32_surface".into());
        let instance =
            Instance::new(&entry, &inst_desc).map_err(|e| format!("siftvulkan Instance failed: {e}"))?;

        let hinstance = unsafe { GetModuleHandleW(None) }
            .map_err(|e| format!("GetModuleHandleW failed: {e}"))?;
        let surface = unsafe {
            Surface::from_win32(&instance, hinstance.0 as *const c_void, hwnd.0 as *const c_void)
        }
        .map_err(|e| format!("siftvulkan Surface::from_win32 failed: {e}"))?;

        let physical = instance
            .select_best_physical_device()
            .map_err(|e| format!("siftvulkan physical device failed: {e}"))?;
        let qf = physical
            .find_queue_family(QueueFlags::GRAPHICS)
            .ok_or_else(|| "No Vulkan graphics queue family found".to_string())?;

        let dev_desc = DeviceDesc::single_queue(qf).with_swapchain();
        let device =
            Device::new(&physical, &dev_desc).map_err(|e| format!("siftvulkan Device failed: {e}"))?;
        let queue = device
            .get_queue(qf, 0)
            .map_err(|e| format!("siftvulkan get_queue failed: {e}"))?;

        let caps = surface
            .capabilities(&physical)
            .map_err(|e| format!("Surface capabilities failed: {e}"))?;
        let formats = surface
            .formats(&physical)
            .map_err(|e| format!("Surface formats failed: {e}"))?;
        let chosen_fmt = formats
            .iter()
            .find(|f| f.format == Format::B8G8R8A8Unorm || f.format == Format::R8G8B8A8Unorm)
            .copied()
            .or_else(|| formats.first().copied())
            .ok_or_else(|| "No supported Vulkan surface formats".to_string())?;

        let min_imgs = caps.min_image_count.max(2);
        let img_count = if caps.max_image_count > 0 {
            min_imgs.min(caps.max_image_count)
        } else {
            min_imgs
        };
        let extent = Extent2D::new(w_u32, h_u32);
        let sc_desc = SwapchainDesc {
            min_image_count: img_count,
            format: chosen_fmt.format,
            color_space: chosen_fmt.color_space,
            extent,
            image_usage: ImageUsageFlags::COLOR_ATTACHMENT,
            pre_transform: caps.current_transform,
            composite_alpha: CompositeAlphaFlags::OPAQUE,
            present_mode: PresentMode::Fifo,
            clipped: true,
        };
        let swapchain = Swapchain::new(&device, &surface, &sc_desc)
            .map_err(|e| format!("siftvulkan Swapchain failed: {e}"))?;

        let depth_image = Image::new(
            &device,
            &ImageDesc::texture_2d(
                w_u32,
                h_u32,
                Format::D32Sfloat,
                ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            ),
        )
        .map_err(|e| format!("Vulkan depth image failed: {e}"))?;
        let depth_view = depth_image
            .create_view(&ImageViewDesc {
                view_type: ImageViewType::Type2D,
                format: Format::D32Sfloat,
                aspect_mask: ImageAspectFlags::DEPTH,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            })
            .map_err(|e| format!("Vulkan depth view failed: {e}"))?;

        let rp_desc = RenderPassDesc {
            attachments: vec![
                AttachmentDesc::color_present(chosen_fmt.format),
                AttachmentDesc {
                    format: Format::D32Sfloat,
                    samples: SampleCountFlags::TYPE_1,
                    load_op: LoadOp::Clear,
                    store_op: StoreOp::DontCare,
                    stencil_load_op: LoadOp::DontCare,
                    stencil_store_op: StoreOp::DontCare,
                    initial_layout: ImageLayout::Undefined,
                    final_layout: ImageLayout::DepthStencilAttachmentOptimal,
                },
            ],
            subpasses: vec![SubpassDesc {
                bind_point: PipelineBindPoint::Graphics,
                color_attachments: vec![AttachmentRef {
                    attachment: 0,
                    layout: ImageLayout::ColorAttachmentOptimal,
                }],
                depth_stencil_attachment: Some(AttachmentRef {
                    attachment: 1,
                    layout: ImageLayout::DepthStencilAttachmentOptimal,
                }),
            }],
            dependencies: vec![SubpassDependency {
                src_subpass: SubpassDependency::EXTERNAL,
                dst_subpass: 0,
                src_stage_mask: PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                    | PipelineStageFlags::EARLY_FRAGMENT_TESTS,
                dst_stage_mask: PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                    | PipelineStageFlags::EARLY_FRAGMENT_TESTS,
                src_access_mask: AccessFlags::EMPTY,
                dst_access_mask: AccessFlags::COLOR_ATTACHMENT_WRITE
                    | AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
            }],
        };
        let render_pass = RenderPass::new(&device, &rp_desc)
            .map_err(|e| format!("siftvulkan RenderPass failed: {e}"))?;

        let mut sc_views = Vec::new();
        let mut framebuffers = Vec::new();
        for img in swapchain.images() {
            let view = img
                .create_view(&ImageViewDesc {
                    view_type: ImageViewType::Type2D,
                    format: chosen_fmt.format,
                    aspect_mask: ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .map_err(|e| format!("Swapchain ImageView failed: {e}"))?;
            let fb = Framebuffer::new(&device, &render_pass, &[&view, &depth_view], w_u32, h_u32, 1)
                .map_err(|e| format!("Framebuffer failed: {e}"))?;
            sc_views.push(view);
            framebuffers.push(fb);
        }

        // 2D Push-Constant Pipeline Layout (56 bytes = 14 f32/u32)
        let layout_2d = PipelineLayout::new(
            &device,
            &[],
            &[PushConstantRange {
                stages: ShaderStageFlags::FRAGMENT,
                offset: 0,
                size: 56,
            }],
        )
        .map_err(|e| format!("PipelineLayout(2D) failed: {e}"))?;

        let vs_full = make_shader_module(&device, VK_VS_FULLSCREEN, SpirvStage::Vertex)?;
        let fs_shader = make_shader_module(&device, VK_FS_SHADER, SpirvStage::Fragment)?;
        let blend = [ColorBlendAttachment::default()];
        let pipe_2d = GraphicsPipeline::new(
            &device,
            &GraphicsPipelineDesc {
                vertex_shader: &vs_full,
                vertex_entry: "main",
                fragment_shader: Some(&fs_shader),
                fragment_entry: "main",
                vertex_bindings: &[],
                vertex_attributes: &[],
                topology: PrimitiveTopology::TriangleList,
                polygon_mode: PolygonMode::Fill,
                cull_mode: CullModeFlags::NONE,
                front_face: FrontFace::CounterClockwise,
                samples: SampleCountFlags::TYPE_1,
                depth_test: false,
                depth_write: false,
                depth_compare_op: CompareOp::Less,
                color_blend_attachments: &blend,
                layout: &layout_2d,
                render_pass: &render_pass,
                subpass: 0,
            },
        )
        .map_err(|e| format!("GraphicsPipeline(2D) failed: {e}"))?;

        // Hardware 3D Pipeline (UBO set 0 binding 0 + Vertex/Index Buffers + D32Sfloat)
        let dsl_3d = DescriptorSetLayout::new(
            &device,
            &[DescriptorSetLayoutBinding {
                binding: 0,
                descriptor_type: DescriptorType::UniformBuffer,
                descriptor_count: 1,
                stage_flags: ShaderStageFlags::VERTEX | ShaderStageFlags::FRAGMENT,
            }],
        )
        .map_err(|e| format!("DescriptorSetLayout(3D) failed: {e}"))?;
        let layout_3d = PipelineLayout::new(&device, &[&dsl_3d], &[])
            .map_err(|e| format!("PipelineLayout(3D) failed: {e}"))?;

        let vs_3d = make_shader_module(&device, VK_VS_3D, SpirvStage::Vertex)?;
        let fs_3d = make_shader_module(&device, VK_FS_3D, SpirvStage::Fragment)?;
        let v_bind = [VertexInputBinding {
            binding: 0,
            stride: std::mem::size_of::<OwpeVertex3D>() as u32,
            input_rate: VertexInputRate::Vertex,
        }];
        let v_attr = [
            VertexInputAttribute {
                location: 0,
                binding: 0,
                format: Format::R32G32B32Sfloat,
                offset: 0,
            },
            VertexInputAttribute {
                location: 1,
                binding: 0,
                format: Format::R32G32B32Sfloat,
                offset: 12,
            },
        ];
        let pipe_3d = GraphicsPipeline::new(
            &device,
            &GraphicsPipelineDesc {
                vertex_shader: &vs_3d,
                vertex_entry: "main",
                fragment_shader: Some(&fs_3d),
                fragment_entry: "main",
                vertex_bindings: &v_bind,
                vertex_attributes: &v_attr,
                topology: PrimitiveTopology::TriangleList,
                polygon_mode: PolygonMode::Fill,
                cull_mode: CullModeFlags::NONE,
                front_face: FrontFace::CounterClockwise,
                samples: SampleCountFlags::TYPE_1,
                depth_test: true,
                depth_write: true,
                depth_compare_op: CompareOp::Less,
                color_blend_attachments: &blend,
                layout: &layout_3d,
                render_pass: &render_pass,
                subpass: 0,
            },
        )
        .map_err(|e| format!("GraphicsPipeline(3D) failed: {e}"))?;

        let dsl_media = DescriptorSetLayout::new(
            &device,
            &[DescriptorSetLayoutBinding {
                binding: 0,
                descriptor_type: DescriptorType::StorageBuffer,
                descriptor_count: 1,
                stage_flags: ShaderStageFlags::FRAGMENT,
            }],
        )
        .map_err(|e| format!("DescriptorSetLayout(Media) failed: {e}"))?;
        let layout_media = PipelineLayout::new(
            &device,
            &[&dsl_media],
            &[PushConstantRange {
                stages: ShaderStageFlags::FRAGMENT,
                offset: 0,
                size: 56,
            }],
        )
        .map_err(|e| format!("PipelineLayout(Media) failed: {e}"))?;
        let fs_media_mod = make_shader_module(&device, VK_FS_MEDIA, SpirvStage::Fragment)?;
        let pipe_media = GraphicsPipeline::new(
            &device,
            &GraphicsPipelineDesc {
                vertex_shader: &vs_full,
                vertex_entry: "main",
                fragment_shader: Some(&fs_media_mod),
                fragment_entry: "main",
                vertex_bindings: &[],
                vertex_attributes: &[],
                topology: PrimitiveTopology::TriangleList,
                polygon_mode: PolygonMode::Fill,
                cull_mode: CullModeFlags::NONE,
                front_face: FrontFace::CounterClockwise,
                samples: SampleCountFlags::TYPE_1,
                depth_test: false,
                depth_write: false,
                depth_compare_op: CompareOp::Less,
                color_blend_attachments: &blend,
                layout: &layout_media,
                render_pass: &render_pass,
                subpass: 0,
            },
        )
        .map_err(|e| format!("GraphicsPipeline(Media) failed: {e}"))?;

        let blend_clock = [ColorBlendAttachment {
            blend_enable: true,
            src_color_factor: BlendFactor::SrcAlpha,
            dst_color_factor: BlendFactor::OneMinusSrcAlpha,
            color_blend_op: BlendOp::Add,
            src_alpha_factor: BlendFactor::One,
            dst_alpha_factor: BlendFactor::OneMinusSrcAlpha,
            alpha_blend_op: BlendOp::Add,
            color_write_mask: ColorComponentFlags::RGBA,
        }];
        let pipe_clock = GraphicsPipeline::new(
            &device,
            &GraphicsPipelineDesc {
                vertex_shader: &vs_full,
                vertex_entry: "main",
                fragment_shader: Some(&fs_media_mod),
                fragment_entry: "main",
                vertex_bindings: &[],
                vertex_attributes: &[],
                topology: PrimitiveTopology::TriangleList,
                polygon_mode: PolygonMode::Fill,
                cull_mode: CullModeFlags::NONE,
                front_face: FrontFace::CounterClockwise,
                samples: SampleCountFlags::TYPE_1,
                depth_test: false,
                depth_write: false,
                depth_compare_op: CompareOp::Less,
                color_blend_attachments: &blend_clock,
                layout: &layout_media,
                render_pass: &render_pass,
                subpass: 0,
            },
        )
        .map_err(|e| format!("GraphicsPipeline(Clock) failed: {e}"))?;

        let ubo_desc = BufferDesc::uniform(256);
        let ubo_mesh = Buffer::new(&device, &ubo_desc).map_err(|e| format!("UBO(mesh) failed: {e}"))?;
        let ubo_floor = Buffer::new(&device, &ubo_desc).map_err(|e| format!("UBO(floor) failed: {e}"))?;
        let dummy_media_buf = Buffer::new(&device, &BufferDesc::storage_host_visible(16))
            .map_err(|e| format!("dummy_media_buf failed: {e}"))?;

        let mut desc_pool = DescriptorPool::new(
            &device,
            4,
            &[
                DescriptorPoolSize {
                    descriptor_type: DescriptorType::UniformBuffer,
                    count: 2,
                },
                DescriptorPoolSize {
                    descriptor_type: DescriptorType::StorageBuffer,
                    count: 2,
                },
            ],
            DescriptorPoolCreateFlags::EMPTY,
        )
        .map_err(|e| format!("DescriptorPool failed: {e}"))?;
        let mut ds_mesh = desc_pool
            .allocate(&dsl_3d)
            .map_err(|e| format!("DescriptorSet(mesh) failed: {e}"))?;
        let mut ds_floor = desc_pool
            .allocate(&dsl_3d)
            .map_err(|e| format!("DescriptorSet(floor) failed: {e}"))?;
        let mut ds_media = desc_pool
            .allocate(&dsl_media)
            .map_err(|e| format!("DescriptorSet(media) failed: {e}"))?;
        let mut ds_clock = desc_pool
            .allocate(&dsl_media)
            .map_err(|e| format!("DescriptorSet(clock) failed: {e}"))?;
        ds_mesh
            .write_buffer(0, DescriptorType::UniformBuffer, &ubo_mesh, 0, 256)
            .map_err(|e| format!("write_buffer(mesh) failed: {e}"))?;
        ds_floor
            .write_buffer(0, DescriptorType::UniformBuffer, &ubo_floor, 0, 256)
            .map_err(|e| format!("write_buffer(floor) failed: {e}"))?;
        ds_media
            .write_buffer(0, DescriptorType::StorageBuffer, &dummy_media_buf, 0, 16)
            .map_err(|e| format!("write_buffer(media) failed: {e}"))?;
        ds_clock
            .write_buffer(0, DescriptorType::StorageBuffer, &dummy_media_buf, 0, 16)
            .map_err(|e| format!("write_buffer(clock) failed: {e}"))?;

        let floor_verts: [OwpeVertex3D; 4] = [
            OwpeVertex3D { pos: [-7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [ 7.0, -1.25, -7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [ 7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
            OwpeVertex3D { pos: [-7.0, -1.25,  7.0], normal: [0.0, 1.0, 0.0] },
        ];
        let floor_indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
        let floor_vb = Buffer::new(
            &device,
            &BufferDesc::new(
                std::mem::size_of_val(&floor_verts) as u64,
                BufferUsageFlags::VERTEX_BUFFER,
                MemoryPropertyFlags::HOST_VISIBLE | MemoryPropertyFlags::HOST_COHERENT,
            ),
        )
        .map_err(|e| format!("floor_vb failed: {e}"))?;
        floor_vb
            .write_bytes(0, as_byte_slice(&floor_verts))
            .map_err(|e| format!("floor_vb write failed: {e}"))?;
        let floor_ib = Buffer::new(
            &device,
            &BufferDesc::new(
                std::mem::size_of_val(&floor_indices) as u64,
                BufferUsageFlags::INDEX_BUFFER,
                MemoryPropertyFlags::HOST_VISIBLE | MemoryPropertyFlags::HOST_COHERENT,
            ),
        )
        .map_err(|e| format!("floor_ib failed: {e}"))?;
        floor_ib
            .write_bytes(0, as_byte_slice(&floor_indices))
            .map_err(|e| format!("floor_ib write failed: {e}"))?;

        let mut cmd_pool = CommandPool::new(&device, qf, CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
            .map_err(|e| format!("CommandPool failed: {e}"))?;
        let cmd_buf = cmd_pool
            .allocate_primary()
            .map_err(|e| format!("CommandBuffer alloc failed: {e}"))?;

        let sem_available = Semaphore::new(&device).map_err(|e| format!("Semaphore failed: {e}"))?;
        let sem_finished = Semaphore::new(&device).map_err(|e| format!("Semaphore failed: {e}"))?;
        let fence = Fence::new(&device, true).map_err(|e| format!("Fence failed: {e}"))?;

        Ok((
            instance,
            surface,
            device,
            queue,
            swapchain,
            depth_image,
            depth_view,
            render_pass,
            sc_views,
            framebuffers,
            layout_2d,
            vs_full,
            pipe_2d,
            dsl_3d,
            layout_3d,
            pipe_3d,
            dsl_media,
            layout_media,
            pipe_media,
            pipe_clock,
            ubo_mesh,
            ubo_floor,
            dummy_media_buf,
            desc_pool,
            ds_mesh,
            ds_floor,
            ds_media,
            ds_clock,
            floor_vb,
            floor_ib,
            cmd_pool,
            cmd_buf,
            sem_available,
            sem_finished,
            fence,
        ))
    })();

    let (
        _instance,
        _surface,
        device,
        mut queue,
        swapchain,
        _depth_image,
        _depth_view,
        render_pass,
        _sc_views,
        framebuffers,
        layout_2d,
        vs_full,
        pipe_2d,
        _dsl_3d,
        layout_3d,
        pipe_3d,
        _dsl_media,
        layout_media,
        pipe_media,
        pipe_clock,
        ubo_mesh,
        ubo_floor,
        dummy_media_buf,
        _desc_pool,
        ds_mesh,
        ds_floor,
        mut ds_media,
        mut ds_clock,
        floor_vb,
        floor_ib,
        _cmd_pool,
        mut cmd_buf,
        sem_available,
        sem_finished,
        mut fence,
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

    let mut addon_pipe: Option<GraphicsPipeline> = None;
    let mut addon_vm: Option<OwpeSecureVm> = None;
    let mut addon_dll: Option<NativeDllAddon> = None;
    let mut video_pipe: Option<VideoPipe> = None;
    let mut media_buf: Option<Buffer> = None;
    let mut media_dims: (u32, u32) = (0, 0);
    let mut clock_raster = ClockRasterizer::new(w_u32, h_u32);
    let mut clock_buf: Option<Buffer> = None;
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

    let viewport = Viewport {
        x: 0.0,
        y: 0.0,
        width: w_u32 as f32,
        height: h_u32 as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    };
    let scissor = Rect2D {
        offset: Offset2D { x: 0, y: 0 },
        extent: Extent2D::new(w_u32, h_u32),
    };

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
            let _ = queue.wait_idle();
            addon_pipe = None;
            addon_vm = None;
            addon_dll = None;
            video_pipe = None;
            media_buf = None;
            media_dims = (0, 0);
            let _ = ds_media.write_buffer(0, DescriptorType::StorageBuffer, &dummy_media_buf, 0, 16);
            gpu_vb = None;
            gpu_ib = None;
            gpu_index_count = 0;
            gpu_mesh_rev = 0;
            addon_uniforms = [0.0; 4];
            needs_static_redraw = true;

            if item.kind == WallpaperKind::Image {
                if let Ok(img) = image::open(&item.source) {
                    let rgba = img.to_rgba8();
                    let (iw, ih) = rgba.dimensions();
                    let bytes = rgba.into_raw();
                    if let Ok(buf) = Buffer::new(
                        &device,
                        &BufferDesc::storage_host_visible(bytes.len() as u64),
                    ) {
                        if buf.write_bytes(0, &bytes).is_ok()
                            && ds_media
                                .write_buffer(
                                    0,
                                    DescriptorType::StorageBuffer,
                                    &buf,
                                    0,
                                    bytes.len() as u64,
                                )
                                .is_ok()
                        {
                            media_buf = Some(buf);
                            media_dims = (iw, ih);
                        }
                    }
                }
            } else if item.kind == WallpaperKind::Video {
                let target_w = w_u32.min(1920);
                let target_h = h_u32.min(1080);
                if let Ok(mut vp) = VideoPipe::spawn(&item.source, target_w, target_h, fps) {
                    let _ = vp.read_next_frame();
                    let byte_len = vp.frame_buf.len() as u64;
                    if let Ok(buf) = Buffer::new(&device, &BufferDesc::storage_host_visible(byte_len))
                    {
                        if buf.write_bytes(0, &vp.frame_buf).is_ok()
                            && ds_media
                                .write_buffer(0, DescriptorType::StorageBuffer, &buf, 0, byte_len)
                                .is_ok()
                        {
                            media_dims = (vp.width, vp.height);
                            media_buf = Some(buf);
                            video_pipe = Some(vp);
                        }
                    }
                }
            } else if item.kind == WallpaperKind::Addon {
                if let Some(spec) = addon_spec.as_ref() {
                    if let Some(dp) = spec.dll_path.as_deref() {
                        if let Ok(dll) = NativeDllAddon::load(dp) {
                            if dll.is_gpu_3d() {
                                addon_dll = Some(dll);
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
                            if shp
                                .extension()
                                .and_then(|e| e.to_str())
                                .map(|e| e.eq_ignore_ascii_case("owsl"))
                                .unwrap_or(false)
                            {
                                if let Ok(raw) = std::fs::read_to_string(shp) {
                                    if let Ok(compiled) = owpe_sl::compile_owsl(&raw) {
                                        if let Ok(spv) = SpirvCode::from_words(&compiled.spirv_words)
                                        {
                                            if let Ok(fs_mod) = ShaderModule::new(&device, &spv) {
                                                let blend = [ColorBlendAttachment::default()];
                                                if let Ok(p) = GraphicsPipeline::new(
                                                    &device,
                                                    &GraphicsPipelineDesc {
                                                        vertex_shader: &vs_full,
                                                        vertex_entry: "main",
                                                        fragment_shader: Some(&fs_mod),
                                                        fragment_entry: "main",
                                                        vertex_bindings: &[],
                                                        vertex_attributes: &[],
                                                        topology: PrimitiveTopology::TriangleList,
                                                        polygon_mode: PolygonMode::Fill,
                                                        cull_mode: CullModeFlags::NONE,
                                                        front_face: FrontFace::CounterClockwise,
                                                        samples: SampleCountFlags::TYPE_1,
                                                        depth_test: false,
                                                        depth_write: false,
                                                        depth_compare_op: CompareOp::Less,
                                                        color_blend_attachments: &blend,
                                                        layout: &layout_2d,
                                                        render_pass: &render_pass,
                                                        subpass: 0,
                                                    },
                                                ) {
                                                    addon_pipe = Some(p);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let (clock_changed, clock_bytes) = clock_raster.update(&params.asset_path);
        if let Some(bytes) = clock_bytes {
            if clock_buf.is_none() || clock_changed {
                let _ = queue.wait_idle();
                if clock_buf.is_none() {
                    if let Ok(buf) = Buffer::new(&device, &BufferDesc::storage_host_visible(bytes.len() as u64)) {
                        let _ = ds_clock.write_buffer(
                            0,
                            DescriptorType::StorageBuffer,
                            &buf,
                            0,
                            bytes.len() as u64,
                        );
                        clock_buf = Some(buf);
                    }
                }
                if let Some(buf) = clock_buf.as_ref() {
                    let _ = buf.write_bytes(0, bytes);
                }
            }
        } else if clock_buf.is_some() {
            let _ = queue.wait_idle();
            let _ = ds_clock.write_buffer(0, DescriptorType::StorageBuffer, &dummy_media_buf, 0, 16);
            clock_buf = None;
        }

        if (paused || (item.kind == WallpaperKind::Image && !needs_static_redraw))
            && !clock_changed
        {
            thread::sleep(Duration::from_millis(80));
            last_tick = Instant::now();
            continue;
        }

        let frame_start = Instant::now();
        let dt = last_tick.elapsed().as_secs_f32().min(0.05);
        last_tick = frame_start;
        if !paused {
            sim_time += dt * params.speed.clamp(0.05, 3.0);
        }

        let mut render_gpu_3d = false;
        if item.kind == WallpaperKind::Addon {
            if let Some(dll) = addon_dll.as_mut() {
                let (mx, my, mdown) = win32::get_cursor_normalized(x, y, width, height);
                let asset_bytes = params.asset_path.as_bytes();
                let frame_ctx = OwpeFrameContext {
                    width: w_u32,
                    height: h_u32,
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
                if let Some(view) = dll.get_mesh_3d(&frame_ctx) {
                    if view.revision != gpu_mesh_rev
                        && !view.vertices_ptr.is_null()
                        && !view.indices_ptr.is_null()
                        && view.vertex_count > 0
                        && view.index_count > 0
                    {
                        let _ = queue.wait_idle();
                        let v_bytes =
                            (view.vertex_count as usize) * std::mem::size_of::<OwpeVertex3D>();
                        let i_bytes = (view.index_count as usize) * std::mem::size_of::<u32>();
                        if let (Ok(vb), Ok(ib)) = (
                            Buffer::new(
                                &device,
                                &BufferDesc::new(
                                    v_bytes as u64,
                                    BufferUsageFlags::VERTEX_BUFFER,
                                    MemoryPropertyFlags::HOST_VISIBLE
                                        | MemoryPropertyFlags::HOST_COHERENT,
                                ),
                            ),
                            Buffer::new(
                                &device,
                                &BufferDesc::new(
                                    i_bytes as u64,
                                    BufferUsageFlags::INDEX_BUFFER,
                                    MemoryPropertyFlags::HOST_VISIBLE
                                        | MemoryPropertyFlags::HOST_COHERENT,
                                ),
                            ),
                        ) {
                            let v_slice = unsafe {
                                std::slice::from_raw_parts(view.vertices_ptr.cast::<u8>(), v_bytes)
                            };
                            let i_slice = unsafe {
                                std::slice::from_raw_parts(view.indices_ptr.cast::<u8>(), i_bytes)
                            };
                            if vb.write_bytes(0, v_slice).is_ok() && ib.write_bytes(0, i_slice).is_ok()
                            {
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
                let rim_boost = (params.density + audio_lvl * 0.65).clamp(0.0, 1.5);

                let mesh_cb = Scene3DCb {
                    mvp: mat4_transpose(mat4_mul(vp_m, model_mesh)),
                    model: mat4_transpose(model_mesh),
                    cam_pos: [cam_pos[0], cam_pos[1], cam_pos[2], sim_time],
                    base_col: [base_rgb[0], base_rgb[1], base_rgb[2], 0.0],
                    rim_col: [rim_rgb[0], rim_rgb[1], rim_rgb[2], rim_boost],
                    bg_col: [bg_rgb[0], bg_rgb[1], bg_rgb[2], 0.0],
                    pad0: [0.0; 4],
                    pad1: [0.0; 4],
                };
                let floor_cb = Scene3DCb {
                    mvp: mat4_transpose(mat4_mul(vp_m, model_floor)),
                    model: mat4_transpose(model_floor),
                    cam_pos: [cam_pos[0], cam_pos[1], cam_pos[2], sim_time],
                    base_col: [base_rgb[0], base_rgb[1], base_rgb[2], 0.0],
                    rim_col: [rim_rgb[0], rim_rgb[1], rim_rgb[2], 0.0],
                    bg_col: [bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0],
                    pad0: [0.0; 4],
                    pad1: [0.0; 4],
                };
                let _ = ubo_mesh.write_bytes(0, as_byte_slice(&mesh_cb));
                let _ = ubo_floor.write_bytes(0, as_byte_slice(&floor_cb));
                render_gpu_3d = gpu_vb.is_some() && gpu_ib.is_some();
            } else if let Some(vm) = addon_vm.as_ref() {
                if let Ok(vals) = vm.eval_frame(sim_time, dt, params.speed, params.density, params.custom) {
                    addon_uniforms = vals;
                }
            }
        }

        if item.kind == WallpaperKind::Video && !paused {
            if let (Some(vp), Some(buf)) = (video_pipe.as_mut(), media_buf.as_ref()) {
                if vp.read_next_frame() {
                    let _ = buf.write_bytes(0, &vp.frame_buf);
                }
            }
        }

        let draw_res = (|| -> siftvulkan::Result<()> {
            fence.wait(u64::MAX)?;
            fence.reset()?;
            let acq = swapchain.acquire_next_image(u64::MAX, Some(&sem_available), None)?;
            let fb = &framebuffers[acq.image_index as usize];

            cmd_buf.reset()?;
            {
                let mut rec = cmd_buf.begin(CommandBufferUsageFlags::ONE_TIME_SUBMIT)?;
                let (bg_rgb, _, _, _, _, _) =
                    resolve_3d_scene_colors(params.palette_index(), &params.asset_path);
                let clear_color = if render_gpu_3d {
                    ClearValue::ColorFloat([bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0])
                } else {
                    ClearValue::ColorFloat([0.086, 0.086, 0.078, 1.0])
                };
                rec.begin_render_pass(
                    &render_pass,
                    fb,
                    scissor,
                    &[
                        clear_color,
                        ClearValue::DepthStencil {
                            depth: 1.0,
                            stencil: 0,
                        },
                    ],
                )?;
                rec.set_viewport(viewport);
                rec.set_scissor(scissor);

                if render_gpu_3d {
                    rec.bind_graphics_pipeline(&pipe_3d);
                    rec.bind_descriptor_sets(
                        PipelineBindPoint::Graphics,
                        &layout_3d,
                        0,
                        &[&ds_floor],
                        &[],
                    )?;
                    rec.bind_vertex_buffer(0, &floor_vb, 0)?;
                    rec.bind_index_buffer(&floor_ib, 0, IndexType::Uint32)?;
                    rec.draw_indexed(6, 1, 0, 0, 0)?;

                    if let (Some(vb), Some(ib)) = (gpu_vb.as_ref(), gpu_ib.as_ref()) {
                        rec.bind_descriptor_sets(
                            PipelineBindPoint::Graphics,
                            &layout_3d,
                            0,
                            &[&ds_mesh],
                            &[],
                        )?;
                        rec.bind_vertex_buffer(0, vb, 0)?;
                        rec.bind_index_buffer(ib, 0, IndexType::Uint32)?;
                        rec.draw_indexed(gpu_index_count, 1, 0, 0, 0)?;
                    }
                } else if matches!(item.kind, WallpaperKind::Image | WallpaperKind::Video)
                    && media_buf.is_some()
                {
                    rec.bind_graphics_pipeline(&pipe_media);
                    rec.bind_descriptor_sets(
                        PipelineBindPoint::Graphics,
                        &layout_media,
                        0,
                        &[&ds_media],
                        &[],
                    )?;
                    let pc_words: [u32; 14] = [
                        sim_time.to_bits(),
                        (w_u32 as f32).to_bits(),
                        (h_u32 as f32).to_bits(),
                        params.speed.to_bits(),
                        params.density.to_bits(),
                        params.palette_index(),
                        0,
                        media_dims.0,
                        media_dims.1,
                        params.fit.as_u32(),
                        0,
                        0,
                        0,
                        0,
                    ];
                    rec.push_constants(
                        &layout_media,
                        ShaderStageFlags::FRAGMENT,
                        0,
                        as_byte_slice(&pc_words),
                    )?;
                    rec.draw(3, 1, 0, 0)?;
                } else {
                    let active = addon_pipe.as_ref().unwrap_or(&pipe_2d);
                    rec.bind_graphics_pipeline(active);
                    let pc_words: [u32; 14] = [
                        sim_time.to_bits(),
                        (w_u32 as f32).to_bits(),
                        (h_u32 as f32).to_bits(),
                        params.speed.to_bits(),
                        params.density.to_bits(),
                        params.palette_index(),
                        shader_index(&item.source),
                        0,
                        0,
                        params.fit.as_u32(),
                        addon_uniforms[0].to_bits(),
                        addon_uniforms[1].to_bits(),
                        addon_uniforms[2].to_bits(),
                        addon_uniforms[3].to_bits(),
                    ];
                    rec.push_constants(
                        &layout_2d,
                        ShaderStageFlags::FRAGMENT,
                        0,
                        as_byte_slice(&pc_words),
                    )?;
                    rec.draw(3, 1, 0, 0)?;
                }

                if clock_buf.is_some() {
                    rec.bind_graphics_pipeline(&pipe_clock);
                    rec.bind_descriptor_sets(
                        PipelineBindPoint::Graphics,
                        &layout_media,
                        0,
                        &[&ds_clock],
                        &[],
                    )?;
                    let pc_clock: [u32; 14] = [
                        sim_time.to_bits(),
                        (w_u32 as f32).to_bits(),
                        (h_u32 as f32).to_bits(),
                        params.speed.to_bits(),
                        params.density.to_bits(),
                        params.palette_index(),
                        0,
                        w_u32,
                        h_u32,
                        2, // Stretch 1:1
                        0,
                        0,
                        0,
                        0,
                    ];
                    rec.push_constants(
                        &layout_media,
                        ShaderStageFlags::FRAGMENT,
                        0,
                        as_byte_slice(&pc_clock),
                    )?;
                    rec.draw(3, 1, 0, 0)?;
                }

                rec.end_render_pass()?;
                rec.finish()?;
            }

            let submit = SubmitInfo {
                wait_semaphores: &[&sem_available],
                wait_stages: &[PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT],
                command_buffers: &[&cmd_buf],
                signal_semaphores: &[&sem_finished],
            };
            queue.submit(&submit, Some(&fence))?;
            let _ = swapchain.present(&mut queue, acq.image_index, &[&sem_finished]);
            Ok(())
        })();

        if draw_res.is_err() {
            thread::sleep(Duration::from_millis(80));
        }

        needs_static_redraw = false;
        let target_frame = Duration::from_secs_f64(1.0 / f64::from(fps.clamp(15, 60)));
        let elapsed = frame_start.elapsed();
        if elapsed < target_frame {
            thread::sleep(target_frame - elapsed);
        }
    }

    let _ = queue.wait_idle();
    drop(gpu_vb);
    drop(gpu_ib);
    drop(addon_pipe);
    drop(framebuffers);
    drop(swapchain);
    win32::destroy_worker_host_window(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_vulkan_shaders_compile_to_valid_spirv() {
        for (name, src, stage) in [
            ("VK_VS_FULLSCREEN", VK_VS_FULLSCREEN, SpirvStage::Vertex),
            ("VK_FS_SHADER", VK_FS_SHADER, SpirvStage::Fragment),
            ("VK_FS_MEDIA", VK_FS_MEDIA, SpirvStage::Fragment),
            ("VK_VS_3D", VK_VS_3D, SpirvStage::Vertex),
            ("VK_FS_3D", VK_FS_3D, SpirvStage::Fragment),
        ] {
            let words = owpe_sl::glsl450_to_spirv(src, stage)
                .unwrap_or_else(|e| panic!("{name} failed GLSL->SPIR-V: {e}"));
            let code = SpirvCode::from_words(&words)
                .unwrap_or_else(|e| panic!("{name} failed SpirvCode validation: {e}"));
            assert!(code.words().len() >= 16, "{name} SPIR-V unexpectedly tiny");
        }
    }
}
