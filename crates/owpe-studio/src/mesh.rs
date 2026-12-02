use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use owpe_sdk::OwpeVertex3D;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Debug)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    #[inline]
    pub fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    #[inline]
    pub fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    #[inline]
    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline]
    pub fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    #[inline]
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    #[inline]
    pub fn normalize(self) -> Self {
        let l = self.len();
        if l > 1e-6 {
            self.scale(1.0 / l)
        } else {
            Self::new(0.0, 1.0, 0.0)
        }
    }
}

/// Column-major 4x4 matrix ready for OpenGL `uniform_matrix_4_f32_slice(..., false, &m)`.
pub type Mat4 = [f32; 16];

pub fn mat4_identity() -> Mat4 {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

pub fn mat4_mul(a: Mat4, b: Mat4) -> Mat4 {
    let mut out = [0.0f32; 16];
    for col in 0..4 {
        for row in 0..4 {
            out[col * 4 + row] = a[0 * 4 + row] * b[col * 4 + 0]
                + a[1 * 4 + row] * b[col * 4 + 1]
                + a[2 * 4 + row] * b[col * 4 + 2]
                + a[3 * 4 + row] * b[col * 4 + 3];
        }
    }
    out
}

pub fn mat4_translate(t: [f32; 3]) -> Mat4 {
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        t[0], t[1], t[2], 1.0,
    ]
}

