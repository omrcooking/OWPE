use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use eframe::egui;
use eframe::egui_glow;
use glow::HasContext;

use crate::mesh::{mat4_look_at_rh, mat4_mul, mat4_perspective_rh, Mat4, MeshData};

const STUDIO_VS_3D: &str = r#"#version 330 core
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

const STUDIO_FS_3D: &str = r#"#version 330 core
in vec3 v_world_pos;
in vec3 v_world_nrm;
out vec4 fragColor;

uniform vec4 u_cam_pos;   // xyz, time
uniform vec4 u_base_col;  // rgb, selected (1.0 if selected)
uniform vec4 u_rim_col;   // rgb, rim_strength
uniform vec4 u_bg_col;    // rgb, is_floor (1.0 if floor)

void main() {
    vec3 bg = u_bg_col.rgb;
    if (u_bg_col.w > 0.5) {
        vec2 g = abs(fract(v_world_pos.xz * 1.0 - 0.5) - 0.5) / max(fwidth(v_world_pos.xz * 1.0), vec2(0.0001));
        float minor_line = 1.0 - min(min(g.x, g.y), 1.0);
        vec2 g5 = abs(fract(v_world_pos.xz * 0.2 - 0.5) - 0.5) / max(fwidth(v_world_pos.xz * 0.2), vec2(0.0001));
        float major_line = 1.0 - min(min(g5.x, g5.y), 1.0);
        float axis_x = 1.0 - smoothstep(0.0, 0.028, abs(v_world_pos.z));
        float axis_z = 1.0 - smoothstep(0.0, 0.028, abs(v_world_pos.x));
        float radial = clamp(1.0 - length(v_world_pos.xz) / 9.0, 0.0, 1.0);
        radial *= radial;
        vec3 col = mix(bg, mix(bg, u_base_col.rgb, 0.16), minor_line * radial * 0.65);
        col = mix(col, mix(bg, u_base_col.rgb, 0.34), major_line * radial * 0.85);
        col = mix(col, vec3(0.85, 0.26, 0.15), axis_x * radial * 0.55);
        col = mix(col, vec3(0.28, 0.52, 0.78), axis_z * radial * 0.55);
        fragColor = vec4(col, 1.0);
        return;
    }

    vec3 n = normalize(v_world_nrm);
    if (!gl_FrontFacing) n = -n;
    vec3 v = normalize(u_cam_pos.xyz - v_world_pos);
    vec3 l1 = normalize(vec3(2.8, 3.6, 3.2));
    vec3 l2 = normalize(vec3(-2.6, 1.5, -2.0));
    vec3 l3 = normalize(vec3(0.0, -2.2, 1.4));

    float ndl1 = max(dot(n, l1), 0.0);
    float ndl2 = max(dot(n, l2), 0.0);
    float ndl3 = max(dot(n, l3), 0.0);

    vec3 h1 = normalize(l1 + v);
    float spec = pow(max(dot(n, h1), 0.0), 48.0);
    float fresnel = pow(1.0 - max(dot(n, v), 0.0), 2.8);

    vec3 base_c = u_base_col.rgb;
    vec3 lit = base_c * (0.16 + ndl1 * 0.72 + ndl2 * 0.24 + ndl3 * 0.09);
    lit += vec3(0.96, 0.95, 0.92) * spec * 0.42;
    lit += u_rim_col.rgb * fresnel * (0.35 + u_rim_col.w * 0.75);

    if (u_base_col.w > 0.5) {
        // Subtle warm vermilion selection rim
        lit += vec3(0.85, 0.26, 0.15) * fresnel * 0.55;
    }

    float dist = length(u_cam_pos.xyz - v_world_pos);
    float fog = clamp((dist - 10.0) / 14.0, 0.0, 0.65);
    lit = mix(lit, bg, fog);
    fragColor = vec4(lit, 1.0);
}
"#;

pub fn palette_colors(idx: u32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    match idx {
        1 => ([0.92, 0.90, 0.86], [0.22, 0.21, 0.19], [0.85, 0.26, 0.15]), // Paper
        2 => ([0.08, 0.10, 0.13], [0.76, 0.80, 0.85], [0.88, 0.48, 0.25]), // Slate
        3 => ([0.08, 0.07, 0.06], [0.85, 0.68, 0.42], [0.91, 0.42, 0.17]), // Amber
        4 => ([0.08, 0.10, 0.09], [0.74, 0.79, 0.73], [0.79, 0.42, 0.23]), // Moss
        _ => ([0.09, 0.09, 0.08], [0.84, 0.82, 0.78], [0.85, 0.26, 0.15]), // Obsidian
    }
}

