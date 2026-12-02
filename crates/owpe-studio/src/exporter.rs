use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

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
    pub show_grid: bool,
    pub turntable: bool,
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

fn find_owpe_3d_dll() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("owpe_3d.dll"));
            candidates.push(dir.join("deps").join("owpe_3d.dll"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("target").join("release").join("owpe_3d.dll"));
        candidates.push(cwd.join("target").join("debug").join("owpe_3d.dll"));
        candidates.push(cwd.join("owpe_3d.dll"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Exports the current 3D scene as an `.owpe` live wallpaper package ready for OWPE.
pub fn export_owpe_package(
    title: &str,
    author: &str,
    objects: &[SceneObject],
    output_path: &Path,
) -> Result<String, String> {
    let obj_source = bake_scene_to_obj(objects)?;
    let dll_path = find_owpe_3d_dll();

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

    let note = if let Some(dll) = dll_path {
        let bytes = fs::read(&dll)
            .map_err(|e| format!("Failed to read owpe_3d.dll ({}): {e}", dll.display()))?;
        zip.start_file("Content/owpe_3d.dll", opts)
            .map_err(|e| format!("ZIP write error (owpe_3d.dll): {e}"))?;
        zip.write_all(&bytes)
            .map_err(|e| format!("ZIP write error (owpe_3d.dll): {e}"))?;
        "Packaged with owpe_3d.dll + Content/scene.obj — ready to import directly into OWPE."
    } else {
        "Packaged Content/scene.obj (owpe_3d.dll not found next to executable)."
    };

    zip.finish()
        .map_err(|e| format!("Failed to finalize .owpe archive: {e}"))?;

    Ok(note.to_string())
}