pub fn mat4_scale(s: [f32; 3]) -> Mat4 {
    [
        s[0], 0.0, 0.0, 0.0,
        0.0, s[1], 0.0, 0.0,
        0.0, 0.0, s[2], 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

pub fn mat4_rot_x(rad: f32) -> Mat4 {
    let (s, c) = rad.sin_cos();
    [
        1.0, 0.0, 0.0, 0.0,
        0.0, c, s, 0.0,
        0.0, -s, c, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

pub fn mat4_rot_y(rad: f32) -> Mat4 {
    let (s, c) = rad.sin_cos();
    [
        c, 0.0, -s, 0.0,
        0.0, 1.0, 0.0, 0.0,
        s, 0.0, c, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

pub fn mat4_rot_z(rad: f32) -> Mat4 {
    let (s, c) = rad.sin_cos();
    [
        c, s, 0.0, 0.0,
        -s, c, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ]
}

pub fn mat4_perspective_rh(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y_rad * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        f / aspect.max(0.01), 0.0, 0.0, 0.0,
        0.0, f, 0.0, 0.0,
        0.0, 0.0, (far + near) * nf, -1.0,
        0.0, 0.0, 2.0 * far * near * nf, 0.0,
    ]
}

pub fn mat4_look_at_rh(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> Mat4 {
    let e = Vec3::new(eye[0], eye[1], eye[2]);
    let t = Vec3::new(target[0], target[1], target[2]);
    let u = Vec3::new(up[0], up[1], up[2]);
    let f = t.sub(e).normalize();
    let s = f.cross(u).normalize();
    let up_n = s.cross(f);
    [
        s.x, up_n.x, -f.x, 0.0,
        s.y, up_n.y, -f.y, 0.0,
        s.z, up_n.z, -f.z, 0.0,
        -s.dot(e), -up_n.dot(e), f.dot(e), 1.0,
    ]
}

pub fn transform_point(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

pub fn transform_dir(m: &Mat4, d: [f32; 3]) -> [f32; 3] {
    let v = Vec3::new(
        m[0] * d[0] + m[4] * d[1] + m[8] * d[2],
        m[1] * d[0] + m[5] * d[1] + m[9] * d[2],
        m[2] * d[0] + m[6] * d[1] + m[10] * d[2],
    )
    .normalize();
    [v.x, v.y, v.z]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrimitiveKind {
    TorusKnot,
    Sphere,
    Cube,
    Cylinder,
    Torus,
    Octahedron,
}

impl PrimitiveKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::TorusKnot => "Torus Knot",
            Self::Sphere => "UV Sphere",
            Self::Cube => "Cube",
            Self::Cylinder => "Cylinder",
            Self::Torus => "Torus Ring",
            Self::Octahedron => "Octahedron",
        }
    }

    pub const ALL: [PrimitiveKind; 6] = [
        Self::TorusKnot,
        Self::Sphere,
        Self::Cube,
        Self::Cylinder,
        Self::Torus,
        Self::Octahedron,
    ];
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum MeshSource {
    Primitive(PrimitiveKind),
    ObjFile(String),
    GltfFile(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transform3D {
    pub position: [f32; 3],
    pub rotation_deg: [f32; 3],
    pub scale: [f32; 3],
}

impl Default for Transform3D {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            rotation_deg: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        }
    }
}

impl Transform3D {
    pub fn matrix(&self) -> Mat4 {
        let t = mat4_translate(self.position);
        let rx = mat4_rot_x(self.rotation_deg[0].to_radians());
        let ry = mat4_rot_y(self.rotation_deg[1].to_radians());
        let rz = mat4_rot_z(self.rotation_deg[2].to_radians());
        let s = mat4_scale(self.scale);
        mat4_mul(t, mat4_mul(ry, mat4_mul(rx, mat4_mul(rz, s))))
    }
}

#[derive(Clone, Debug)]
pub struct MeshData {
    pub vertices: Vec<OwpeVertex3D>,
    pub indices: Vec<u32>,
}

impl MeshData {
    pub fn tri_count(&self) -> usize {
        self.indices.len() / 3
    }
}

pub fn default_object_color() -> [f32; 3] {
    [0.84, 0.82, 0.78]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneObject {
    pub id: u64,
    pub name: String,
    pub source: MeshSource,
    pub transform: Transform3D,
    #[serde(default = "default_object_color")]
    pub color: [f32; 3],
    pub visible: bool,
    #[serde(skip)]
    pub mesh: Option<MeshData>,
}

impl SceneObject {
    pub fn ensure_mesh(&mut self) {
        if self.mesh.is_some() {
            return;
        }
        self.mesh = match &self.source {
            MeshSource::Primitive(kind) => Some(build_primitive(*kind)),
            MeshSource::ObjFile(path) => load_obj_file(Path::new(path)).ok(),
            MeshSource::GltfFile(path) => load_gltf_file(Path::new(path)).ok().map(|(m, _)| m),
        };
    }
}

pub fn build_primitive(kind: PrimitiveKind) -> MeshData {
    match kind {
        PrimitiveKind::TorusKnot => build_torus_knot(),
        PrimitiveKind::Sphere => build_sphere(48, 32),
        PrimitiveKind::Cube => build_cube(),
        PrimitiveKind::Cylinder => build_cylinder(48),
        PrimitiveKind::Torus => build_torus(64, 32, 0.72, 0.24),
        PrimitiveKind::Octahedron => build_octahedron(),
    }
}

fn build_torus_knot() -> MeshData {
    let seg_u = 160usize;
    let seg_v = 36usize;
    let tube_r = 0.22f32;
    let mut vertices = Vec::with_capacity(seg_u * seg_v);
    let mut indices = Vec::with_capacity(seg_u * seg_v * 6);

    let knot_point = |t: f32| -> Vec3 {
        let p = 2.0 * t;
        let q = 3.0 * t;
        let r = 0.65 + 0.28 * q.cos();
        Vec3::new(r * p.cos(), 0.32 * q.sin(), r * p.sin())
    };

    for iu in 0..seg_u {
        let t = (iu as f32 / seg_u as f32) * std::f32::consts::TAU;
        let c = knot_point(t);
        let c_next = knot_point(t + 0.002);
        let tangent = c_next.sub(c).normalize();
        let up = if tangent.y.abs() < 0.9 {
            Vec3::new(0.0, 1.0, 0.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let binormal = tangent.cross(up).normalize();
        let normal_ref = binormal.cross(tangent).normalize();

        for iv in 0..seg_v {
            let phi = (iv as f32 / seg_v as f32) * std::f32::consts::TAU;
            let (sp, cp) = phi.sin_cos();
            let out_n = normal_ref.scale(cp).add(binormal.scale(sp)).normalize();
            let pos = c.add(out_n.scale(tube_r));
            vertices.push(OwpeVertex3D {
                pos: [pos.x, pos.y, pos.z],
                normal: [out_n.x, out_n.y, out_n.z],
            });
        }
    }

    for iu in 0..seg_u {
        let iu_next = (iu + 1) % seg_u;
        for iv in 0..seg_v {
            let iv_next = (iv + 1) % seg_v;
            let a = (iu * seg_v + iv) as u32;
            let b = (iu_next * seg_v + iv) as u32;
            let c = (iu_next * seg_v + iv_next) as u32;
            let d = (iu * seg_v + iv_next) as u32;
            indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }

    normalize_vertices(&mut vertices);
    MeshData { vertices, indices }
}

fn build_sphere(slices: usize, stacks: usize) -> MeshData {
    let mut vertices = Vec::with_capacity((stacks + 1) * (slices + 1));
    let mut indices = Vec::with_capacity(stacks * slices * 6);
    let r = 0.85f32;
    for st in 0..=stacks {
        let v = st as f32 / stacks as f32;
        let phi = v * std::f32::consts::PI;
        let (sp, cp) = phi.sin_cos();
        for sl in 0..=slices {
            let u = sl as f32 / slices as f32;
            let theta = u * std::f32::consts::TAU;
            let (st_a, ct_a) = theta.sin_cos();
            let nx = sp * ct_a;
            let ny = cp;
            let nz = sp * st_a;
            vertices.push(OwpeVertex3D {
                pos: [nx * r, ny * r, nz * r],
                normal: [nx, ny, nz],
            });
        }
    }
    let stride = slices + 1;
    for st in 0..stacks {
        for sl in 0..slices {
            let a = (st * stride + sl) as u32;
            let b = ((st + 1) * stride + sl) as u32;
            let c = ((st + 1) * stride + sl + 1) as u32;
            let d = (st * stride + sl + 1) as u32;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
    MeshData { vertices, indices }
}

fn build_cube() -> MeshData {
    let s = 0.65f32;
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, 1.0], [[-s, -s, s], [s, -s, s], [s, s, s], [-s, s, s]]),
        ([0.0, 0.0, -1.0], [[s, -s, -s], [-s, -s, -s], [-s, s, -s], [s, s, -s]]),
        ([1.0, 0.0, 0.0], [[s, -s, s], [s, -s, -s], [s, s, -s], [s, s, s]]),
        ([-1.0, 0.0, 0.0], [[-s, -s, -s], [-s, -s, s], [-s, s, s], [-s, s, -s]]),
        ([0.0, 1.0, 0.0], [[-s, s, s], [s, s, s], [s, s, -s], [-s, s, -s]]),
        ([0.0, -1.0, 0.0], [[-s, -s, -s], [s, -s, -s], [s, -s, s], [-s, -s, s]]),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (n, quad) in faces {
        let base = vertices.len() as u32;
        for p in quad {
            vertices.push(OwpeVertex3D { pos: p, normal: n });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshData { vertices, indices }
}

fn build_cylinder(segs: usize) -> MeshData {
    let r = 0.55f32;
    let h = 0.72f32;
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    // Side wall
    for i in 0..=segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        let (sa, ca) = a.sin_cos();
        vertices.push(OwpeVertex3D {
            pos: [ca * r, -h, sa * r],
            normal: [ca, 0.0, sa],
        });
        vertices.push(OwpeVertex3D {
            pos: [ca * r, h, sa * r],
            normal: [ca, 0.0, sa],
        });
    }
    for i in 0..segs {
        let b = (i * 2) as u32;
        indices.extend_from_slice(&[b, b + 1, b + 3, b, b + 3, b + 2]);
    }

    // Top & bottom caps
    for (y, ny, flip) in [(h, 1.0f32, false), (-h, -1.0f32, true)] {
        let center_idx = vertices.len() as u32;
        vertices.push(OwpeVertex3D {
            pos: [0.0, y, 0.0],
            normal: [0.0, ny, 0.0],
        });
        let ring_start = vertices.len() as u32;
        for i in 0..=segs {
            let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
            let (sa, ca) = a.sin_cos();
            vertices.push(OwpeVertex3D {
                pos: [ca * r, y, sa * r],
                normal: [0.0, ny, 0.0],
            });
        }
        for i in 0..segs as u32 {
            if flip {
                indices.extend_from_slice(&[center_idx, ring_start + i, ring_start + i + 1]);
            } else {
                indices.extend_from_slice(&[center_idx, ring_start + i + 1, ring_start + i]);
            }
        }
    }

    MeshData { vertices, indices }
}

fn build_torus(major_segs: usize, minor_segs: usize, major_r: f32, minor_r: f32) -> MeshData {
    let mut vertices = Vec::with_capacity(major_segs * minor_segs);
    let mut indices = Vec::with_capacity(major_segs * minor_segs * 6);
    for i in 0..major_segs {
        let u = (i as f32 / major_segs as f32) * std::f32::consts::TAU;
        let (su, cu) = u.sin_cos();
        for j in 0..minor_segs {
            let v = (j as f32 / minor_segs as f32) * std::f32::consts::TAU;
            let (sv, cv) = v.sin_cos();
            let rr = major_r + minor_r * cv;
            let pos = [rr * cu, minor_r * sv, rr * su];
            let nrm = [cv * cu, sv, cv * su];
            vertices.push(OwpeVertex3D { pos, normal: nrm });
        }
    }
    for i in 0..major_segs {
        let ni = (i + 1) % major_segs;
        for j in 0..minor_segs {
            let nj = (j + 1) % minor_segs;
            let a = (i * minor_segs + j) as u32;
            let b = (ni * minor_segs + j) as u32;
            let c = (ni * minor_segs + nj) as u32;
            let d = (i * minor_segs + nj) as u32;
            indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }
    MeshData { vertices, indices }
}

fn build_octahedron() -> MeshData {
    let s = 0.85f32;
    let pts = [
        Vec3::new(0.0, s, 0.0),
        Vec3::new(s, 0.0, 0.0),
        Vec3::new(0.0, 0.0, s),
        Vec3::new(-s, 0.0, 0.0),
        Vec3::new(0.0, 0.0, -s),
        Vec3::new(0.0, -s, 0.0),
    ];
    let tris = [
        [0, 2, 1],
        [0, 3, 2],
        [0, 4, 3],
        [0, 1, 4],
        [5, 1, 2],
        [5, 2, 3],
        [5, 3, 4],
        [5, 4, 1],
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(24);
    for [a, b, c] in tris {
        let pa = pts[a];
        let pb = pts[b];
        let pc = pts[c];
        let n = pb.sub(pa).cross(pc.sub(pa)).normalize();
        let base = vertices.len() as u32;
        for p in [pa, pb, pc] {
            vertices.push(OwpeVertex3D {
                pos: [p.x, p.y, p.z],
                normal: [n.x, n.y, n.z],
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    MeshData { vertices, indices }
}

pub fn load_obj_file(path: &Path) -> Result<MeshData, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open OBJ: {e}"))?;
    let reader = BufReader::new(file);
    let mut positions = Vec::new();
    let mut indices = Vec::new();

    for line in reader.lines().map_while(Result::ok) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("v") => {
                if let (Some(xs), Some(ys), Some(zs)) = (parts.next(), parts.next(), parts.next()) {
                    if let (Ok(x), Ok(y), Ok(z)) = (xs.parse::<f32>(), ys.parse::<f32>(), zs.parse::<f32>()) {
                        if x.is_finite() && y.is_finite() && z.is_finite() {
                            positions.push(Vec3::new(x, y, z));
                        }
                    }
                }
            }
            Some("f") => {
                let mut poly = Vec::new();
                for tok in parts {
                    let v_str = tok.split('/').next().unwrap_or("");
                    if let Ok(idx) = v_str.parse::<isize>() {
                        let resolved = if idx > 0 {
                            (idx - 1) as usize
                        } else if idx < 0 {
                            positions.len().saturating_sub((-idx) as usize)
                        } else {
                            continue;
                        };
                        if resolved < positions.len() {
                            poly.push(resolved as u32);
                        }
                    }
                }
                if poly.len() >= 3 {
                    for i in 1..(poly.len() - 1) {
                        indices.extend_from_slice(&[poly[0], poly[i], poly[i + 1]]);
                    }
                }
            }
            _ => {}
        }
    }

    if positions.is_empty() || indices.is_empty() {
        return Err("OBJ file contains no valid triangles.".into());
    }

    let mut normals = vec![Vec3::default(); positions.len()];
    for tri in indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let n = positions[i1]
            .sub(positions[i0])
            .cross(positions[i2].sub(positions[i0]));
        normals[i0] = normals[i0].add(n);
        normals[i1] = normals[i1].add(n);
        normals[i2] = normals[i2].add(n);
    }

    let mut vertices: Vec<OwpeVertex3D> = positions
        .into_iter()
        .zip(normals)
        .map(|(p, n)| {
            let nn = n.normalize();
            OwpeVertex3D {
                pos: [p.x, p.y, p.z],
                normal: [nn.x, nn.y, nn.z],
            }
        })
        .collect();

    normalize_vertices(&mut vertices);
    Ok(MeshData { vertices, indices })
}

/// Loads a `.glb` or `.gltf` 3D model, flattens all mesh primitives, computes smooth normals
/// when absent, normalizes bounds, and returns an optional base PBR color.
pub fn load_gltf_file(path: &Path) -> Result<(MeshData, Option<[f32; 3]>), String> {
    let (doc, buffers, _) =
        gltf::import(path).map_err(|e| format!("Failed to import glTF/GLB: {e}"))?;

    let mut vertices: Vec<OwpeVertex3D> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut first_color: Option<[f32; 3]> = None;

    for mesh in doc.meshes() {
        for prim in mesh.primitives() {
            if first_color.is_none() {
                let pbr = prim.material().pbr_metallic_roughness();
                let c = pbr.base_color_factor();
                first_color = Some([c[0], c[1], c[2]]);
            }
            let reader = prim.reader(|buf| buffers.get(buf.index()).map(|d| d.0.as_slice()));
            let Some(pos_iter) = reader.read_positions() else {
                continue;
            };
            let positions: Vec<[f32; 3]> = pos_iter.collect();
            if positions.is_empty() {
                continue;
            }
            let base_v = vertices.len() as u32;
            let mut prim_indices: Vec<u32> = if let Some(ind_iter) = reader.read_indices() {
                ind_iter.into_u32().collect()
            } else {
                (0..positions.len() as u32).collect()
            };
            if prim_indices.len() < 3 {
                continue;
            }
            // Trim trailing incomplete triangle if any
            let valid_len = (prim_indices.len() / 3) * 3;
            prim_indices.truncate(valid_len);

            let normals: Vec<[f32; 3]> = if let Some(nrm_iter) = reader.read_normals() {
                nrm_iter.collect()
            } else {
                let mut acc = vec![Vec3::default(); positions.len()];
                for tri in prim_indices.chunks_exact(3) {
                    let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                    if i0 < positions.len() && i1 < positions.len() && i2 < positions.len() {
                        let p0 = Vec3::new(positions[i0][0], positions[i0][1], positions[i0][2]);
                        let p1 = Vec3::new(positions[i1][0], positions[i1][1], positions[i1][2]);
                        let p2 = Vec3::new(positions[i2][0], positions[i2][1], positions[i2][2]);
                        let n = p1.sub(p0).cross(p2.sub(p0));
                        acc[i0] = acc[i0].add(n);
                        acc[i1] = acc[i1].add(n);
                        acc[i2] = acc[i2].add(n);
                    }
                }
                acc.into_iter()
                    .map(|v| {
                        let nn = v.normalize();
                        [nn.x, nn.y, nn.z]
                    })
                    .collect()
            };

            for (p, n) in positions.into_iter().zip(normals.into_iter()) {
                vertices.push(OwpeVertex3D { pos: p, normal: n });
            }
            for idx in prim_indices {
                indices.push(base_v + idx);
            }
        }
    }

    if vertices.is_empty() || indices.is_empty() {
        return Err("glTF/GLB file contains no valid triangles.".into());
    }

    normalize_vertices(&mut vertices);
    Ok((MeshData { vertices, indices }, first_color))
}

pub fn normalize_vertices(vertices: &mut [OwpeVertex3D]) {
    if vertices.is_empty() {
        return;
    }
    let mut min_v = vertices[0].pos;
    let mut max_v = vertices[0].pos;
    for v in vertices.iter() {
        for k in 0..3 {
            min_v[k] = min_v[k].min(v.pos[k]);
            max_v[k] = max_v[k].max(v.pos[k]);
        }
    }
    let center = [
        (min_v[0] + max_v[0]) * 0.5,
        (min_v[1] + max_v[1]) * 0.5,
        (min_v[2] + max_v[2]) * 0.5,
    ];
    let mut max_r = 0.001f32;
    for v in vertices.iter_mut() {
        for k in 0..3 {
            v.pos[k] -= center[k];
        }
        let r = (v.pos[0] * v.pos[0] + v.pos[1] * v.pos[1] + v.pos[2] * v.pos[2]).sqrt();
        max_r = max_r.max(r);
    }
    let inv = 1.0 / max_r;
    for v in vertices.iter_mut() {
        for k in 0..3 {
            v.pos[k] *= inv;
        }
    }
}

/// Bakes all visible scene objects with their world transforms into a single Wavefront `.obj` string.
pub fn bake_scene_to_obj(objects: &[SceneObject]) -> Result<String, String> {
    let mut out = String::from("# Generated by OWPE Studio\n");
    let mut v_offset: usize = 1;
    let mut total_tris: usize = 0;

    for obj in objects.iter().filter(|o| o.visible) {
        let Some(mesh) = obj.mesh.as_ref() else {
            continue;
        };
        let m = obj.transform.matrix();
        out.push_str(&format!("\no {}\n", obj.name.replace(' ', "_")));
        for v in &mesh.vertices {
            let p = transform_point(&m, v.pos);
            let n = transform_dir(&m, v.normal);
            out.push_str(&format!("v {:.6} {:.6} {:.6}\n", p[0], p[1], p[2]));
            out.push_str(&format!("vn {:.6} {:.6} {:.6}\n", n[0], n[1], n[2]));
        }
        for tri in mesh.indices.chunks_exact(3) {
            let a = tri[0] as usize + v_offset;
            let b = tri[1] as usize + v_offset;
            let c = tri[2] as usize + v_offset;
            out.push_str(&format!("f {a}//{a} {b}//{b} {c}//{c}\n"));
            total_tris += 1;
        }
        v_offset += mesh.vertices.len();
    }

    if total_tris == 0 {
        return Err("No visible 3D meshes in scene to export.".into());
    }
    Ok(out)
}

pub fn write_obj_to_path(objects: &[SceneObject], path: &Path) -> Result<(), String> {
    let content = bake_scene_to_obj(objects)?;
    let mut f = File::create(path).map_err(|e| format!("Failed to create OBJ file: {e}"))?;
    f.write_all(content.as_bytes())
        .map_err(|e| format!("Failed to write OBJ file: {e}"))
}
