use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use serde::Deserialize;
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ClockOverlayConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub show_date: bool,
    #[serde(default = "default_true")]
    pub show_time: bool,
    #[serde(default = "default_date_format")]
    pub date_format: String,
    #[serde(default)]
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

fn default_true() -> bool {
    true
}
fn default_date_format() -> String {
    "DD MMM YYYY".to_string()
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

pub fn format_local_datetime(date_format: &str) -> (String, String) {
    let st = unsafe { GetLocalTime() };
    let time_str = format!("{:02}:{:02}", st.wHour, st.wMinute);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const WEEKDAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let mon = MONTHS
        .get((st.wMonth as usize).saturating_sub(1))
        .copied()
        .unwrap_or("Jan");
    let wday = WEEKDAYS.get(st.wDayOfWeek as usize).copied().unwrap_or("");
    let date_str = match date_format {
        "YYYY-MM-DD" => format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
        "Weekday, DD MMM" => format!("{wday}, {:02} {mon}", st.wDay),
        "DD.MM.YYYY" => format!("{:02}.{:02}.{:04}", st.wDay, st.wMonth, st.wYear),
        _ => format!("{:02} {mon} {:04}", st.wDay, st.wYear),
    };
    (time_str, date_str)
}

fn load_clock_font(addon_root: Option<&Path>, cfg: &ClockOverlayConfig) -> Option<FontVec> {
    if !cfg.font_file.is_empty() {
        if let Some(root) = addon_root {
            let candidate = root.join(&cfg.font_file);
            if candidate.is_file() {
                if let Ok(bytes) = std::fs::read(&candidate) {
                    if let Ok(f) = FontVec::try_from_vec(bytes) {
                        return Some(f);
                    }
                }
            }
        }
    }
    let preset_path = match cfg.font_name.as_str() {
        "Consolas" => r"C:\Windows\Fonts\consola.ttf",
        "Georgia" => r"C:\Windows\Fonts\georgia.ttf",
        "Segoe UI Light" => r"C:\Windows\Fonts\segoeuil.ttf",
        "Impact" => r"C:\Windows\Fonts\impact.ttf",
        "Palatino" => r"C:\Windows\Fonts\pala.ttf",
        "Trebuchet" => r"C:\Windows\Fonts\trebuc.ttf",
        _ => r"C:\Windows\Fonts\bahnschrift.ttf",
    };
    if let Ok(bytes) = std::fs::read(preset_path) {
        if let Ok(f) = FontVec::try_from_vec(bytes) {
            return Some(f);
        }
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\arial.ttf") {
        if let Ok(f) = FontVec::try_from_vec(bytes) {
            return Some(f);
        }
    }
    None
}

fn draw_text_line_rgba(
    buf: &mut [u8],
    buf_w: i32,
    buf_h: i32,
    font: &FontVec,
    scale_px: f32,
    text: &str,
    center_x: f32,
    baseline_y: f32,
    rgb: [u8; 3],
) {
    let scale = PxScale::from(scale_px);
    let scaled = font.as_scaled(scale);

    let mut total_w = 0.0f32;
    let mut prev_id = None;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev_id {
            total_w += scaled.kern(p, gid);
        }
        total_w += scaled.h_advance(gid);
        prev_id = Some(gid);
    }

    let mut pen_x = center_x - total_w * 0.5;
    let mut prev_id = None;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev_id {
            pen_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(pen_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && px < buf_w && py >= 0 && py < buf_h {
                    let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
                    if a > 0 {
                        let idx = ((py * buf_w + px) * 4) as usize;
                        if a > buf[idx + 3] {
                            buf[idx] = rgb[0];
                            buf[idx + 1] = rgb[1];
                            buf[idx + 2] = rgb[2];
                            buf[idx + 3] = a;
                        }
                    }
                }
            });
        }
        pen_x += scaled.h_advance(gid);
        prev_id = Some(gid);
    }
}

/// CPU-cached RGBA rasterizer for the optional Date & Clock overlay.
/// Re-rasterizes only when the minute ticks or the active asset changes.
pub struct ClockRasterizer {
    pub width: u32,
    pub height: u32,
    loaded_asset: String,
    cfg: Option<ClockOverlayConfig>,
    font: Option<FontVec>,
    last_key: String,
    rgba: Vec<u8>,
}

impl ClockRasterizer {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            loaded_asset: String::new(),
            cfg: None,
            font: None,
            last_key: String::new(),
            rgba: Vec::new(),
        }
    }

    pub fn update(&mut self, asset_path: &str) -> (bool, Option<&[u8]>) {
        if self.loaded_asset != asset_path {
            self.loaded_asset = asset_path.to_string();
            self.last_key.clear();
            self.cfg = None;
            self.font = None;

            if let Some(st) = crate::dx12_engine::load_scene_style(asset_path) {
                if st.clock.enabled && (st.clock.show_time || st.clock.show_date) {
                    let addon_root = Path::new(asset_path)
                        .parent()
                        .and_then(|p| p.parent())
                        .map(PathBuf::from);
                    self.font = load_clock_font(addon_root.as_deref(), &st.clock);
                    if self.font.is_some() {
                        self.cfg = Some(st.clock);
                    }
                }
            }
        }

        let (Some(cfg), Some(font)) = (self.cfg.as_ref(), self.font.as_ref()) else {
            return (false, None);
        };

        let (time_str, date_str) = format_local_datetime(&cfg.date_format);
        let key = format!("{time_str}|{date_str}");
        if key != self.last_key {
            self.last_key = key;
            let w = self.width as i32;
            let h = self.height as i32;
            let needed = (self.width as usize) * (self.height as usize) * 4;
            self.rgba.resize(needed, 0);
            self.rgba.fill(0);

            let sz = cfg.font_size.clamp(18.0, 160.0) * (h as f32 / 720.0).clamp(0.85, 1.6);
            let cx = w as f32 * cfg.pos_x.clamp(0.05, 0.95);
            let cy = h as f32 * cfg.pos_y.clamp(0.05, 0.95);
            let rgb = [
                (cfg.color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (cfg.color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (cfg.color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            ];

            if cfg.show_time && cfg.show_date {
                draw_text_line_rgba(&mut self.rgba, w, h, font, sz, &time_str, cx, cy, rgb);
                draw_text_line_rgba(
                    &mut self.rgba,
                    w,
                    h,
                    font,
                    (sz * 0.38).max(16.0),
                    &date_str,
                    cx,
                    cy + sz * 0.56,
                    rgb,
                );
            } else if cfg.show_time {
                draw_text_line_rgba(&mut self.rgba, w, h, font, sz, &time_str, cx, cy, rgb);
            } else if cfg.show_date {
                draw_text_line_rgba(
                    &mut self.rgba,
                    w,
                    h,
                    font,
                    (sz * 0.65).max(18.0),
                    &date_str,
                    cx,
                    cy,
                    rgb,
                );
            }
            return (true, Some(self.rgba.as_slice()));
        }

        (false, Some(self.rgba.as_slice()))
    }
}
