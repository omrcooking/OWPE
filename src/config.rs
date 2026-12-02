use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperKind {
    Shader,
    Video,
    Image,
    Web,
    HtmlProject,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FitMode {
    Cover,
    Contain,
    Fill,
}

impl Default for FitMode {
    fn default() -> Self {
        Self::Cover
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperParams {
    #[serde(default = "default_speed")]
    pub speed: f32,
    #[serde(default = "default_density")]
    pub density: f32,
    #[serde(default = "default_volume")]
    pub volume: f32,
    #[serde(default)]
    pub fit: FitMode,
    #[serde(default = "default_palette")]
    pub palette: String,
}

fn default_speed() -> f32 {
    1.0
}
fn default_density() -> f32 {
    0.6
}
fn default_volume() -> f32 {
    0.0
}
fn default_palette() -> String {
    "charcoal".to_string()
}

impl Default for WallpaperParams {
    fn default() -> Self {
        Self {
            speed: 1.0,
            density: 0.6,
            volume: 0.0,
            fit: FitMode::Cover,
            palette: "charcoal".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub kind: WallpaperKind,
    /// For Shader: shader key. For Video/Image/HtmlProject: absolute local path. For Web: URL.
    pub source: String,
    pub resolution: String,
    pub builtin: bool,
    pub tags: Vec<String>,
    #[serde(default)]
    pub params: WallpaperParams,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorAssignment {
    pub wallpaper_id: String,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub params: WallpaperParams,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineSettings {
    #[serde(default = "default_true")]
    pub auto_pause_fullscreen: bool,
    #[serde(default = "default_true")]
    pub minimize_to_tray: bool,
    #[serde(default = "default_fps")]
    pub target_fps: u32,
    #[serde(default)]
    pub span_all_monitors: bool,
}

fn default_true() -> bool {
    true
}
fn default_fps() -> u32 {
    60
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            auto_pause_fullscreen: true,
            minimize_to_tray: true,
            target_fps: 60,
            span_all_monitors: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppState {
    pub library: Vec<WallpaperItem>,
    pub assignments: HashMap<String, MonitorAssignment>,
    #[serde(default)]
    pub settings: EngineSettings,
}

impl AppState {
    pub fn builtin_wallpapers() -> Vec<WallpaperItem> {
        vec![
            WallpaperItem {
                id: "builtin-topo-contour".into(),
                title: "Topographic Field 04".into(),
                subtitle: "Procedural elevation isolines & survey grid".into(),
                kind: WallpaperKind::Shader,
                source: "topo-contour".into(),
                resolution: "Procedural · 60 FPS".into(),
                builtin: true,
                tags: vec!["procedural".into(), "cartography".into(), "calm".into()],
                params: WallpaperParams {
                    speed: 0.75,
                    density: 0.65,
                    volume: 0.0,
                    fit: FitMode::Cover,
                    palette: "charcoal".into(),
                },
            },
            WallpaperItem {
                id: "builtin-sun-study".into(),
                title: "Architectural Sun Study".into(),
                subtitle: "Brutalist concrete shadow geometry across daylight".into(),
                kind: WallpaperKind::Shader,
                source: "sun-study".into(),
                resolution: "Procedural · 60 FPS".into(),
                builtin: true,
                tags: vec!["procedural".into(), "architecture".into(), "warm".into()],
                params: WallpaperParams {
                    speed: 0.55,
                    density: 0.55,
                    volume: 0.0,
                    fit: FitMode::Cover,
                    palette: "paper".into(),
                },
            },
            WallpaperItem {
                id: "builtin-oscilloscope".into(),
                title: "Braun CRT Oscilloscope".into(),
                subtitle: "Phosphor Lissajous harmonic trace & graticule".into(),
                kind: WallpaperKind::Shader,
                source: "oscilloscope".into(),
                resolution: "Procedural · 60 FPS".into(),
                builtin: true,
                tags: vec!["procedural".into(), "instrument".into(), "dark".into()],
                params: WallpaperParams {
                    speed: 1.0,
                    density: 0.7,
                    volume: 0.0,
                    fit: FitMode::Cover,
                    palette: "amber".into(),
                },
            },
            WallpaperItem {
                id: "builtin-rain-glass".into(),
                title: "Rain on Drafting Glass".into(),
                subtitle: "Refractive rain streaks over dusk horizon".into(),
                kind: WallpaperKind::Shader,
                source: "rain-glass".into(),
                resolution: "Procedural · 60 FPS".into(),
                builtin: true,
                tags: vec!["procedural".into(), "weather".into(), "ambient".into()],
                params: WallpaperParams {
                    speed: 1.0,
                    density: 0.65,
                    volume: 0.0,
                    fit: FitMode::Cover,
                    palette: "slate".into(),
                },
            },
            WallpaperItem {
                id: "builtin-orrery".into(),
                title: "Celestial Vernier Orrery".into(),
                subtitle: "Mechanical orbital epicycles & degree dial".into(),
                kind: WallpaperKind::Shader,
                source: "orrery".into(),
                resolution: "Procedural · 60 FPS".into(),
                builtin: true,
                tags: vec!["procedural".into(), "astronomy".into(), "precision".into()],
                params: WallpaperParams {
                    speed: 0.65,
                    density: 0.6,
                    volume: 0.0,
                    fit: FitMode::Cover,
                    palette: "charcoal".into(),
                },
            },
            WallpaperItem {
                id: "builtin-kinetic-grid".into(),
                title: "Swiss Vector Field".into(),
                subtitle: "Harmonic array of hairline directional needles".into(),
                kind: WallpaperKind::Shader,
                source: "kinetic-grid".into(),
                resolution: "Procedural · 60 FPS".into(),
                builtin: true,
                tags: vec!["procedural".into(), "minimal".into(), "swiss".into()],
                params: WallpaperParams {
                    speed: 0.85,
                    density: 0.6,
                    volume: 0.0,
                    fit: FitMode::Cover,
                    palette: "paper".into(),
                },
            },
        ]
    }

    pub fn config_path() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("OWPE").join("state.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<AppState>(&raw) {
                // Ensure all built-in wallpapers exist without duplicating them
                let builtins = Self::builtin_wallpapers();
                for b in builtins {
                    if !parsed.library.iter().any(|item| item.id == b.id) {
                        parsed.library.insert(0, b);
                    }
                }
                return parsed;
            }
        }
        Self {
            library: Self::builtin_wallpapers(),
            assignments: HashMap::new(),
            settings: EngineSettings::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Cannot create config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize state: {e}"))?;
        fs::write(&path, json).map_err(|e| format!("Failed to write state: {e}"))
    }

    pub fn import_local_file(&mut self, path: &Path) -> Result<WallpaperItem, String> {
        if !path.exists() {
            return Err("Selected file does not exist.".into());
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let kind = match ext.as_str() {
            "mp4" | "webm" | "mov" | "mkv" | "m4v" => WallpaperKind::Video,
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => WallpaperKind::Image,
            "html" | "htm" => WallpaperKind::HtmlProject,
            _ => {
                return Err(format!(
                    "Unsupported file format '.{ext}'. Use MP4, WebM, MOV, PNG, JPG, GIF, WebP, or HTML."
                ));
            }
        };

        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Untitled Wallpaper")
            .replace(['_', '-'], " ");

        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let source_str = canonical.to_string_lossy().trim_start_matches("\\\\?\\").to_string();

        // Check if already imported
        if let Some(existing) = self.library.iter().find(|w| w.source == source_str) {
            return Ok(existing.clone());
        }

        let id = format!(
            "user-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );

        let kind_label = match kind {
            WallpaperKind::Video => "Local Video",
            WallpaperKind::Image => "Local Image",
            WallpaperKind::HtmlProject => "HTML Scene",
            _ => "Local Media",
        };

        let item = WallpaperItem {
            id,
            title,
            subtitle: format!("{kind_label} · {}", ext.to_ascii_uppercase()),
            kind,
            source: source_str,
            resolution: ext.to_ascii_uppercase(),
            builtin: false,
            tags: vec!["local".into(), ext],
            params: WallpaperParams::default(),
        };

        self.library.push(item.clone());
        let _ = self.save();
        Ok(item)
    }

    pub fn import_web_url(&mut self, url_str: &str, title_opt: Option<String>) -> Result<WallpaperItem, String> {
        let parsed = url::Url::parse(url_str.trim())
            .map_err(|_| "Enter a valid http:// or https:// URL.".to_string())?;
        if parsed.scheme() != "http" && parsed.scheme() != "https" {
            return Err("Only http:// and https:// URLs are supported.".into());
        }

        let host = parsed.host_str().unwrap_or("Web Scene").to_string();
        let title = title_opt
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| host.clone());

        let id = format!(
            "web-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );

        let item = WallpaperItem {
            id,
            title,
            subtitle: format!("Live Web · {host}"),
            kind: WallpaperKind::Web,
            source: parsed.to_string(),
            resolution: "Web · Live".into(),
            builtin: false,
            tags: vec!["web".into()],
            params: WallpaperParams::default(),
        };

        self.library.push(item.clone());
        let _ = self.save();
        Ok(item)
    }
}
