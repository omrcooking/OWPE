use owpe_sdk::{export_owpe_addon, OwpeAddon, OwpeFrameContext};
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
    #[inline]
    fn rotate_y(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x * c + self.z * s, self.y, -self.x * s + self.z * c)
    }
    #[inline]
    fn rotate_x(self, a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Self::new(self.x, self.y * c - self.z * s, self.y * s + self.z * c)
    }
}

struct Mesh3D {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    triangles: Vec<[usize; 3]>,
}

impl Mesh3D {
    /// Generates a smooth, outward-facing 3D Torus Knot (p=2, q=3) with analytic vertex normals.
    fn torus_knot() -> Self {
        let seg_u = 128usize;
        let seg_v = 24usize;
        let tube_r = 0.23f32;
        let mut positions = Vec::with_capacity(seg_u * seg_v);
        let mut normals = Vec::with_capacity(seg_u * seg_v);
        let mut triangles = Vec::with_capacity(seg_u * seg_v * 2);

        let knot_point = |t: f32| -> Vec3 {
            let p = 2.0 * t;
            let q = 3.0 * t;
            let r = 0.65 + 0.28 * q.cos();
            Vec3::new(r * p.cos(), 0.32 * q.sin(), r * p.sin())
        };

        for iu in 0..seg_u {
            let t = (iu as f32 / seg_u as f32) * std::f32::consts::TAU;
            let c = knot_point(t);
            let c_next = knot_point(t + 0.005);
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
                positions.push(c.add(out_n.scale(tube_r)));
                normals.push(out_n);
            }
        }

        // Verify winding so face normal agrees with outward vertex normal
        for iu in 0..seg_u {
            let iu_next = (iu + 1) % seg_u;
            for iv in 0..seg_v {
                let iv_next = (iv + 1) % seg_v;
                let a = iu * seg_v + iv;
                let b = iu_next * seg_v + iv;
                let c = iu_next * seg_v + iv_next;
                let d = iu * seg_v + iv_next;

                let fn1 = positions[b]
                    .sub(positions[a])
                    .cross(positions[c].sub(positions[a]));
                if fn1.dot(normals[a]) >= 0.0 {
                    triangles.push([a, b, c]);
                    triangles.push([a, c, d]);
                } else {
                    triangles.push([a, c, b]);
                    triangles.push([a, d, c]);
                }
            }
        }

        let mut mesh = Self {
            positions,
            normals,
            triangles,
        };
        mesh.normalize_bounds();
        mesh
    }

    /// Loads any standard Wavefront `.obj` 3D model, normalizes it, and computes smooth vertex normals.
    fn load_obj(path: &str) -> Option<Self> {
        let file = File::open(path).ok()?;
        let reader = BufReader::new(file);
        let mut positions = Vec::new();
        let mut triangles = Vec::new();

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
                                poly.push(resolved);
                            }
                        }
                    }
                    if poly.len() >= 3 {
                        for i in 1..(poly.len() - 1) {
                            triangles.push([poly[0], poly[i], poly[i + 1]]);
                        }
                    }
                }
                _ => {}
            }
        }

        if positions.is_empty() || triangles.is_empty() {
            return None;
        }

        let mut normals = vec![Vec3::default(); positions.len()];
        for &[i0, i1, i2] in &triangles {
            let n = positions[i1]
                .sub(positions[i0])
                .cross(positions[i2].sub(positions[i0]));
            normals[i0] = normals[i0].add(n);
            normals[i1] = normals[i1].add(n);
            normals[i2] = normals[i2].add(n);
        }
        for n in &mut normals {
            *n = n.normalize();
        }

        let mut mesh = Self {
            positions,
            normals,
            triangles,
        };
        mesh.normalize_bounds();
        Some(mesh)
    }

    fn normalize_bounds(&mut self) {
        if self.positions.is_empty() {
            return;
        }
        let mut min_v = self.positions[0];
        let mut max_v = self.positions[0];
        for &p in &self.positions {
            min_v.x = min_v.x.min(p.x);
            min_v.y = min_v.y.min(p.y);
            min_v.z = min_v.z.min(p.z);
            max_v.x = max_v.x.max(p.x);
            max_v.y = max_v.y.max(p.y);
            max_v.z = max_v.z.max(p.z);
        }
        let center = min_v.add(max_v).scale(0.5);
        let mut max_r = 0.001f32;
        for p in &mut self.positions {
            *p = p.sub(center);
            max_r = max_r.max(p.len());
        }
        let inv = 1.05 / max_r;
        for p in &mut self.positions {
            *p = p.scale(inv);
        }
    }
}