struct GpuMesh {
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    index_count: i32,
}

pub struct DrawItem {
    pub object_id: u64,
    pub model: Mat4,
    pub color: [f32; 3],
    pub selected: bool,
    pub mesh: Arc<MeshData>,
}

pub struct ViewportDrawParams {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub time: f32,
    pub bg_color: [f32; 3],
    pub rim_color: [f32; 3],
    pub rim_strength: f32,
    pub show_grid: bool,
    pub wireframe: bool,
    pub items: Vec<DrawItem>,
}

pub struct GlViewportRenderer {
    program: glow::Program,
    floor_vao: glow::VertexArray,
    _floor_vbo: glow::Buffer,
    _floor_ebo: glow::Buffer,
    meshes: HashMap<u64, GpuMesh>,
}

impl GlViewportRenderer {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let program = compile_program(gl, STUDIO_VS_3D, STUDIO_FS_3D)?;

            let floor_verts: [[f32; 6]; 4] = [
                [-10.0, -1.25, -10.0, 0.0, 1.0, 0.0],
                [10.0, -1.25, -10.0, 0.0, 1.0, 0.0],
                [10.0, -1.25, 10.0, 0.0, 1.0, 0.0],
                [-10.0, -1.25, 10.0, 0.0, 1.0, 0.0],
            ];
            let floor_indices: [u32; 6] = [0, 1, 2, 0, 2, 3];

            let floor_vao = gl.create_vertex_array()?;
            let floor_vbo = gl.create_buffer()?;
            let floor_ebo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(floor_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(floor_vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                std::slice::from_raw_parts(
                    floor_verts.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(&floor_verts),
                ),
                glow::STATIC_DRAW,
            );
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(floor_ebo));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                std::slice::from_raw_parts(
                    floor_indices.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(&floor_indices),
                ),
                glow::STATIC_DRAW,
            );
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 24, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, 24, 12);
            gl.bind_vertex_array(None);

            Ok(Self {
                program,
                floor_vao,
                _floor_vbo: floor_vbo,
                _floor_ebo: floor_ebo,
                meshes: HashMap::new(),
            })
        }
    }

    fn ensure_uploaded(&mut self, gl: &glow::Context, id: u64, mesh: &MeshData) {
        if self.meshes.contains_key(&id) {
            return;
        }
        unsafe {
            let Ok(vao) = gl.create_vertex_array() else { return };
            let Ok(vbo) = gl.create_buffer() else { return };
            let Ok(ebo) = gl.create_buffer() else { return };

            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                std::slice::from_raw_parts(
                    mesh.vertices.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(mesh.vertices.as_slice()),
                ),
                glow::STATIC_DRAW,
            );
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                std::slice::from_raw_parts(
                    mesh.indices.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(mesh.indices.as_slice()),
                ),
                glow::STATIC_DRAW,
            );
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, 24, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, 24, 12);
            gl.bind_vertex_array(None);

            self.meshes.insert(
                id,
                GpuMesh {
                    vao,
                    vbo,
                    ebo,
                    index_count: mesh.indices.len() as i32,
                },
            );
        }
    }

    pub fn paint(&mut self, gl: &glow::Context, rect: egui::Rect, params: &ViewportDrawParams) {
        // Upload any new meshes
        for item in &params.items {
            self.ensure_uploaded(gl, item.object_id, &item.mesh);
        }
        // Evict deleted meshes
        self.meshes.retain(|id, gpu| {
            let keep = params.items.iter().any(|it| it.object_id == *id);
            if !keep {
                unsafe {
                    gl.delete_vertex_array(gpu.vao);
                    gl.delete_buffer(gpu.vbo);
                    gl.delete_buffer(gpu.ebo);
                }
            }
            keep
        });

        let aspect = (rect.width() / rect.height().max(1.0)).max(0.1);
        let cp = params.pitch.cos();
        let cam_pos = [
            params.distance * cp * params.yaw.sin(),
            params.distance * params.pitch.sin(),
            params.distance * cp * params.yaw.cos(),
        ];
        let view = mat4_look_at_rh(cam_pos, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let proj = mat4_perspective_rh(42.0f32.to_radians(), aspect, 0.1, 100.0);
        let vp = mat4_mul(proj, view);
        let bg_rgb = params.bg_color;
        let rim_rgb = params.rim_color;
        let grid_tint = if (bg_rgb[0] + bg_rgb[1] + bg_rgb[2]) > 1.5 {
            [0.20, 0.19, 0.18]
        } else {
            [0.84, 0.82, 0.78]
        };

        unsafe {
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.clear_color(bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);

            gl.use_program(Some(self.program));
            let loc_mvp = gl.get_uniform_location(self.program, "u_mvp");
            let loc_model = gl.get_uniform_location(self.program, "u_model");
            let loc_cam = gl.get_uniform_location(self.program, "u_cam_pos");
            let loc_base = gl.get_uniform_location(self.program, "u_base_col");
            let loc_rim = gl.get_uniform_location(self.program, "u_rim_col");
            let loc_bg = gl.get_uniform_location(self.program, "u_bg_col");

            gl.uniform_4_f32(loc_cam.as_ref(), cam_pos[0], cam_pos[1], cam_pos[2], params.time);
            gl.uniform_4_f32(loc_rim.as_ref(), rim_rgb[0], rim_rgb[1], rim_rgb[2], params.rim_strength);

            if params.show_grid {
                gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
                let id = crate::mesh::mat4_identity();
                gl.uniform_4_f32(loc_base.as_ref(), grid_tint[0], grid_tint[1], grid_tint[2], 0.0);
                gl.uniform_4_f32(loc_bg.as_ref(), bg_rgb[0], bg_rgb[1], bg_rgb[2], 1.0);
                gl.uniform_matrix_4_f32_slice(loc_mvp.as_ref(), false, &vp);
                gl.uniform_matrix_4_f32_slice(loc_model.as_ref(), false, &id);
                gl.bind_vertex_array(Some(self.floor_vao));
                gl.draw_elements(glow::TRIANGLES, 6, glow::UNSIGNED_INT, 0);
            }

            if params.wireframe {
                gl.polygon_mode(glow::FRONT_AND_BACK, glow::LINE);
            } else {
                gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
            }

            for item in &params.items {
                if let Some(gpu) = self.meshes.get(&item.object_id) {
                    let mvp = mat4_mul(vp, item.model);
                    gl.uniform_4_f32(
                        loc_base.as_ref(),
                        item.color[0],
                        item.color[1],
                        item.color[2],
                        if item.selected { 1.0 } else { 0.0 },
                    );
                    gl.uniform_4_f32(loc_bg.as_ref(), bg_rgb[0], bg_rgb[1], bg_rgb[2], 0.0);
                    gl.uniform_matrix_4_f32_slice(loc_mvp.as_ref(), false, &mvp);
                    gl.uniform_matrix_4_f32_slice(loc_model.as_ref(), false, &item.model);
                    gl.bind_vertex_array(Some(gpu.vao));
                    gl.draw_elements(glow::TRIANGLES, gpu.index_count, glow::UNSIGNED_INT, 0);
                }
            }

            // Restore polygon mode & depth state for egui
            gl.polygon_mode(glow::FRONT_AND_BACK, glow::FILL);
            gl.bind_vertex_array(None);
            gl.use_program(None);
            gl.disable(glow::DEPTH_TEST);
        }
    }
}

