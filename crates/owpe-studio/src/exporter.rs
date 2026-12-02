use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::CompressionMethod;

use crate::mesh::{bake_scene_to_obj, SceneObject};

fn default_bg_color() -> [f32; 3] {
    [0.09, 0.09, 0.08]
}
fn default_rim_color() -> [f32; 3] {
    [0.85, 0.26, 0.15]
}
fn default_spin_speed() -> f32 {
    1.0
}
fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClockOverlayConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub show_date: bool,
    #[serde(default = "default_true")]
    pub show_time: bool,
    #[serde(default = "default_date_format")]
    pub date_format: String,
    #[serde(default = "default_font_name")]
    pub font_name: String,
    #[serde(default)]
    pub font_file: String,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    #[serde(default = "default_pos_x")]
    pub pos_x: f32,
    #[serde(default = "default_pos_y")]
    pub pos_y: f32,
    #[serde(default = "default_clock_color")]
    pub color: [f32; 3],
}

fn default_date_format() -> String {
    "DD MMM YYYY".to_string()
}
fn default_font_name() -> String {
    "Bahnschrift".to_string()
}
fn default_font_size() -> f32 {
    44.0
}
fn default_pos_x() -> f32 {
    0.5
}
fn default_pos_y() -> f32 {
    0.16
}
fn default_clock_color() -> [f32; 3] {
    [0.95, 0.94, 0.91]
}

