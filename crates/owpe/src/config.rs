use crate::osavm::InstalledAddon;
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
    Addon,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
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

impl FitMode {
    pub fn as_u32(self) -> u32 {
        match self {
            FitMode::Cover => 0,
            FitMode::Contain => 1,
            FitMode::Fill => 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WallpaperParams {
    #[serde(default = "default_speed")]
    pub speed: f32,
    #[serde(default = "default_density")]
    pub density: f32,
    #[serde(default = "default_custom")]
    pub custom: f32,
    #[serde(default)]
    pub fit: FitMode,
    #[serde(default = "default_palette")]
    pub palette: String,
    #[serde(default)]
    pub asset_path: String,
}

fn default_speed() -> f32 {
    1.0
}
fn default_density() -> f32 {
    0.6
}
fn default_custom() -> f32 {
    0.5
}
fn default_palette() -> String {
    "charcoal".to_string()
}

impl Default for WallpaperParams {
    fn default() -> Self {
        Self {
            speed: 1.0,
            density: 0.6,
            custom: 0.5,
            fit: FitMode::Cover,
            palette: "charcoal".to_string(),
            asset_path: String::new(),
        }
    }
}

impl WallpaperParams {
    pub fn palette_index(&self) -> u32 {
        match self.palette.as_str() {
            "paper" => 1,
            "slate" => 2,
            "amber" => 3,
            "moss" => 4,
            _ => 0, // charcoal
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WallpaperItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub kind: WallpaperKind,
    /// For Shader: shader key. For Video/Image: absolute local path.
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GraphicsApi {
    OpenGl,
    Dx11,
    Dx12,
    Vulkan,
}

impl Default for GraphicsApi {
    fn default() -> Self {
        Self::Dx12
    }
}

impl GraphicsApi {
    pub fn label(self) -> &'static str {
        match self {
            GraphicsApi::OpenGl => "OpenGL (Not Recommended)",
            GraphicsApi::Dx11 => "DX11 (Not Recommended)",
            GraphicsApi::Dx12 => "DX12 (Default)",
            GraphicsApi::Vulkan => "Vulkan (High Performance)",
        }
    }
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
    /// Addons are strictly OFF by default until the user explicitly accepts security risks.
    #[serde(default)]
    pub addons_enabled: bool,
    #[serde(default)]
    pub addons_risk_accepted: bool,
    #[serde(default)]
    pub graphics_api: GraphicsApi,
    #[serde(default = "default_true")]
    pub audio_reactive: bool,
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
            addons_enabled: false,
            addons_risk_accepted: false,
            graphics_api: GraphicsApi::Dx12,
            audio_reactive: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppState {
    pub library: Vec<WallpaperItem>,
    pub assignments: HashMap<String, MonitorAssignment>,
    #[serde(default)]
    pub settings: EngineSettings,
    #[serde(default)]
    pub addons: Vec<InstalledAddon>,
}

impl AppState {
    pub fn builtin_wallpapers() -> Vec<WallpaperItem> {
        vec![
            WallpaperItem {
                id: "builtin-topo-contour".into(),
                title: "Topographic Field 04".into(),
                subtitle: "DX12 HLSL elevation isolines & survey grid".into(),
                kind: WallpaperKind::Shader,
                source: "topo-contour".into(),
                resolution: "DX12 Shader".into(),
                builtin: true,
                tags: vec!["shader".into(), "cartography".into(), "calm".into()],
                params: WallpaperParams {
                    speed: 0.75,
                    density: 0.65,
                    custom: 0.5,
                    fit: FitMode::Cover,
                    palette: "charcoal".into(),
                    asset_path: String::new(),
                },
            },
            WallpaperItem {
                id: "builtin-sun-study".into(),
                title: "Architectural Sun Study".into(),
                subtitle: "DX12 HLSL brutalist louvers & solar azimuth".into(),
                kind: WallpaperKind::Shader,
                source: "sun-study".into(),
                resolution: "DX12 Shader".into(),
                builtin: true,
                tags: vec!["shader".into(), "architecture".into(), "warm".into()],
                params: WallpaperParams {
                    speed: 0.55,
                    density: 0.55,
                    custom: 0.5,
                    fit: FitMode::Cover,
                    palette: "paper".into(),
                    asset_path: String::new(),
                },
            },
            WallpaperItem {
                id: "builtin-oscilloscope".into(),
                title: "Braun CRT Oscilloscope".into(),
                subtitle: "DX12 HLSL harmonic trace & phosphor graticule".into(),
                kind: WallpaperKind::Shader,
                source: "oscilloscope".into(),
                resolution: "DX12 Shader".into(),
                builtin: true,
                tags: vec!["shader".into(), "instrument".into(), "dark".into()],
                params: WallpaperParams {
                    speed: 1.0,
                    density: 0.7,
                    custom: 0.5,
                    fit: FitMode::Cover,
                    palette: "amber".into(),
                    asset_path: String::new(),
                },
            },
            WallpaperItem {
                id: "builtin-rain-glass".into(),
                title: "Rain on Drafting Glass".into(),
                subtitle: "DX12 HLSL procedural rain streaks over dusk".into(),
                kind: WallpaperKind::Shader,
                source: "rain-glass".into(),
                resolution: "DX12 Shader".into(),
                builtin: true,
                tags: vec!["shader".into(), "weather".into(), "ambient".into()],
                params: WallpaperParams {
                    speed: 1.0,
                    density: 0.65,
                    custom: 0.5,
                    fit: FitMode::Cover,
                    palette: "slate".into(),
                    asset_path: String::new(),
                },
            },
            WallpaperItem {
                id: "builtin-orrery".into(),
                title: "Celestial Vernier Orrery".into(),
                subtitle: "DX12 HLSL orbital rings & degree dial".into(),
                kind: WallpaperKind::Shader,
                source: "orrery".into(),
                resolution: "DX12 Shader".into(),
                builtin: true,
                tags: vec!["shader".into(), "astronomy".into(), "precision".into()],
                params: WallpaperParams {
                    speed: 0.65,
                    density: 0.6,
                    custom: 0.5,
                    fit: FitMode::Cover,
                    palette: "charcoal".into(),
                    asset_path: String::new(),
                },
            },
            WallpaperItem {
                id: "builtin-kinetic-grid".into(),
                title: "Swiss Vector Field".into(),
                subtitle: "DX12 HLSL harmonic hairline vector array".into(),
                kind: WallpaperKind::Shader,
                source: "kinetic-grid".into(),
                resolution: "DX12 Shader".into(),
                builtin: true,
                tags: vec!["shader".into(), "minimal".into(), "swiss".into()],
                params: WallpaperParams {
                    speed: 0.85,
                    density: 0.6,
                    custom: 0.5,
                    fit: FitMode::Cover,
                    palette: "paper".into(),
                    asset_path: String::new(),
                },
            },
        ]
    }

    pub fn config_path() -> PathBuf {
        let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
        base.join("OWPE").join("state_dx12.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<AppState>(&raw) {
                for b in Self::builtin_wallpapers() {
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
            addons: Vec::new(),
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
            _ => {
                return Err(format!(
                    "Unsupported file format '.{ext}'. Use MP4, WebM, MOV, MKV, PNG, JPG, GIF, or WebP."
                ));
            }
        };

        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Untitled Wallpaper")
            .replace(['_', '-'], " ");

        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let source_str = canonical
            .to_string_lossy()
            .trim_start_matches("\\\\?\\")
            .to_string();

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
            WallpaperKind::Video => "Local Video (FFmpeg -> DX12)",
            WallpaperKind::Image => "Local Image (DX12)",
            WallpaperKind::Shader => "DX12 Shader",
            WallpaperKind::Addon => "OSAVM Addon",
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
}
