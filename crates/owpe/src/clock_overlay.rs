use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::Once;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use serde::Deserialize;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SetParent, SetWindowPos,
    UpdateLayeredWindow, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, ULW_ALPHA, WNDCLASSW,
    WS_CHILD, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_VISIBLE,
};

use crate::win32;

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

static REGISTER_CLOCK_CLASS: Once = Once::new();

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn clock_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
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

fn draw_text_line(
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

    // Measure total advance width for centering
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
                    let a = (cov.clamp(0.0, 1.0) * 255.0).round() as u32;
                    if a > 0 {
                        let idx = ((py * buf_w + px) * 4) as usize;
                        // Premultiplied BGRA for UpdateLayeredWindow
                        let old_a = buf[idx + 3] as u32;
                        if a > old_a {
                            buf[idx] = ((rgb[2] as u32 * a) / 255) as u8;
                            buf[idx + 1] = ((rgb[1] as u32 * a) / 255) as u8;
                            buf[idx + 2] = ((rgb[0] as u32 * a) / 255) as u8;
                            buf[idx + 3] = a as u8;
                        }
                    }
                }
            });
        }
        pen_x += scaled.h_advance(gid);
        prev_id = Some(gid);
    }
}

pub struct ClockOverlayHandle {
    tx: Sender<()>,
    join: Option<JoinHandle<()>>,
}

impl ClockOverlayHandle {
    pub fn spawn(
        rect: (i32, i32, i32, i32),
        cfg: ClockOverlayConfig,
        addon_root: Option<std::path::PathBuf>,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let join = thread::Builder::new()
            .name("owpe-clock-overlay".into())
            .spawn(move || {
                run_clock_overlay(rect, cfg, addon_root.as_deref(), rx);
            })
            .ok();
        Self { tx, join }
    }

    pub fn stop(mut self) {
        let _ = self.tx.send(());
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn run_clock_overlay(
    rect: (i32, i32, i32, i32),
    cfg: ClockOverlayConfig,
    addon_root: Option<&Path>,
    rx: mpsc::Receiver<()>,
) {
    let Some(font) = load_clock_font(addon_root, &cfg) else {
        return;
    };
    let Some(worker) = win32::find_worker_w() else {
        return;
    };

    let (x, y, width, height) = rect;
    let w = width.max(1);
    let h = height.max(1);

    let hwnd = unsafe {
        let class_w = to_wide("OWPE_CLOCK_OVERLAY");
        let title_w = to_wide("OWPE Clock Overlay");
        let hinst: HINSTANCE = match GetModuleHandleW(None) {
            Ok(m) => m.into(),
            Err(_) => return,
        };
        REGISTER_CLOCK_CLASS.call_once(|| {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(clock_wnd_proc),
                hInstance: hinst,
                lpszClassName: PCWSTR(class_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let mut pt = POINT { x, y };
        let _ = windows::Win32::Graphics::Gdi::MapWindowPoints(
            None,
            Some(worker),
            std::slice::from_mut(&mut pt),
        );

        let Ok(hw) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_CHILD | WS_VISIBLE,
            pt.x,
            pt.y,
            w,
            h,
            Some(worker),
            None,
            Some(hinst),
            None,
        ) else {
            return;
        };
        let _ = SetWindowPos(
            hw,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        hw
    };

    let mut last_rendered = String::new();
    let rgb = [
        (cfg.color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (cfg.color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (cfg.color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    ];

    loop {
        win32::pump_thread_messages();
        if rx.try_recv().is_ok() {
            break;
        }

        let (time_str, date_str) = format_local_datetime(&cfg.date_format);
        let key = format!("{time_str}|{date_str}");
        if key != last_rendered {
            last_rendered = key;
            let sz = cfg.font_size.clamp(18.0, 160.0) * (h as f32 / 720.0).clamp(0.85, 1.6);
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let cx = w as f32 * cfg.pos_x.clamp(0.05, 0.95);
            let cy = h as f32 * cfg.pos_y.clamp(0.05, 0.95);

            if cfg.show_time && cfg.show_date {
                draw_text_line(&mut pixels, w, h, &font, sz, &time_str, cx, cy, rgb);
                draw_text_line(
                    &mut pixels,
                    w,
                    h,
                    &font,
                    (sz * 0.38).max(16.0),
                    &date_str,
                    cx,
                    cy + sz * 0.56,
                    rgb,
                );
            } else if cfg.show_time {
                draw_text_line(&mut pixels, w, h, &font, sz, &time_str, cx, cy, rgb);
            } else if cfg.show_date {
                draw_text_line(
                    &mut pixels,
                    w,
                    h,
                    &font,
                    (sz * 0.65).max(18.0),
                    &date_str,
                    cx,
                    cy,
                    rgb,
                );
            }

            unsafe {
                let screen_dc = GetDC(None);
                let mem_dc = CreateCompatibleDC(Some(screen_dc));
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: w,
                        biHeight: -h, // top-down DIB
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
                if let Ok(hbmp) =
                    CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
                {
                    if !bits_ptr.is_null() {
                        std::ptr::copy_nonoverlapping(
                            pixels.as_ptr(),
                            bits_ptr.cast::<u8>(),
                            pixels.len(),
                        );
                        let old = SelectObject(mem_dc, hbmp.into());
                        let pt_src = POINT { x: 0, y: 0 };
                        let sz_wnd = SIZE { cx: w, cy: h };
                        let blend = BLENDFUNCTION {
                            BlendOp: AC_SRC_OVER as u8,
                            BlendFlags: 0,
                            SourceConstantAlpha: 255,
                            AlphaFormat: AC_SRC_ALPHA as u8,
                        };
                        let _ = UpdateLayeredWindow(
                            hwnd,
                            Some(screen_dc),
                            None,
                            Some(&sz_wnd),
                            Some(mem_dc),
                            Some(&pt_src),
                            COLORREF(0),
                            Some(&blend),
                            ULW_ALPHA,
                        );
                        SelectObject(mem_dc, old);
                    }
                    let _ = DeleteObject(hbmp.into());
                }
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
            }
        }

        thread::sleep(Duration::from_millis(500));
    }

    unsafe {
        let _ = SetParent(hwnd, None);
        let _ = DestroyWindow(hwnd);
    }
}