unsafe fn compile_program(
    gl: &glow::Context,
    vs_src: &str,
    fs_src: &str,
) -> Result<glow::Program, String> {
    let vs = gl.create_shader(glow::VERTEX_SHADER)?;
    gl.shader_source(vs, vs_src);
    gl.compile_shader(vs);
    if !gl.get_shader_compile_status(vs) {
        let log = gl.get_shader_info_log(vs);
        gl.delete_shader(vs);
        return Err(format!("Studio VS compile error: {log}"));
    }

    let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
    gl.shader_source(fs, fs_src);
    gl.compile_shader(fs);
    if !gl.get_shader_compile_status(fs) {
        let log = gl.get_shader_info_log(fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        return Err(format!("Studio FS compile error: {log}"));
    }

    let prog = gl.create_program()?;
    gl.attach_shader(prog, vs);
    gl.attach_shader(prog, fs);
    gl.link_program(prog);
    gl.delete_shader(vs);
    gl.delete_shader(fs);
    if !gl.get_program_link_status(prog) {
        let log = gl.get_program_info_log(prog);
        gl.delete_program(prog);
        return Err(format!("Studio program link error: {log}"));
    }
    Ok(prog)
}

pub fn make_viewport_callback(
    renderer: Arc<Mutex<GlViewportRenderer>>,
    rect: egui::Rect,
    params: ViewportDrawParams,
) -> egui::PaintCallback {
    egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |_info, painter| {
            if let Ok(mut r) = renderer.lock() {
                r.paint(painter.gl(), rect, &params);
            }
        })),
    }
}