fn palette_rgb(idx: u32) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
    match idx {
        1 => (
            [0.949, 0.937, 0.910], // paper bg
            [0.24, 0.23, 0.21],    // base surface
            [0.75, 0.72, 0.67],    // grid
            [0.851, 0.263, 0.149], // vermilion rim
        ),
        2 => (
            [0.078, 0.098, 0.122], // slate
            [0.58, 0.65, 0.72],
            [0.18, 0.24, 0.30],
            [0.878, 0.478, 0.247],
        ),
        3 => (
            [0.071, 0.067, 0.055], // amber
            [0.76, 0.59, 0.30],
            [0.22, 0.19, 0.13],
            [0.910, 0.416, 0.173],
        ),
        4 => (
            [0.082, 0.102, 0.086], // moss
            [0.60, 0.67, 0.59],
            [0.19, 0.24, 0.20],
            [0.788, 0.416, 0.231],
        ),
        _ => (
            [0.086, 0.086, 0.078], // charcoal
            [0.72, 0.70, 0.66],
            [0.22, 0.21, 0.19],
            [0.851, 0.263, 0.149],
        ),
    }
}

struct Owpe3DAddon {
    mesh: Mesh3D,
    loaded_model_path: String,
    zbuf: Vec<f32>,
    aa_scratch: Vec<u8>,
    smooth_mx: f32,
    smooth_my: f32,
}

