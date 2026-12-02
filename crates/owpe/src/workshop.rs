use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
};

use crate::config::WallpaperKind;

pub const WALLPAPER_ALIVE_APP_ID: &str = "2003310";

#[derive(Debug, Clone)]
pub struct WorkshopItem {
    pub workshop_id: String,
    pub title: String,
    pub kind: WallpaperKind,
    pub media_path: PathBuf,
    #[allow(dead_code)]
    pub folder_path: PathBuf,
    pub size_label: String,
}

#[derive(Debug, Deserialize, Default)]
struct ProjectJson {
    #[serde(default)]
    title: String,
    #[serde(default)]
    file: String,
    #[serde(default, rename = "type")]
    wp_type: String,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_steam_path_from_registry() -> Option<PathBuf> {
    unsafe {
        let sub = to_wide(r"Software\Valve\Steam");
        let val_name = to_wide("SteamPath");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey)
            .is_err()
        {
            return None;
        }
        let mut buf = vec![0u16; 512];
        let mut byte_len = (buf.len() * 2) as u32;
        let mut reg_type = REG_SZ;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr().cast::<u8>()),
            Some(&mut byte_len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok {
            return None;
        }
        let char_len = (byte_len as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..char_len])
            .trim_end_matches('\0')
            .replace('/', "\\");
        let p = PathBuf::from(s);
        p.is_dir().then_some(p)
    }
}

pub fn discover_steam_libraries() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(reg) = read_steam_path_from_registry() {
        roots.push(reg);
    }
    for fallback in [
        r"C:\Program Files (x86)\Steam",
        r"C:\Program Files\Steam",
        r"D:\Steam",
        r"D:\SteamLibrary",
    ] {
        let p = PathBuf::from(fallback);
        if p.is_dir() && !roots.iter().any(|r| r == &p) {
            roots.push(p);
        }
    }

    let mut libs = roots.clone();
    for root in &roots {
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(raw) = fs::read_to_string(vdf) {
            for line in raw.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("\"path\"") {
                    let cleaned = rest
                        .trim()
                        .trim_matches('"')
                        .replace("\\\\", "\\");
                    let p = PathBuf::from(cleaned);
                    if p.is_dir() && !libs.iter().any(|l| l == &p) {
                        libs.push(p);
                    }
                }
            }
        }
    }
    libs
}

pub fn discover_wallpaper_alive_folders() -> Vec<PathBuf> {
    discover_steam_libraries()
        .into_iter()
        .map(|lib| {
            lib.join("steamapps")
                .join("workshop")
                .join("content")
                .join(WALLPAPER_ALIVE_APP_ID)
        })
        .filter(|p| p.is_dir())
        .collect()
}

fn is_video_ext(ext: &str) -> bool {
    matches!(ext, "mp4" | "webm" | "mkv" | "mov" | "avi" | "wmv" | "m4v")
}

fn is_image_ext(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif")
}

fn find_media_in_dir(dir: &Path, preferred: &str) -> Option<(PathBuf, WallpaperKind)> {
    if !preferred.is_empty() {
        let cand = dir.join(preferred);
        if cand.is_file() {
            let ext = cand
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_video_ext(&ext) {
                return Some((cand, WallpaperKind::Video));
            }
            if is_image_ext(&ext) {
                return Some((cand, WallpaperKind::Image));
            }
        }
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return None;
    };
    let mut fallback_img: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let fname = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if fname.starts_with("preview.") {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if is_video_ext(&ext) {
            return Some((p, WallpaperKind::Video));
        }
        if is_image_ext(&ext) && fallback_img.is_none() {
            fallback_img = Some(p);
        }
    }
    fallback_img.map(|p| (p, WallpaperKind::Image))
}

pub fn scan_workshop_folder(root: &Path) -> Vec<WorkshopItem> {
    let mut items = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return items;
    };

    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let workshop_id = dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("workshop")
            .to_string();

        let proj: ProjectJson = fs::read_to_string(dir.join("project.json"))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        let Some((media_path, mut kind)) = find_media_in_dir(&dir, &proj.file) else {
            continue;
        };
        if proj.wp_type.eq_ignore_ascii_case("video") {
            kind = WallpaperKind::Video;
        }

        let title = if proj.title.trim().is_empty() {
            format!("Workshop #{workshop_id}")
        } else {
            proj.title.trim().to_string()
        };

        let bytes = fs::metadata(&media_path).map(|m| m.len()).unwrap_or(0);
        let size_label = if bytes >= 1024 * 1024 {
            format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
        } else {
            format!("{} KB", (bytes / 1024).max(1))
        };

        items.push(WorkshopItem {
            workshop_id,
            title,
            kind,
            media_path,
            folder_path: dir,
            size_label,
        });
    }

    items.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    items
}

pub fn scan_all_wallpaper_alive() -> (Vec<PathBuf>, Vec<WorkshopItem>) {
    let folders = discover_wallpaper_alive_folders();
    let mut all = Vec::new();
    for f in &folders {
        all.extend(scan_workshop_folder(f));
    }
    (folders, all)
}
