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