impl Owpe3DAddon {
    #[inline]
    fn project(v: Vec3, cam_dist: f32, w: f32, h: f32) -> Option<(f32, f32, f32)> {
        let z = v.z + cam_dist;
        if z < 0.25 {
            return None;
        }
        let fov_scale = h * 0.92;
        let inv_z = 1.0 / z;
        let sx = w * 0.5 + v.x * fov_scale * inv_z;
        let sy = h * 0.5 - v.y * fov_scale * inv_z;
        Some((sx, sy, z))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_line_3d(
        &mut self,
        rgba: &mut [u8],
        w: i32,
        h: i32,
        a: Vec3,
        b: Vec3,
        cam_dist: f32,
        col: [u8; 3],
        alpha: f32,
    ) {
        let (Some((x0, y0, z0)), Some((x1, y1, z1))) = (
            Self::project(a, cam_dist, w as f32, h as f32),
            Self::project(b, cam_dist, w as f32, h as f32),
        ) else {
            return;
        };
        let dx = x1 - x0;
        let dy = y1 - y0;
        let steps = dx.abs().max(dy.abs()).min(1800.0) as i32;
        if steps <= 0 {
            return;
        }
        let inv = 1.0 / steps as f32;
        for s in 0..=steps {
            let t = s as f32 * inv;
            let px = (x0 + dx * t) as i32;
            let py = (y0 + dy * t) as i32;
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            let z = z0 + (z1 - z0) * t - 0.008;
            let idx = (py * w + px) as usize;
            if z < self.zbuf[idx] {
                let p = idx * 4;
                rgba[p] = ((rgba[p] as f32) * (1.0 - alpha) + (col[0] as f32) * alpha) as u8;
                rgba[p + 1] =
                    ((rgba[p + 1] as f32) * (1.0 - alpha) + (col[1] as f32) * alpha) as u8;
                rgba[p + 2] =
                    ((rgba[p + 2] as f32) * (1.0 - alpha) + (col[2] as f32) * alpha) as u8;
            }
        }
    }

    /// 2-pass directional FXAA-style silhouette anti-aliasing on depth/edge boundaries.
    fn apply_silhouette_aa(&mut self, rgba: &mut [u8], w: usize, h: usize) {
        if w < 3 || h < 3 {
            return;
        }
        if self.aa_scratch.len() != rgba.len() {
            self.aa_scratch.resize(rgba.len(), 255);
        }

        // Mark 2-pixel band around silhouette edges using depth buffer
        let mut mask = vec![0u8; w * h];
        for y in 1..(h - 1) {
            let row = y * w;
            for x in 1..(w - 1) {
                let idx = row + x;
                let zc = self.zbuf[idx];
                let zl = self.zbuf[idx - 1];
                let zr = self.zbuf[idx + 1];
                let zu = self.zbuf[idx - w];
                let zd = self.zbuf[idx + w];
                let edge = (zc.is_infinite() != zl.is_infinite())
                    || (zc.is_infinite() != zr.is_infinite())
                    || (zc.is_infinite() != zu.is_infinite())
                    || (zc.is_infinite() != zd.is_infinite())
                    || (zc.is_finite()
                        && ((zc - zl).abs() > 0.25
                            || (zc - zr).abs() > 0.25
                            || (zc - zu).abs() > 0.25
                            || (zc - zd).abs() > 0.25));
                if edge {
                    mask[idx] = 1;
                    mask[idx - 1] = 1;
                    mask[idx + 1] = 1;
                    mask[idx - w] = 1;
                    mask[idx + w] = 1;
                }
            }
        }

        // Two lightweight directional Gaussian/FXAA passes strictly on silhouette pixels
        for _ in 0..2 {
            self.aa_scratch.copy_from_slice(rgba);
            let src = &self.aa_scratch;
            for y in 1..(h - 1) {
                let row = y * w;
                for x in 1..(w - 1) {
                    let idx = row + x;
                    if mask[idx] == 0 {
                        continue;
                    }
                    let p = idx * 4;
                    let pl = (idx - 1) * 4;
                    let pr = (idx + 1) * 4;
                    let pu = (idx - w) * 4;
                    let pd = (idx + w) * 4;
                    let pul = (idx - w - 1) * 4;
                    let pur = (idx - w + 1) * 4;
                    let pdl = (idx + w - 1) * 4;
                    let pdr = (idx + w + 1) * 4;
                    for c in 0..3 {
                        // 3x3 weighted kernel [1 2 1; 2 4 2; 1 2 1] / 16
                        let sum = src[p + c] as u32 * 4
                            + (src[pl + c] as u32
                                + src[pr + c] as u32
                                + src[pu + c] as u32
                                + src[pd + c] as u32)
                                * 2
                            + src[pul + c] as u32
                            + src[pur + c] as u32
                            + src[pdl + c] as u32
                            + src[pdr + c] as u32;
                        rgba[p + c] = (sum >> 4) as u8;
                    }
                }
            }
        }
    }
}

impl OwpeAddon for Owpe3DAddon {
    fn new() -> Self {
        Self {
            mesh: Mesh3D::torus_knot(),
            loaded_model_path: String::new(),
            zbuf: Vec::new(),
            aa_scratch: Vec::new(),
            smooth_mx: 0.5,
            smooth_my: 0.5,
        }
    }

