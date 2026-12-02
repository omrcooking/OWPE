use owpe_sdk::{export_owpe_3d_addon, Owpe3DAddon, OwpeFrameContext, OwpeMesh3DView, OwpeVertex3D};
use std::fs::File;
use std::io::{BufRead, BufReader};

#[derive(Clone, Copy, Default)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Vec3 {
    #[inline]
    const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    #[inline]
    fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
    #[inline]
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline]
    fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    #[inline]
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    #[inline]
    fn normalize(self) -> Self {
        let l = self.len();
        if l > 1e-6 {
            self.scale(1.0 / l)
        } else {
            Self::new(0.0, 1.0, 0.0)
        }
    }
}

struct Owpe3DGpuAddon {
    vertices: Vec<OwpeVertex3D>,
    indices: Vec<u32>,
    revision: u64,
    loaded_model_path: String,
}

impl Owpe3DGpuAddon {
    /// Generates a high-resolution, silky-smooth 3D Torus Knot (220x48 = 21,120 triangles)
    /// rendered natively on the GPU via DirectX 12.
    fn build_torus_knot() -> (Vec<OwpeVertex3D>, Vec<u32>) {
        let seg_u = 220usize;
        let seg_v = 48usize;
        let tube_r = 0.23f32;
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

        Self::normalize_vertices(&mut vertices);
        (vertices, indices)
    }

    /// Loads any Wavefront `.obj` 3D model, triangulates polygons, normalizes bounds, and computes smooth normals.
    fn load_obj(path: &str) -> Option<(Vec<OwpeVertex3D>, Vec<u32>)> {
        let file = File::open(path).ok()?;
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
                    let x: f32 = parts.next()?.parse().ok()?;
                    let y: f32 = parts.next()?.parse().ok()?;
                    let z: f32 = parts.next()?.parse().ok()?;
                    if x.is_finite() && y.is_finite() && z.is_finite() {
                        positions.push(Vec3::new(x, y, z));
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
            return None;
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

        Self::normalize_vertices(&mut vertices);
        Some((vertices, indices))
    }

    fn normalize_vertices(vertices: &mut [OwpeVertex3D]) {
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
        let inv = 1.05 / max_r;
        for v in vertices.iter_mut() {
            for k in 0..3 {
                v.pos[k] *= inv;
            }
        }
    }
}

impl Owpe3DAddon for Owpe3DGpuAddon {
    fn new() -> Self {
        let (vertices, indices) = Self::build_torus_knot();
        Self {
            vertices,
            indices,
            revision: 1,
            loaded_model_path: String::new(),
        }
    }

    fn update_mesh(&mut self, ctx: &OwpeFrameContext) -> OwpeMesh3DView {
        let requested = ctx.asset_path().unwrap_or("");
        if requested != self.loaded_model_path {
            self.loaded_model_path = requested.to_string();
            if requested.is_empty() {
                let (v, i) = Self::build_torus_knot();
                self.vertices = v;
                self.indices = i;
                self.revision += 1;
            } else if let Some((v, i)) = Self::load_obj(requested) {
                self.vertices = v;
                self.indices = i;
                self.revision += 1;
            }
        }

        OwpeMesh3DView {
            vertices_ptr: self.vertices.as_ptr(),
            vertex_count: self.vertices.len() as u32,
            indices_ptr: self.indices.as_ptr(),
            index_count: self.indices.len() as u32,
            revision: self.revision,
        }
    }
}

export_owpe_3d_addon!(Owpe3DGpuAddon);