impl Default for ClockOverlayConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            show_date: true,
            show_time: true,
            date_format: default_date_format(),
            font_name: default_font_name(),
            font_file: String::new(),
            font_size: default_font_size(),
            pos_x: default_pos_x(),
            pos_y: default_pos_y(),
            color: default_clock_color(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StudioMode {
    Scene3D,
    Canvas2D,
}

impl Default for StudioMode {
    fn default() -> Self {
        Self::Scene3D
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Backdrop2DKind {
    SolarPulse,
    HorizonWave,
    RadialGrid,
    Solid,
    Image,
    Video,
}

impl Backdrop2DKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::SolarPulse => "Solar Pulse",
            Self::HorizonWave => "Horizon Wave",
            Self::RadialGrid => "Radial Grid",
            Self::Solid => "Minimal Solid",
            Self::Image => "Custom Image",
            Self::Video => "Custom Video",
        }
    }

    pub const SHADERS: [Backdrop2DKind; 4] = [
        Self::SolarPulse,
        Self::HorizonWave,
        Self::RadialGrid,
        Self::Solid,
    ];
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Studio2DConfig {
    pub kind: Backdrop2DKind,
    pub bg_color: [f32; 3],
    pub fg_color: [f32; 3],
    pub accent_color: [f32; 3],
    pub speed: f32,
    pub density: f32,
    pub image_path: String,
    #[serde(default)]
    pub video_path: String,
}

impl Default for Studio2DConfig {
    fn default() -> Self {
        Self {
            kind: Backdrop2DKind::SolarPulse,
            bg_color: [0.086, 0.086, 0.078],
            fg_color: [0.902, 0.886, 0.847],
            accent_color: [0.851, 0.263, 0.149],
            speed: 1.0,
            density: 0.6,
            image_path: String::new(),
            video_path: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportSceneStyle {
    pub bg_color: [f32; 3],
    pub base_color: [f32; 3],
    pub rim_color: [f32; 3],
    pub rim_strength: f32,
    pub spin_speed: f32,
    pub bob_amp: f32,
    pub audio_react: bool,
    #[serde(default)]
    pub clock: ClockOverlayConfig,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StudioProject {
    pub title: String,
    pub author: String,
    pub palette: u32,
    #[serde(default = "default_bg_color")]
    pub bg_color: [f32; 3],
    #[serde(default = "default_rim_color")]
    pub rim_color: [f32; 3],
    pub rim_strength: f32,
    #[serde(default = "default_spin_speed")]
    pub spin_speed: f32,
    #[serde(default)]
    pub bob_amp: f32,
    #[serde(default = "default_true")]
    pub audio_react: bool,
    pub show_grid: bool,
    pub turntable: bool,
    #[serde(default)]
    pub clock: ClockOverlayConfig,
    #[serde(default)]
    pub custom_font_path: String,
    #[serde(default)]
    pub mode: StudioMode,
    #[serde(default)]
    pub canvas_2d: Studio2DConfig,
    pub objects: Vec<SceneObject>,
}

pub fn save_project(project: &StudioProject, path: &Path) -> Result<(), String> {
    let json = serde_json::to_string_pretty(project)
        .map_err(|e| format!("Failed to serialize scene project: {e}"))?;
    fs::write(path, json).map_err(|e| format!("Failed to write project file: {e}"))
}

pub fn load_project(path: &Path) -> Result<StudioProject, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("Failed to read project file: {e}"))?;
    let mut proj: StudioProject =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid scene project JSON: {e}"))?;
    for obj in &mut proj.objects {
        obj.ensure_mesh();
    }
    Ok(proj)
}

fn find_sibling_file(filename: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(filename));
            candidates.push(dir.join("deps").join(filename));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("target").join("release").join(filename));
        candidates.push(cwd.join("target").join("debug").join(filename));
        candidates.push(cwd.join(filename));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Exports the current 3D scene as an `.owpe` live wallpaper package ready for OWPE,
/// including `Content/scene.obj`, `Content/scene.json` (colors, animation, clock/font), and `Content/owpe_3d.dll`.
pub fn export_owpe_package(
    title: &str,
    author: &str,
    objects: &[SceneObject],
    style: &ExportSceneStyle,
    font_source: Option<&Path>,
    output_path: &Path,
) -> Result<String, String> {
    let obj_source = bake_scene_to_obj(objects)?;
    let mut style_to_write = style.clone();
    let mut bundled_font: Option<(String, Vec<u8>)> = None;

    if style_to_write.clock.enabled {
        if let Some(fp) = font_source {
            if fp.is_file() {
                if let Ok(bytes) = fs::read(fp) {
                    let ext = fp
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .filter(|e| e == "ttf" || e == "otf")
                        .unwrap_or_else(|| "ttf".to_string());
                    let rel = format!("Content/font.{ext}");
                    style_to_write.clock.font_file = rel.clone();
                    bundled_font = Some((rel, bytes));
                }
            }
        }
    }

    let style_json = serde_json::to_string_pretty(&style_to_write)
        .map_err(|e| format!("Failed to serialize scene style: {e}"))?;
    let dll_path = find_sibling_file("owpe_3d.dll");

    let clean_title = if title.trim().is_empty() {
        "Untitled 3D Scene"
    } else {
        title.trim()
    };
    let clean_author = if author.trim().is_empty() {
        "OWPE Studio"
    } else {
        author.trim()
    };
    let slug: String = clean_title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let id = format!(
        "studio.{}",
        if slug.is_empty() { "scene" } else { &slug }
    );

    if let Some(parent) = output_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let file = File::create(output_path)
        .map_err(|e| format!("Could not create .owpe archive: {e}"))?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);

    let entry_block = if dll_path.is_some() {
        "[entry]\ndll = \"Content/owpe_3d.dll\"\n"
    } else {
        "[entry]\n"
    };

    let manifest = format!(
        "[addon]\n\
         id = \"{id}\"\n\
         name = \"{}\"\n\
         version = \"1.0.0\"\n\
         author = \"{}\"\n\
         description = \"3D live wallpaper authored in OWPE Studio.\"\n\
         \n\
         {entry_block}\n\
         [permissions]\n\
         read_time = true\n\
         native_dll = {}\n\
         supports_obj = true\n",
        clean_title.replace('"', "'"),
        clean_author.replace('"', "'"),
        dll_path.is_some()
    );

    zip.start_file("Content.toml", opts)
        .map_err(|e| format!("ZIP write error (Content.toml): {e}"))?;
    zip.write_all(manifest.as_bytes())
        .map_err(|e| format!("ZIP write error (Content.toml): {e}"))?;

    zip.start_file("Content/scene.obj", opts)
        .map_err(|e| format!("ZIP write error (scene.obj): {e}"))?;
    zip.write_all(obj_source.as_bytes())
        .map_err(|e| format!("ZIP write error (scene.obj): {e}"))?;

    zip.start_file("Content/scene.json", opts)
        .map_err(|e| format!("ZIP write error (scene.json): {e}"))?;
    zip.write_all(style_json.as_bytes())
        .map_err(|e| format!("ZIP write error (scene.json): {e}"))?;

    if let Some((font_rel, font_bytes)) = bundled_font {
        zip.start_file(&font_rel, opts)
            .map_err(|e| format!("ZIP write error ({font_rel}): {e}"))?;
        zip.write_all(&font_bytes)
            .map_err(|e| format!("ZIP write error ({font_rel}): {e}"))?;
    }

    let note = if let Some(dll) = dll_path {
        let bytes = fs::read(&dll)
            .map_err(|e| format!("Failed to read owpe_3d.dll ({}): {e}", dll.display()))?;
        zip.start_file("Content/owpe_3d.dll", opts)
            .map_err(|e| format!("ZIP write error (owpe_3d.dll): {e}"))?;
        zip.write_all(&bytes)
            .map_err(|e| format!("ZIP write error (owpe_3d.dll): {e}"))?;
        "Packaged with owpe_3d.dll + scene.obj + scene.json."
    } else {
        "Packaged scene.obj + scene.json (owpe_3d.dll not found next to executable)."
    };

    zip.finish()
        .map_err(|e| format!("Failed to finalize .owpe archive: {e}"))?;

    Ok(note.to_string())
}

/// Exports the current scene into `%APPDATA%/OWPE/studio_exports/` and launches OWPE if found.
pub fn send_to_owpe(
    title: &str,
    author: &str,
    objects: &[SceneObject],
    style: &ExportSceneStyle,
    font_source: Option<&Path>,
) -> Result<String, String> {
    let base = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("OWPE")
        .join("studio_exports");
    fs::create_dir_all(&base).map_err(|e| format!("Failed to create export folder: {e}"))?;

    let slug: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    let filename = format!(
        "{}.owpe",
        if slug.is_empty() { "studio_scene" } else { &slug }
    );
    let out_path = base.join(&filename);
    export_owpe_package(title, author, objects, style, font_source, &out_path)?;

    if let Some(owpe_exe) = find_sibling_file("owpe.exe") {
        let _ = Command::new(&owpe_exe).spawn();
        Ok(format!(
            "Exported to {} and opened OWPE (import via Addons).",
            out_path.display()
        ))
    } else {
        Ok(format!(
            "Exported to {} — import it in OWPE under Addons.",
            out_path.display()
        ))
    }
}

fn build_2d_owsl(cfg: &Studio2DConfig) -> String {
    let bg = format!(
        "vec3({:.4}, {:.4}, {:.4})",
        cfg.bg_color[0], cfg.bg_color[1], cfg.bg_color[2]
    );
    let fg = format!(
        "vec3({:.4}, {:.4}, {:.4})",
        cfg.fg_color[0], cfg.fg_color[1], cfg.fg_color[2]
    );
    let acc = format!(
        "vec3({:.4}, {:.4}, {:.4})",
        cfg.accent_color[0], cfg.accent_color[1], cfg.accent_color[2]
    );

    match cfg.kind {
        Backdrop2DKind::SolarPulse => format!(
            "// Generated by OWPE Studio (2D Mode)\n\
             fn shade(uv: vec2) -> vec4 {{\n\
                 let aspect = vec2(res.x / max(res.y, 1.0), 1.0);\n\
                 let p = (uv - vec2(0.5, 0.5)) * aspect;\n\
                 let r = length(p);\n\
                 let a = atan2(p.y, p.x);\n\
                 let bg = {bg};\n\
                 let fg = {fg};\n\
                 let accent = {acc};\n\
                 let rings = 8.0 + density * 14.0;\n\
                 let wave = sin(r * rings * 6.28318 - time * 1.8 * speed + sin(a * 3.0 + addon1) * 0.35);\n\
                 let line_mask = 1.0 - smoothstep(0.0, 0.14, abs(wave));\n\
                 let core = exp(-r * 3.2) * addon0;\n\
                 let col0 = mix(bg, fg, line_mask * 0.35);\n\
                 let col = mix(col0, accent, clamp(core * 0.75 + line_mask * core * 0.5, 0.0, 1.0));\n\
                 return vec4(col.x, col.y, col.z, 1.0);\n\
             }}\n"
        ),
        Backdrop2DKind::HorizonWave => format!(
            "// Generated by OWPE Studio (2D Mode)\n\
             fn shade(uv: vec2) -> vec4 {{\n\
                 let bg = {bg};\n\
                 let fg = {fg};\n\
                 let accent = {acc};\n\
                 let freq = 2.5 + density * 5.0;\n\
                 let y1 = 0.52 + sin(uv.x * freq * 3.14159 + time * 1.2 * speed) * 0.10;\n\
                 let y2 = 0.58 + cos(uv.x * (freq * 1.3) * 3.14159 - time * 0.9 * speed) * 0.08;\n\
                 let d1 = abs(uv.y - y1);\n\
                 let d2 = abs(uv.y - y2);\n\
                 let m1 = 1.0 - smoothstep(0.0, 0.008, d1);\n\
                 let m2 = 1.0 - smoothstep(0.0, 0.006, d2);\n\
                 let col0 = mix(bg, fg, m1 * 0.65);\n\
                 let col = mix(col0, accent, m2 * 0.85);\n\
                 return vec4(col.x, col.y, col.z, 1.0);\n\
             }}\n"
        ),
        Backdrop2DKind::RadialGrid => format!(
            "// Generated by OWPE Studio (2D Mode)\n\
             fn shade(uv: vec2) -> vec4 {{\n\
                 let aspect = vec2(res.x / max(res.y, 1.0), 1.0);\n\
                 let p = (uv - vec2(0.5, 0.5)) * aspect;\n\
                 let r = length(p);\n\
                 let a = atan2(p.y, p.x);\n\
                 let bg = {bg};\n\
                 let fg = {fg};\n\
                 let accent = {acc};\n\
                 let rings = 4.0 + density * 8.0;\n\
                 let ring_d = abs(fract(r * rings) - 0.5);\n\
                 let ring_m = 1.0 - smoothstep(0.0, 0.04, ring_d);\n\
                 let sweep = 0.5 + 0.5 * cos(a - time * 1.4 * speed);\n\
                 let col0 = mix(bg, fg, ring_m * 0.28);\n\
                 let col = mix(col0, accent, pow(sweep, 6.0) * exp(-r * 2.2) * 0.85);\n\
                 return vec4(col.x, col.y, col.z, 1.0);\n\
             }}\n"
        ),
        Backdrop2DKind::Solid | Backdrop2DKind::Image | Backdrop2DKind::Video => format!(
            "// Generated by OWPE Studio (2D Mode)\n\
             fn shade(uv: vec2) -> vec4 {{\n\
                 let bg = {bg};\n\
                 let acc = {acc};\n\
                 let vig = clamp(length(uv - vec2(0.5, 0.5)) * 0.9, 0.0, 1.0);\n\
                 let col = mix(bg, acc, vig * 0.08);\n\
                 return vec4(col.x, col.y, col.z, 1.0);\n\
             }}\n"
        ),
    }
}

pub fn export_owpe_2d_package(
    title: &str,
    author: &str,
    cfg: &Studio2DConfig,
    clock: &ClockOverlayConfig,
    font_source: Option<&Path>,
    output_path: &Path,
) -> Result<String, String> {
    let clean_title = if title.trim().is_empty() {
        "Untitled 2D Wallpaper"
    } else {
        title.trim()
    };
    let clean_author = if author.trim().is_empty() {
        "OWPE Studio"
    } else {
        author.trim()
    };
    let slug: String = clean_title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let id = format!("studio2d.{}", if slug.is_empty() { "canvas" } else { &slug });

    let mut style = ExportSceneStyle {
        bg_color: cfg.bg_color,
        base_color: cfg.fg_color,
        rim_color: cfg.accent_color,
        rim_strength: 0.45,
        spin_speed: 1.0,
        bob_amp: 0.0,
        audio_react: true,
        clock: clock.clone(),
    };

    let mut bundled_font: Option<(String, Vec<u8>)> = None;
    if style.clock.enabled {
        if let Some(fp) = font_source {
            if fp.is_file() {
                if let Ok(bytes) = fs::read(fp) {
                    let ext = fp
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .filter(|e| e == "ttf" || e == "otf")
                        .unwrap_or_else(|| "ttf".to_string());
                    let rel = format!("Content/font.{ext}");
                    style.clock.font_file = rel.clone();
                    bundled_font = Some((rel, bytes));
                }
            }
        }
    }

    let style_json = serde_json::to_string_pretty(&style)
        .map_err(|e| format!("Failed to serialize 2D style: {e}"))?;

    if let Some(parent) = output_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let file = File::create(output_path)
        .map_err(|e| format!("Could not create .owpe archive: {e}"))?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);

    let note = if cfg.kind == Backdrop2DKind::Video {
        let vid_src = Path::new(&cfg.video_path);
        if !vid_src.is_file() {
            return Err("Select a 2D video file before exporting.".into());
        }
        let ext = vid_src
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_else(|| "mp4".to_string());
        let rel_vid = format!("Content/background.{ext}");
        let vid_bytes = fs::read(vid_src)
            .map_err(|e| format!("Failed to read video {}: {e}", vid_src.display()))?;

        let manifest = format!(
            "[addon]\n\
             id = \"{id}\"\n\
             name = \"{}\"\n\
             version = \"1.0.0\"\n\
             author = \"{}\"\n\
             description = \"2D video wallpaper authored in OWPE Studio.\"\n\
             \n\
             [entry]\n\
             video = \"{rel_vid}\"\n\
             \n\
             [permissions]\n\
             read_time = true\n\
             native_dll = false\n\
             supports_obj = false\n",
            clean_title.replace('"', "'"),
            clean_author.replace('"', "'"),
        );

        zip.start_file("Content.toml", opts)
            .map_err(|e| format!("ZIP write error (Content.toml): {e}"))?;
        zip.write_all(manifest.as_bytes())
            .map_err(|e| format!("ZIP write error (Content.toml): {e}"))?;

        zip.start_file(&rel_vid, opts)
            .map_err(|e| format!("ZIP write error ({rel_vid}): {e}"))?;
        zip.write_all(&vid_bytes)
            .map_err(|e| format!("ZIP write error ({rel_vid}): {e}"))?;
        "Packaged 2D video wallpaper."
    } else if cfg.kind == Backdrop2DKind::Image {
        let img_src = Path::new(&cfg.image_path);
        if !img_src.is_file() {
            return Err("Select a 2D image file before exporting.".into());
        }
        let ext = img_src
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_else(|| "png".to_string());
        let rel_img = format!("Content/background.{ext}");
        let img_bytes = fs::read(img_src)
            .map_err(|e| format!("Failed to read image {}: {e}", img_src.display()))?;

        let manifest = format!(
            "[addon]\n\
             id = \"{id}\"\n\
             name = \"{}\"\n\
             version = \"1.0.0\"\n\
             author = \"{}\"\n\
             description = \"2D live wallpaper authored in OWPE Studio.\"\n\
             \n\
             [entry]\n\
             image = \"{rel_img}\"\n\
             \n\
             [permissions]\n\
             read_time = true\n\
             native_dll = false\n\
             supports_obj = false\n",
            clean_title.replace('"', "'"),
            clean_author.replace('"', "'"),
        );

        zip.start_file("Content.toml", opts)
            .map_err(|e| format!("ZIP write error (Content.toml): {e}"))?;
        zip.write_all(manifest.as_bytes())
            .map_err(|e| format!("ZIP write error (Content.toml): {e}"))?;

        zip.start_file(&rel_img, opts)
            .map_err(|e| format!("ZIP write error ({rel_img}): {e}"))?;
        zip.write_all(&img_bytes)
            .map_err(|e| format!("ZIP write error ({rel_img}): {e}"))?;
        "Packaged 2D image wallpaper."
    } else {
        let owsl_src = build_2d_owsl(cfg);
        let rhai_src = "// Generated by OWPE Studio\n\
                        fn on_frame(time, dt, speed, density, custom) {\n\
                            let pulse = 0.65 + 0.35 * sin(time * 1.4);\n\
                            [pulse, time * 0.5, density, custom]\n\
                        }\n";

        let manifest = format!(
            "[addon]\n\
             id = \"{id}\"\n\
             name = \"{}\"\n\
             version = \"1.0.0\"\n\
             author = \"{}\"\n\
             description = \"2D OWSL live wallpaper authored in OWPE Studio.\"\n\
             \n\
             [entry]\n\
             script = \"Content/main.rhai\"\n\
             shader = \"Content/shader.owsl\"\n\
             \n\
             [permissions]\n\
             read_time = true\n\
             native_dll = false\n\
             supports_obj = false\n",
            clean_title.replace('"', "'"),
            clean_author.replace('"', "'"),
        );

        zip.start_file("Content.toml", opts)
            .map_err(|e| format!("ZIP write error (Content.toml): {e}"))?;
        zip.write_all(manifest.as_bytes())
            .map_err(|e| format!("ZIP write error (Content.toml): {e}"))?;

        zip.start_file("Content/shader.owsl", opts)
            .map_err(|e| format!("ZIP write error (shader.owsl): {e}"))?;
        zip.write_all(owsl_src.as_bytes())
            .map_err(|e| format!("ZIP write error (shader.owsl): {e}"))?;

        zip.start_file("Content/main.rhai", opts)
            .map_err(|e| format!("ZIP write error (main.rhai): {e}"))?;
        zip.write_all(rhai_src.as_bytes())
            .map_err(|e| format!("ZIP write error (main.rhai): {e}"))?;
        "Packaged 2D OWSL shader wallpaper."
    };

    zip.start_file("Content/scene.json", opts)
        .map_err(|e| format!("ZIP write error (scene.json): {e}"))?;
    zip.write_all(style_json.as_bytes())
        .map_err(|e| format!("ZIP write error (scene.json): {e}"))?;

    if let Some((font_rel, font_bytes)) = bundled_font {
        zip.start_file(&font_rel, opts)
            .map_err(|e| format!("ZIP write error ({font_rel}): {e}"))?;
        zip.write_all(&font_bytes)
            .map_err(|e| format!("ZIP write error ({font_rel}): {e}"))?;
    }

    zip.finish()
        .map_err(|e| format!("Failed to finalize .owpe archive: {e}"))?;

    Ok(note.to_string())
}

pub fn send_to_owpe_2d(
    title: &str,
    author: &str,
    cfg: &Studio2DConfig,
    clock: &ClockOverlayConfig,
    font_source: Option<&Path>,
) -> Result<String, String> {
    let base = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("OWPE")
        .join("studio_exports");
    fs::create_dir_all(&base).map_err(|e| format!("Failed to create export folder: {e}"))?;

    let slug: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string();
    let filename = format!(
        "{}_2d.owpe",
        if slug.is_empty() { "studio_canvas" } else { &slug }
    );
    let out_path = base.join(&filename);
    export_owpe_2d_package(title, author, cfg, clock, font_source, &out_path)?;

    if let Some(owpe_exe) = find_sibling_file("owpe.exe") {
        let _ = Command::new(&owpe_exe).spawn();
        Ok(format!(
            "Exported 2D package to {} and opened OWPE.",
            out_path.display()
        ))
    } else {
        Ok(format!(
            "Exported 2D package to {} — import it in OWPE under Addons.",
            out_path.display()
        ))
    }
}