    fn render(&mut self, ctx: &OwpeFrameContext, rgba_out: &mut [u8]) {
        let w = ctx.width as usize;
        let h = ctx.height as usize;
        if w == 0 || h == 0 {
            return;
        }

        // Hot-reload .obj 3D model when user picks a new file
        let requested_path = ctx.asset_path().unwrap_or("");
        if requested_path != self.loaded_model_path {
            self.loaded_model_path = requested_path.to_string();
            if requested_path.is_empty() {
                self.mesh = Mesh3D::torus_knot();
            } else if let Some(loaded) = Mesh3D::load_obj(requested_path) {
                self.mesh = loaded;
            }
        }

        let pixel_count = w * h;
        if self.zbuf.len() != pixel_count {
            self.zbuf.resize(pixel_count, f32::INFINITY);
        }
        self.zbuf.fill(f32::INFINITY);

        let (bg_f, base_f, grid_f, rim_f) = palette_rgb(ctx.palette);
        let bg_u8 = [
            (bg_f[0] * 255.0) as u8,
            (bg_f[1] * 255.0) as u8,
            (bg_f[2] * 255.0) as u8,
            255,
        ];
        for px in rgba_out.chunks_exact_mut(4) {
            px.copy_from_slice(&bg_u8);
        }

        // Smooth interactive mouse tracking
        let follow = (ctx.dt * 6.0).clamp(0.05, 0.35);
        self.smooth_mx += (ctx.mouse_x.clamp(0.0, 1.0) - self.smooth_mx) * follow;
        self.smooth_my += (ctx.mouse_y.clamp(0.0, 1.0) - self.smooth_my) * follow;

        let yaw = ctx.time * 0.42 + (self.smooth_mx - 0.5) * 2.4;
        let pitch = 0.24 + (self.smooth_my - 0.5) * 1.15;
        let cam_dist = ctx.custom.clamp(1.8, 5.5);

        // 1. Subtle architectural 3D floor grid
        let grid_u8 = [
            (grid_f[0] * 255.0) as u8,
            (grid_f[1] * 255.0) as u8,
            (grid_f[2] * 255.0) as u8,
        ];
        let floor_y = -1.25f32;
        for i in -5..=5 {
            let f = i as f32 * 0.45;
            let a1 = Vec3::new(f, floor_y, -2.25)
                .rotate_y(yaw * 0.35)
                .rotate_x(pitch * 0.45);
            let b1 = Vec3::new(f, floor_y, 2.25)
                .rotate_y(yaw * 0.35)
                .rotate_x(pitch * 0.45);
            self.draw_line_3d(rgba_out, w as i32, h as i32, a1, b1, cam_dist, grid_u8, 0.35);

            let a2 = Vec3::new(-2.25, floor_y, f)
                .rotate_y(yaw * 0.35)
                .rotate_x(pitch * 0.45);
            let b2 = Vec3::new(2.25, floor_y, f)
                .rotate_y(yaw * 0.35)
                .rotate_x(pitch * 0.45);
            self.draw_line_3d(rgba_out, w as i32, h as i32, a2, b2, cam_dist, grid_u8, 0.35);
        }

        // 2. Transform vertices & smooth normals
        let light_key = Vec3::new(0.55, 0.72, -0.45).normalize();
        let light_rim = Vec3::new(-0.72, 0.35, 0.60).normalize();
        let view_dir = Vec3::new(0.0, 0.0, -1.0);
        // Solid smooth 3D by default; wireframe only blends in when density > 0.85
        let wire_blend = ((ctx.density - 0.85) / 0.15).clamp(0.0, 1.0);
        let wf = w as f32;
        let hf = h as f32;

        let transformed_pos: Vec<Vec3> = self
            .mesh
            .positions
            .iter()
            .map(|&p| p.rotate_y(yaw).rotate_x(pitch))
            .collect();
        let transformed_nrm: Vec<Vec3> = self
            .mesh
            .normals
            .iter()
            .map(|&n| n.rotate_y(yaw).rotate_x(pitch).normalize())
            .collect();

        for &[i0, i1, i2] in &self.mesh.triangles {
            let v0 = transformed_pos[i0];
            let v1 = transformed_pos[i1];
            let v2 = transformed_pos[i2];

            // Outward face normal + front-face visibility test
            let face_n = v1.sub(v0).cross(v2.sub(v0));
            let center = v0.add(v1).add(v2).scale(1.0 / 3.0);
            let to_cam = Vec3::new(-center.x, -center.y, -(center.z + cam_dist));
            if face_n.dot(to_cam) <= 0.0 {
                continue;
            }

            let (Some((x0, y0, z0)), Some((x1, y1, z1)), Some((x2, y2, z2))) = (
                Self::project(v0, cam_dist, wf, hf),
                Self::project(v1, cam_dist, wf, hf),
                Self::project(v2, cam_dist, wf, hf),
            ) else {
                continue;
            };

            let area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
            if area.abs() < 0.25 {
                continue;
            }
            let inv_area = 1.0 / area;

            let n0 = transformed_nrm[i0];
            let n1 = transformed_nrm[i1];
            let n2 = transformed_nrm[i2];

            let min_x = x0.min(x1).min(x2).floor().max(0.0) as i32;
            let max_x = x0.max(x1).max(x2).ceil().min(wf - 1.0) as i32;
            let min_y = y0.min(y1).min(y2).floor().max(0.0) as i32;
            let max_y = y0.max(y1).max(y2).ceil().min(hf - 1.0) as i32;

            for py in min_y..=max_y {
                let fy = py as f32 + 0.5;
                let row = py as usize * w;
                for px in min_x..=max_x {
                    let fx = px as f32 + 0.5;
                    let w0 = ((x1 - fx) * (y2 - fy) - (y1 - fy) * (x2 - fx)) * inv_area;
                    let w1 = ((x2 - fx) * (y0 - fy) - (y2 - fy) * (x0 - fx)) * inv_area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                        let z = w0 * z0 + w1 * z1 + w2 * z2;
                        let idx = row + px as usize;
                        if z < self.zbuf[idx] {
                            self.zbuf[idx] = z;

                            // Smooth per-pixel interpolated Phong shading
                            let n = Vec3::new(
                                n0.x * w0 + n1.x * w1 + n2.x * w2,
                                n0.y * w0 + n1.y * w1 + n2.y * w2,
                                n0.z * w0 + n1.z * w1 + n2.z * w2,
                            )
                            .normalize();

                            let diff = n.dot(light_key).max(0.0);
                            let hemi = 0.20 + 0.16 * (n.y * 0.5 + 0.5);
                            let fresnel = (1.0 - n.dot(view_dir).clamp(0.0, 1.0)).powi(3);
                            let rim = fresnel * (0.35 + 0.65 * n.dot(light_rim).max(0.0));
                            let half_v = light_key.add(view_dir).normalize();
                            let spec = n.dot(half_v).max(0.0).powi(24) * 0.45;

                            let mut r =
                                (base_f[0] * (hemi + diff * 0.80) + rim_f[0] * rim * 0.90 + spec)
                                    .clamp(0.0, 1.0);
                            let mut g =
                                (base_f[1] * (hemi + diff * 0.80) + rim_f[1] * rim * 0.90 + spec)
                                    .clamp(0.0, 1.0);
                            let mut b =
                                (base_f[2] * (hemi + diff * 0.80) + rim_f[2] * rim * 0.90 + spec)
                                    .clamp(0.0, 1.0);

                            if wire_blend > 0.01 && (w0 < 0.04 || w1 < 0.04 || w2 < 0.04) {
                                r = r * (1.0 - wire_blend) + rim_f[0] * wire_blend;
                                g = g * (1.0 - wire_blend) + rim_f[1] * wire_blend;
                                b = b * (1.0 - wire_blend) + rim_f[2] * wire_blend;
                            }

                            let p = idx * 4;
                            rgba_out[p] = (r * 255.0) as u8;
                            rgba_out[p + 1] = (g * 255.0) as u8;
                            rgba_out[p + 2] = (b * 255.0) as u8;
                        }
                    }
                }
            }
        }

        // 3. Smooth silhouette edges
        self.apply_silhouette_aa(rgba_out, w, h);
    }
}

export_owpe_addon!(Owpe3DAddon);
