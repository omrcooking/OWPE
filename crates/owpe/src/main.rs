#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod clock_overlay;
mod config;
mod dx11_engine;
mod dx12_engine;
mod gl_engine;
mod osavm;
mod vulkan_engine;
mod win32;
mod workshop;

use config::{
    AppState, FitMode, GraphicsApi, MonitorAssignment, WallpaperItem, WallpaperKind,
    WallpaperParams,
};
use dx12_engine::{AddonRuntimeSpec, Dx12Engine};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, ViewportBuilder,
    ViewportCommand,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

mod tokens {
    use eframe::egui::Color32;

    pub const BG_CANVAS: Color32 = Color32::from_rgb(0xF4, 0xF2, 0xED);
    pub const BG_SURFACE: Color32 = Color32::from_rgb(0xFA, 0xF9, 0xF6);
    pub const BG_SUBTLE: Color32 = Color32::from_rgb(0xEA, 0xE6, 0xDD);
    pub const BG_STAGE: Color32 = Color32::from_rgb(0x17, 0x17, 0x15);

    pub const BORDER_HAIRLINE: Color32 = Color32::from_rgb(0xD6, 0xD1, 0xC6);
    pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xB5, 0xAF, 0xA2);

    pub const INK_PRIMARY: Color32 = Color32::from_rgb(0x18, 0x18, 0x16);
    pub const INK_SECONDARY: Color32 = Color32::from_rgb(0x52, 0x4F, 0x48);
    pub const INK_MUTED: Color32 = Color32::from_rgb(0x76, 0x72, 0x68);

    pub const ACCENT: Color32 = Color32::from_rgb(0xD9, 0x43, 0x26);
    pub const ACCENT_INK: Color32 = Color32::from_rgb(0xFA, 0xF9, 0xF6);

    pub const STATUS_ACTIVE: Color32 = Color32::from_rgb(0x25, 0x6F, 0x44);
    pub const STATUS_ERROR: Color32 = Color32::from_rgb(0xB5, 0x2B, 0x22);
    pub const STATUS_ERROR_BG: Color32 = Color32::from_rgb(0xF9, 0xE9, 0xE7);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FilterKind {
    All,
    Shader,
    Video,
    Image,
    Addon,
}

#[derive(Debug)]
enum TrayAction {
    Show,
    TogglePause,
    StopAll,
}

const OWPE_ICON_PNG: &[u8] = include_bytes!("../../../assets/owpe.png");

fn load_window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(OWPE_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

fn build_tray_icon() -> Icon {
    if let Ok(img) = image::load_from_memory(OWPE_ICON_PNG) {
        let resized = img
            .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
            .to_rgba8();
        let (w, h) = resized.dimensions();
        if let Ok(ic) = Icon::from_rgba(resized.into_raw(), w, h) {
            return ic;
        }
    }
    let rgba = vec![0x18u8; 32 * 32 * 4];
    Icon::from_rgba(rgba, 32, 32).expect("valid 32x32 fallback icon")
}

fn palette_colors(name: &str) -> (Color32, Color32, Color32, Color32) {
    match name {
        "paper" => (
            Color32::from_rgb(0xF2, 0xEF, 0xE8),
            Color32::from_rgb(0x1B, 0x1A, 0x18),
            Color32::from_rgb(0xCF, 0xC9, 0xBC),
            Color32::from_rgb(0xD9, 0x43, 0x26),
        ),
        "slate" => (
            Color32::from_rgb(0x14, 0x19, 0x1F),
            Color32::from_rgb(0xDC, 0xE3, 0xEA),
            Color32::from_rgb(0x2A, 0x36, 0x42),
            Color32::from_rgb(0xE0, 0x7A, 0x3F),
        ),
        "amber" => (
            Color32::from_rgb(0x12, 0x11, 0x0E),
            Color32::from_rgb(0xF0, 0xB4, 0x4B),
            Color32::from_rgb(0x33, 0x2C, 0x1E),
            Color32::from_rgb(0xE8, 0x6A, 0x2C),
        ),
        "moss" => (
            Color32::from_rgb(0x15, 0x1A, 0x16),
            Color32::from_rgb(0xD8, 0xE0, 0xD5),
            Color32::from_rgb(0x2B, 0x36, 0x2E),
            Color32::from_rgb(0xC9, 0x6A, 0x3B),
        ),
        _ => (
            Color32::from_rgb(0x16, 0x16, 0x14),
            Color32::from_rgb(0xE6, 0xE2, 0xD8),
            Color32::from_rgb(0x3D, 0x3B, 0x36),
            Color32::from_rgb(0xD9, 0x43, 0x26),
        ),
    }
}

fn resolve_target_rect(
    target: &str,
    monitors: &[win32::MonitorInfo],
    vb: win32::VirtualDesktopBounds,
) -> Option<(i32, i32, i32, i32)> {
    if target == "span" {
        return Some((vb.x, vb.y, vb.width, vb.height));
    }
    monitors
        .iter()
        .find(|m| m.id == target)
        .map(|m| (m.x, m.y, m.width, m.height))
}

fn braun_slider(ui: &mut egui::Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    let min = *range.start();
    let max = *range.end();
    let desired = Vec2::new(ui.available_width().max(120.0), 22.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click_and_drag());

    let mut changed = false;
    let pad = 6.0;
    let track_left = rect.left() + pad;
    let track_right = rect.right() - pad;
    let track_w = (track_right - track_left).max(1.0);

    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
            let next = min + t * (max - min);
            if (next - *value).abs() > 1e-4 {
                *value = next;
                changed = true;
            }
        }
    }

    let t = ((*value - min) / (max - min).max(1e-5)).clamp(0.0, 1.0);
    let thumb_x = track_left + t * track_w;
    let cy = rect.center().y;
    let p = ui.painter();

    // Base recessed rail
    let rail_rect = Rect::from_min_max(
        Pos2::new(track_left, cy - 2.0),
        Pos2::new(track_right, cy + 2.0),
    );
    p.rect_filled(rail_rect, 1.0, tokens::BORDER_HAIRLINE);

    // Active filled segment
    let active_color = if resp.dragged() || resp.hovered() {
        tokens::ACCENT
    } else {
        tokens::INK_PRIMARY
    };
    let fill_rect = Rect::from_min_max(
        Pos2::new(track_left, cy - 2.0),
        Pos2::new(thumb_x, cy + 2.0),
    );
    p.rect_filled(fill_rect, 1.0, active_color);

    // Tactile Braun rectangular fader cap
    let thumb_rect = Rect::from_center_size(Pos2::new(thumb_x, cy), Vec2::new(11.0, 16.0));
    p.rect_filled(thumb_rect, 2.0, tokens::INK_PRIMARY);
    p.rect_stroke(
        thumb_rect,
        2.0,
        Stroke::new(1.5, tokens::BG_SURFACE),
        StrokeKind::Outside,
    );
    // Center hairline indicator on fader cap
    p.line_segment(
        [Pos2::new(thumb_x, cy - 4.0), Pos2::new(thumb_x, cy + 4.0)],
        Stroke::new(1.2, if resp.dragged() || resp.hovered() { tokens::ACCENT } else { tokens::BG_SURFACE }),
    );

    changed
}

fn configure_theme(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\bahnschrift.ttf") {
        fonts
            .font_data
            .insert("bahnschrift".into(), Arc::new(FontData::from_owned(bytes)));
        if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
            fam.insert(0, "bahnschrift".into());
        }
    }
    for mono_path in [
        "C:\\Windows\\Fonts\\CascadiaMono.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(mono_path) {
            fonts
                .font_data
                .insert("win_mono".into(), Arc::new(FontData::from_owned(bytes)));
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                fam.insert(0, "win_mono".into());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::light();
    style.visuals.panel_fill = tokens::BG_CANVAS;
    style.visuals.window_fill = tokens::BG_SURFACE;
    style.visuals.extreme_bg_color = tokens::BG_SURFACE;
    style.visuals.faint_bg_color = tokens::BG_SUBTLE;
    style.visuals.selection.bg_fill = tokens::ACCENT;
    style.visuals.selection.stroke = Stroke::new(1.0, tokens::ACCENT_INK);
    style.visuals.widgets.noninteractive.bg_fill = tokens::BG_SURFACE;
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, tokens::INK_PRIMARY);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tokens::BORDER_HAIRLINE);
    style.visuals.widgets.inactive.bg_fill = tokens::BG_SURFACE;
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, tokens::INK_PRIMARY);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens::BORDER_STRONG);
    style.visuals.widgets.inactive.corner_radius = CornerRadius::same(2);
    style.visuals.widgets.hovered.bg_fill = tokens::BG_SUBTLE;
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, tokens::INK_PRIMARY);
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens::INK_PRIMARY);
    style.visuals.widgets.hovered.corner_radius = CornerRadius::same(2);
    style.visuals.widgets.active.bg_fill = tokens::INK_PRIMARY;
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, tokens::BG_SURFACE);
    style.visuals.widgets.active.corner_radius = CornerRadius::same(2);
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    ctx.set_style(style);
}

struct OwpeApp {
    state: AppState,
    monitors: Vec<win32::MonitorInfo>,
    virtual_bounds: win32::VirtualDesktopBounds,
    engine: Arc<Mutex<Dx12Engine>>,
    selected_monitor_id: String,
    selected_wallpaper_id: String,
    filter: FilterKind,
    search_query: String,
    global_paused: Arc<AtomicBool>,
    auto_paused: Arc<AtomicBool>,
    auto_pause_enabled: Arc<AtomicBool>,
    studio_visible: Arc<AtomicBool>,
    autostart: bool,
    error_banner: Option<String>,
    show_addon_consent: bool,
    consent_checkbox: bool,
    show_settings: bool,
    show_workshop: bool,
    workshop_folders: Vec<std::path::PathBuf>,
    workshop_items: Vec<workshop::WorkshopItem>,
    workshop_search: String,
    preview_time: f32,
    last_frame: Instant,
    tray_rx: Receiver<TrayAction>,
    _tray_icon: Option<TrayIcon>,
    allow_close: Arc<AtomicBool>,
}

impl OwpeApp {
    fn new(cc: &eframe::CreationContext<'_>, start_minimized: bool) -> Self {
        configure_theme(&cc.egui_ctx);

        let state = AppState::load();
        audio::set_enabled(state.settings.audio_reactive);
        audio::start_audio_monitor();
        let engine = Arc::new(Mutex::new(Dx12Engine::new()));
        let global_paused = Arc::new(AtomicBool::new(false));
        let auto_paused = Arc::new(AtomicBool::new(false));
        let auto_pause_enabled = Arc::new(AtomicBool::new(state.settings.auto_pause_fullscreen));
        let studio_visible = Arc::new(AtomicBool::new(!start_minimized));
        let allow_close = Arc::new(AtomicBool::new(false));

        // Background fullscreen auto-pause watcher (0% UI overhead even when hidden in tray)
        {
            let fs_engine = Arc::clone(&engine);
            let fs_global = Arc::clone(&global_paused);
            let fs_auto = Arc::clone(&auto_paused);
            let fs_enabled = Arc::clone(&auto_pause_enabled);
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(1500));
                if !fs_enabled.load(Ordering::Relaxed) {
                    if fs_auto.swap(false, Ordering::SeqCst) {
                        if let Ok(eng) = fs_engine.lock() {
                            eng.set_all_paused(fs_global.load(Ordering::SeqCst));
                        }
                    }
                    continue;
                }
                let active = fs_engine
                    .lock()
                    .map(|e| e.active_count() > 0)
                    .unwrap_or(false);
                if active {
                    let fs = win32::is_fullscreen_app_active();
                    if fs != fs_auto.load(Ordering::SeqCst) {
                        fs_auto.store(fs, Ordering::SeqCst);
                        if let Ok(eng) = fs_engine.lock() {
                            eng.set_all_paused(fs_global.load(Ordering::SeqCst) || fs);
                        }
                    }
                }
            });
        }

        let (tray_tx, tray_rx) = mpsc::channel();
        let tray_menu = Menu::new();
        let item_show = MenuItem::with_id("show", "Open OWPE Studio", true, None);
        let item_pause = MenuItem::with_id("pause", "Pause / Resume Wallpapers", true, None);
        let item_stop = MenuItem::with_id("stop", "Stop Desktop Wallpaper", true, None);
        let item_quit = MenuItem::with_id("quit", "Quit OWPE", true, None);
        let _ = tray_menu.append_items(&[&item_show, &item_pause, &item_stop, &item_quit]);

        let tray_icon = TrayIconBuilder::new()
            .with_menu(Box::new(tray_menu))
            .with_tooltip("OWPE — Native DirectX 12 Wallpaper Engine")
            .with_icon(build_tray_icon())
            .build()
            .ok();

        let menu_tx = tray_tx.clone();
        let menu_ctx = cc.egui_ctx.clone();
        let menu_engine = Arc::clone(&engine);
        let menu_paused = Arc::clone(&global_paused);
        let menu_auto = Arc::clone(&auto_paused);
        let menu_visible = Arc::clone(&studio_visible);
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
            match ev.id.0.as_str() {
                "show" => {
                    menu_visible.store(true, Ordering::SeqCst);
                    win32::set_studio_window_visible(true);
                    let _ = menu_tx.send(TrayAction::Show);
                    menu_ctx.request_repaint();
                }
                "pause" => {
                    let next = !menu_paused.load(Ordering::SeqCst);
                    menu_paused.store(next, Ordering::SeqCst);
                    if let Ok(eng) = menu_engine.lock() {
                        eng.set_all_paused(next || menu_auto.load(Ordering::SeqCst));
                    }
                    let _ = menu_tx.send(TrayAction::TogglePause);
                    if menu_visible.load(Ordering::SeqCst) {
                        menu_ctx.request_repaint();
                    }
                }
                "stop" => {
                    if let Ok(mut eng) = menu_engine.lock() {
                        eng.stop_all();
                    }
                    let _ = menu_tx.send(TrayAction::StopAll);
                    if menu_visible.load(Ordering::SeqCst) {
                        menu_ctx.request_repaint();
                    }
                }
                "quit" => {
                    if let Ok(mut eng) = menu_engine.lock() {
                        eng.stop_all();
                    }
                    std::process::exit(0);
                }
                _ => {}
            }
        }));

        let click_tx = tray_tx.clone();
        let click_ctx = cc.egui_ctx.clone();
        let click_visible = Arc::clone(&studio_visible);
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                click_visible.store(true, Ordering::SeqCst);
                win32::set_studio_window_visible(true);
                let _ = click_tx.send(TrayAction::Show);
                click_ctx.request_repaint();
            }
        }));

        let monitors = win32::enumerate_monitors();
        let virtual_bounds = win32::get_virtual_desktop_bounds();
        let mut error_banner = None;

        // Restore previously active DX12 wallpapers on startup
        if let Ok(mut eng) = engine.lock() {
            for (target, assign) in &state.assignments {
                if let Some(item) = state.library.iter().find(|w| w.id == assign.wallpaper_id) {
                    if item.kind == WallpaperKind::Addon && !state.settings.addons_enabled {
                        continue;
                    }
                    let addon_spec = if item.kind == WallpaperKind::Addon {
                        state
                            .addons
                            .iter()
                            .find(|a| a.enabled && a.manifest.addon.id == item.source)
                            .map(|a| AddonRuntimeSpec {
                                shader_path: a.shader_path(),
                                script_path: a.script_path(),
                                dll_path: a.dll_path(),
                                permissions: a.manifest.permissions.clone(),
                            })
                    } else {
                        None
                    };
                    if item.kind == WallpaperKind::Addon && addon_spec.is_none() {
                        continue;
                    }
                    if let Some(rect) = resolve_target_rect(target, &monitors, virtual_bounds) {
                        if let Err(err) = eng.apply(
                            target,
                            rect,
                            item.clone(),
                            assign.params.clone(),
                            assign.paused,
                            state.settings.target_fps,
                            addon_spec,
                            state.settings.graphics_api,
                        ) {
                            error_banner = Some(err);
                        }
                    }
                }
            }
        }

        let selected_monitor_id = monitors
            .first()
            .map(|m| m.id.clone())
            .unwrap_or_else(|| "monitor-1".into());
        let selected_wallpaper_id = state
            .library
            .first()
            .map(|w| w.id.clone())
            .unwrap_or_default();

        if start_minimized {
            win32::set_studio_window_visible(false);
        }

        Self {
            state,
            monitors,
            virtual_bounds,
            engine,
            selected_monitor_id,
            selected_wallpaper_id,
            filter: FilterKind::All,
            search_query: String::new(),
            global_paused,
            auto_paused,
            auto_pause_enabled,
            studio_visible,
            autostart: win32::is_autostart_enabled(),
            error_banner,
            show_addon_consent: false,
            consent_checkbox: false,
            show_settings: false,
            show_workshop: false,
            workshop_folders: Vec::new(),
            workshop_items: Vec::new(),
            workshop_search: String::new(),
            preview_time: 0.0,
            last_frame: Instant::now(),
            tray_rx,
            _tray_icon: tray_icon,
            allow_close,
        }
    }

    fn target_key(&self) -> String {
        if self.state.settings.span_all_monitors {
            "span".to_string()
        } else {
            self.selected_monitor_id.clone()
        }
    }

    fn selected_wallpaper(&self) -> Option<&WallpaperItem> {
        self.state
            .library
            .iter()
            .find(|w| w.id == self.selected_wallpaper_id)
    }

    fn addon_spec_for(&self, item: &WallpaperItem) -> Option<AddonRuntimeSpec> {
        if item.kind != WallpaperKind::Addon || !self.state.settings.addons_enabled {
            return None;
        }
        self.state
            .addons
            .iter()
            .find(|a| a.enabled && a.manifest.addon.id == item.source)
            .map(|a| AddonRuntimeSpec {
                shader_path: a.shader_path(),
                script_path: a.script_path(),
                dll_path: a.dll_path(),
                permissions: a.manifest.permissions.clone(),
            })
    }

    fn sync_addons_to_library(&mut self) {
        // Remove disabled or globally-off addon entries from active library & stop running ones
        let allowed_ids: Vec<String> = if self.state.settings.addons_enabled {
            self.state
                .addons
                .iter()
                .filter(|a| a.enabled)
                .map(|a| a.wallpaper_id())
                .collect()
        } else {
            Vec::new()
        };

        let removed_wp_ids: Vec<String> = self
            .state
            .library
            .iter()
            .filter(|w| w.kind == WallpaperKind::Addon && !allowed_ids.contains(&w.id))
            .map(|w| w.id.clone())
            .collect();

        if !removed_wp_ids.is_empty() {
            self.state
                .library
                .retain(|w| w.kind != WallpaperKind::Addon || allowed_ids.contains(&w.id));
            let stop_targets: Vec<String> = self
                .state
                .assignments
                .iter()
                .filter(|(_, a)| removed_wp_ids.contains(&a.wallpaper_id))
                .map(|(k, _)| k.clone())
                .collect();
            for t in stop_targets {
                self.state.assignments.remove(&t);
                if let Ok(mut eng) = self.engine.lock() {
                    eng.stop_target(&t);
                }
            }
        }

        if self.state.settings.addons_enabled {
            for addon in &self.state.addons {
                if !addon.enabled {
                    continue;
                }
                let wp_id = addon.wallpaper_id();
                if !self.state.library.iter().any(|w| w.id == wp_id) {
                    let custom_default = addon
                        .manifest
                        .params
                        .first()
                        .map(|p| p.default)
                        .unwrap_or(0.5);
                    let bundled_scene = std::path::Path::new(&addon.root_dir)
                        .join("Content")
                        .join("scene.obj");
                    let default_asset = if bundled_scene.is_file() {
                        bundled_scene.to_string_lossy().to_string()
                    } else {
                        String::new()
                    };
                    self.state.library.push(WallpaperItem {
                        id: wp_id,
                        title: addon.manifest.addon.name.clone(),
                        subtitle: format!(
                            "Addon v{} · {}",
                            addon.manifest.addon.version, addon.manifest.addon.author
                        ),
                        kind: WallpaperKind::Addon,
                        source: addon.manifest.addon.id.clone(),
                        resolution: "Addon".into(),
                        builtin: false,
                        tags: vec!["addon".into(), "owpe".into()],
                        params: WallpaperParams {
                            custom: custom_default,
                            asset_path: default_asset,
                            ..WallpaperParams::default()
                        },
                    });
                }
            }
        }

        if !self
            .state
            .library
            .iter()
            .any(|w| w.id == self.selected_wallpaper_id)
        {
            self.selected_wallpaper_id = self
                .state
                .library
                .first()
                .map(|w| w.id.clone())
                .unwrap_or_default();
        }
        let _ = self.state.save();
    }

    fn apply_selected(&mut self) {
        self.monitors = win32::enumerate_monitors();
        self.virtual_bounds = win32::get_virtual_desktop_bounds();

        let Some(item) = self.selected_wallpaper().cloned() else {
            return;
        };
        if item.kind == WallpaperKind::Addon && !self.state.settings.addons_enabled {
            self.error_banner = Some("Enable OSAVM Addons before running .owpe packages.".into());
            return;
        }
        let addon_spec = self.addon_spec_for(&item);
        let target = self.target_key();
        let Some(rect) = resolve_target_rect(&target, &self.monitors, self.virtual_bounds) else {
            self.error_banner = Some("Target monitor could not be resolved.".into());
            return;
        };

        if target == "span" {
            self.state.assignments.retain(|k, _| k == "span");
        } else {
            self.state.assignments.remove("span");
        }

        let params = item.params.clone();
        let paused =
            self.global_paused.load(Ordering::SeqCst) || self.auto_paused.load(Ordering::SeqCst);
        let apply_res = self
            .engine
            .lock()
            .map_err(|_| "Engine lock poisoned".to_string())
            .and_then(|mut eng| {
                eng.apply(
                    &target,
                    rect,
                    item.clone(),
                    params.clone(),
                    paused,
                    self.state.settings.target_fps,
                    addon_spec,
                    self.state.settings.graphics_api,
                )
            });

        match apply_res {
            Ok(()) => {
                self.error_banner = None;
                self.state.assignments.insert(
                    target,
                    MonitorAssignment {
                        wallpaper_id: item.id,
                        paused: false,
                        params,
                    },
                );
                let _ = self.state.save();
            }
            Err(err) => {
                self.error_banner = Some(err);
            }
        }
    }

    fn push_live_params(&mut self, wp_id: &str, params: WallpaperParams) {
        if let Some(lib) = self.state.library.iter_mut().find(|w| w.id == wp_id) {
            lib.params = params.clone();
        }
        let target = self.target_key();
        if let Some(assign) = self.state.assignments.get_mut(&target) {
            if assign.wallpaper_id == wp_id {
                assign.params = params.clone();
                if let Some(item) = self.state.library.iter().find(|w| w.id == wp_id).cloned() {
                    let addon_spec = self.addon_spec_for(&item);
                    if let Ok(eng) = self.engine.lock() {
                        eng.update_params(
                            &target,
                            item,
                            params,
                            self.state.settings.target_fps,
                            addon_spec,
                        );
                    }
                }
            }
        }
        let _ = self.state.save();
    }

    fn draw_schematic_preview(&self, painter: &egui::Painter, rect: Rect, wp: &WallpaperItem, t: f32) {
        let (bg, fg, muted, accent) = palette_colors(&wp.params.palette);
        painter.rect_filled(rect, 0.0, bg);

        if wp.kind != WallpaperKind::Shader {
            painter.rect_stroke(
                rect.shrink(12.0),
                0.0,
                Stroke::new(1.0, muted),
                StrokeKind::Inside,
            );
            let label = match wp.kind {
                WallpaperKind::Video => "VIDEO",
                WallpaperKind::Image => "IMAGE",
                WallpaperKind::Addon => "ADDON",
                WallpaperKind::Shader => "SHADER",
            };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(11.0),
                fg,
            );
            return;
        }

        let w = rect.width();
        let h = rect.height();
        let origin = rect.min;

        match wp.source.as_str() {
            "topo-contour" => {
                for i in 0..7 {
                    let is_major = i % 3 == 0;
                    let stroke = Stroke::new(if is_major { 1.5 } else { 1.0 }, if is_major { accent } else { fg.gamma_multiply(0.38) });
                    let mut pts = Vec::with_capacity(28);
                    for s in 0..=27 {
                        let nx = s as f32 / 27.0;
                        let x = origin.x + nx * w;
                        let y = origin.y + h * 0.5
                            + (nx * 6.0 + i as f32 * 0.7 + t * 0.7).sin() * (h * 0.16)
                            + (i as f32 - 3.0) * (h * 0.11);
                        pts.push(Pos2::new(x, y.clamp(rect.top(), rect.bottom())));
                    }
                    painter.add(egui::Shape::line(pts, stroke));
                }
            }
            "sun-study" => {
                for i in 0..6 {
                    let x0 = origin.x + (i as f32 / 6.0) * w + ((t * 12.0) % (w / 6.0));
                    painter.line_segment(
                        [Pos2::new(x0, rect.top()), Pos2::new(x0 - h * 0.35, rect.bottom())],
                        Stroke::new(6.0, fg.gamma_multiply(0.10)),
                    );
                }
                let center = Pos2::new(origin.x + w * 0.7, origin.y + h * 0.5);
                let rad = h * 0.28;
                painter.circle_stroke(center, rad, Stroke::new(1.0, muted));
                let a = t * 0.4;
                let sun = Pos2::new(center.x + a.cos() * rad, center.y + a.sin() * rad);
                painter.line_segment([center, sun], Stroke::new(1.2, accent));
                painter.circle_filled(sun, 3.5, accent);
            }
            "oscilloscope" => {
                let mut pts = Vec::with_capacity(64);
                for i in 0..=63 {
                    let nx = i as f32 / 63.0;
                    let x = origin.x + nx * w;
                    let y = origin.y + h * 0.5
                        + (nx * 18.0 + t * 2.2).sin() * (h * 0.22) * (nx * 6.28 - t * 0.6).cos();
                    pts.push(Pos2::new(x, y));
                }
                painter.add(egui::Shape::line(pts, Stroke::new(1.6, fg)));
            }
            "rain-glass" => {
                painter.line_segment(
                    [
                        Pos2::new(rect.left(), origin.y + h * 0.65),
                        Pos2::new(rect.right(), origin.y + h * 0.65),
                    ],
                    Stroke::new(1.0, muted),
                );
                for i in 0..18 {
                    let x = origin.x + ((i * 37) as f32 % w);
                    let y = origin.y + (((i * 53) as f32 + t * 55.0) % h);
                    painter.line_segment(
                        [Pos2::new(x, y), Pos2::new(x, (y - 16.0).max(rect.top()))],
                        Stroke::new(1.0, fg.gamma_multiply(0.35)),
                    );
                    painter.circle_filled(Pos2::new(x, y), 2.0, if i % 5 == 0 { accent } else { fg });
                }
            }
            "orrery" => {
                let c = rect.center();
                painter.circle_filled(c, 3.5, accent);
                let max_r = h.min(w) * 0.4;
                for i in 1..=4 {
                    let r = max_r * (i as f32 / 4.0);
                    painter.circle_stroke(c, r, Stroke::new(1.0, muted));
                    let a = t * (0.9 / i as f32) + i as f32 * 1.3;
                    let p = Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r);
                    painter.circle_filled(p, 2.6, if i == 4 { accent } else { fg });
                }
            }
            _ => {
                let cols = 10;
                let rows = 5;
                for r in 0..rows {
                    for c in 0..cols {
                        let cx = origin.x + (c as f32 + 0.5) * (w / cols as f32);
                        let cy = origin.y + (r as f32 + 0.5) * (h / rows as f32);
                        let a = ((c as f32 * 0.6 + t).sin() * (r as f32 * 0.7 - t * 0.6).cos()) * 3.14;
                        let dx = a.cos() * 6.0;
                        let dy = a.sin() * 6.0;
                        let col = if a.sin().abs() > 0.85 { accent } else { fg.gamma_multiply(0.6) };
                        painter.line_segment(
                            [Pos2::new(cx - dx, cy - dy), Pos2::new(cx + dx, cy + dy)],
                            Stroke::new(1.2, col),
                        );
                    }
                }
            }
        }
    }

    fn render_title_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("custom_title_bar")
            .exact_height(46.0)
            .frame(
                Frame::new()
                    .fill(tokens::BG_SURFACE)
                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                    .inner_margin(Margin {
                        left: 18,
                        right: 0,
                        top: 0,
                        bottom: 0,
                    }),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Brand + draggable region
                    ui.label(
                        RichText::new("OWPE")
                            .size(15.0)
                            .strong()
                            .color(tokens::INK_PRIMARY),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Open Wallpaper Engine")
                            .size(12.0)
                            .color(tokens::INK_MUTED),
                    );

                    // Flexible drag spacer
                    let avail = (ui.available_width() - 500.0).max(20.0);
                    let (drag_rect, drag_resp) =
                        ui.allocate_exact_size(Vec2::new(avail, 44.0), Sense::click_and_drag());
                    if drag_resp.drag_started() {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                    }
                    let _ = drag_rect;

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Crisp vector-drawn Window Control Buttons (Close, Maximize, Minimize)
                        let (close_rect, close_resp) =
                            ui.allocate_exact_size(Vec2::new(44.0, 44.0), Sense::click());
                        let close_fg = if close_resp.hovered() {
                            ui.painter().rect_filled(close_rect, 0.0, tokens::ACCENT);
                            tokens::ACCENT_INK
                        } else {
                            tokens::INK_SECONDARY
                        };
                        let cc = close_rect.center();
                        let r = 4.5;
                        ui.painter().line_segment(
                            [Pos2::new(cc.x - r, cc.y - r), Pos2::new(cc.x + r, cc.y + r)],
                            Stroke::new(1.4, close_fg),
                        );
                        ui.painter().line_segment(
                            [Pos2::new(cc.x + r, cc.y - r), Pos2::new(cc.x - r, cc.y + r)],
                            Stroke::new(1.4, close_fg),
                        );
                        if close_resp.clicked() {
                            if self.state.settings.minimize_to_tray {
                                self.studio_visible.store(false, Ordering::SeqCst);
                                win32::set_studio_window_visible(false);
                            } else {
                                if let Ok(mut eng) = self.engine.lock() {
                                    eng.stop_all();
                                }
                                self.allow_close.store(true, Ordering::SeqCst);
                                ctx.send_viewport_cmd(ViewportCommand::Close);
                            }
                        }

                        let (max_rect, max_resp) =
                            ui.allocate_exact_size(Vec2::new(42.0, 44.0), Sense::click());
                        if max_resp.hovered() {
                            ui.painter().rect_filled(max_rect, 0.0, tokens::BG_SUBTLE);
                        }
                        let mc = max_rect.center();
                        ui.painter().rect_stroke(
                            Rect::from_center_size(mc, Vec2::new(9.0, 9.0)),
                            0.0,
                            Stroke::new(1.3, tokens::INK_SECONDARY),
                            StrokeKind::Inside,
                        );
                        if max_resp.clicked() {
                            let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                        }

                        let (min_rect, min_resp) =
                            ui.allocate_exact_size(Vec2::new(42.0, 44.0), Sense::click());
                        if min_resp.hovered() {
                            ui.painter().rect_filled(min_rect, 0.0, tokens::BG_SUBTLE);
                        }
                        let nc = min_rect.center();
                        ui.painter().line_segment(
                            [Pos2::new(nc.x - 5.0, nc.y), Pos2::new(nc.x + 5.0, nc.y)],
                            Stroke::new(1.4, tokens::INK_SECONDARY),
                        );
                        if min_resp.clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }

                        ui.separator();

                        let active = self
                            .engine
                            .lock()
                            .map(|e| e.active_count() > 0)
                            .unwrap_or(false);
                        if ui
                            .add_enabled(
                                active,
                                egui::Button::new(
                                    RichText::new("Stop Desktop")
                                        .size(12.0)
                                        .color(tokens::STATUS_ERROR),
                                ),
                            )
                            .clicked()
                        {
                            if let Ok(mut eng) = self.engine.lock() {
                                eng.stop_all();
                            }
                            self.state.assignments.clear();
                            self.global_paused.store(false, Ordering::SeqCst);
                            self.auto_paused.store(false, Ordering::SeqCst);
                            let _ = self.state.save();
                        }

                        let is_paused = self.global_paused.load(Ordering::SeqCst);
                        let pause_lbl = if is_paused {
                            "Resume All"
                        } else {
                            "Pause All"
                        };
                        if ui
                            .add_enabled(active, egui::Button::new(RichText::new(pause_lbl).size(12.0)))
                            .clicked()
                        {
                            let next = !is_paused;
                            self.global_paused.store(next, Ordering::SeqCst);
                            if let Ok(eng) = self.engine.lock() {
                                eng.set_all_paused(next || self.auto_paused.load(Ordering::SeqCst));
                            }
                        }

                        if ui
                            .add(egui::Button::new(RichText::new("Settings").size(12.0)))
                            .clicked()
                        {
                            self.show_settings = !self.show_settings;
                        }

                        if ui
                            .add(egui::Button::new(RichText::new("Workshop").size(12.0)))
                            .clicked()
                        {
                            let (folders, items) = workshop::scan_all_wallpaper_alive();
                            self.workshop_folders = folders;
                            self.workshop_items = items;
                            self.show_workshop = true;
                        }

                        if ui
                            .add(egui::Button::new(RichText::new("Import File").size(12.0)))
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_title("Import Wallpaper Media")
                                .add_filter(
                                    "Wallpapers (Video, Image)",
                                    &[
                                        "mp4", "webm", "mov", "mkv", "m4v", "png", "jpg", "jpeg",
                                        "webp", "gif", "bmp",
                                    ],
                                )
                                .pick_file()
                            {
                                match self.state.import_local_file(&path) {
                                    Ok(item) => {
                                        self.selected_wallpaper_id = item.id;
                                        self.error_banner = None;
                                    }
                                    Err(e) => self.error_banner = Some(e),
                                }
                            }
                        }
                    });
                });
            });
    }

    fn render_inspector(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("inspector_rail")
            .exact_width(320.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(tokens::BG_SURFACE)
                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                    .inner_margin(Margin::same(20)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let wp_opt = self.selected_wallpaper().cloned();
                    if let Some(wp) = wp_opt {
                        ui.label(
                            RichText::new(&wp.title)
                                .size(20.0)
                                .strong()
                                .color(tokens::INK_PRIMARY),
                        );
                        ui.label(
                            RichText::new(&wp.subtitle)
                                .size(12.0)
                                .monospace()
                                .color(tokens::INK_MUTED),
                        );
                        ui.add_space(12.0);

                        ui.horizontal(|ui| {
                            let apply_label = if self.state.settings.span_all_monitors {
                                "Apply Across All Displays".to_string()
                            } else {
                                let idx = self
                                    .monitors
                                    .iter()
                                    .find(|m| m.id == self.selected_monitor_id)
                                    .map(|m| m.index)
                                    .unwrap_or(1);
                                format!("Apply to Display {idx}")
                            };

                            let btn = egui::Button::new(
                                RichText::new(apply_label)
                                    .size(12.5)
                                    .strong()
                                    .color(tokens::ACCENT_INK),
                            )
                            .fill(tokens::ACCENT)
                            .stroke(Stroke::new(1.0, tokens::ACCENT));

                            if ui
                                .add_sized(
                                    Vec2::new(
                                        if wp.builtin {
                                            ui.available_width()
                                        } else {
                                            ui.available_width() - 74.0
                                        },
                                        34.0,
                                    ),
                                    btn,
                                )
                                .clicked()
                            {
                                self.apply_selected();
                            }

                            if !wp.builtin
                                && ui
                                    .add_sized(
                                        Vec2::new(66.0, 34.0),
                                        egui::Button::new(
                                            RichText::new("Remove")
                                                .size(12.0)
                                                .color(tokens::STATUS_ERROR),
                                        ),
                                    )
                                    .clicked()
                            {
                                let rm_id = wp.id.clone();
                                self.state.library.retain(|w| w.builtin || w.id != rm_id);
                                let keys: Vec<String> = self
                                    .state
                                    .assignments
                                    .iter()
                                    .filter(|(_, a)| a.wallpaper_id == rm_id)
                                    .map(|(k, _)| k.clone())
                                    .collect();
                                for k in keys {
                                    self.state.assignments.remove(&k);
                                    if let Ok(mut eng) = self.engine.lock() {
                                        eng.stop_target(&k);
                                    }
                                }
                                self.selected_wallpaper_id = self
                                    .state
                                    .library
                                    .first()
                                    .map(|w| w.id.clone())
                                    .unwrap_or_default();
                                let _ = self.state.save();
                            }
                        });

                        ui.add_space(16.0);
                        ui.separator();
                        ui.add_space(10.0);

                        ui.label(
                            RichText::new("PARAMETERS")
                                .size(11.0)
                                .strong()
                                .color(tokens::INK_SECONDARY),
                        );
                        ui.add_space(8.0);

                        let mut params = wp.params.clone();
                        let mut changed = false;

                        if wp.kind == WallpaperKind::Shader || wp.kind == WallpaperKind::Addon {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Motion Speed").size(12.0));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{:.2}x", params.speed))
                                            .size(12.0)
                                            .monospace(),
                                    );
                                });
                            });
                            if braun_slider(ui, &mut params.speed, 0.1..=2.5) {
                                changed = true;
                            }

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Field Density").size(12.0));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{}%", (params.density * 100.0).round() as i32))
                                            .size(12.0)
                                            .monospace(),
                                    );
                                });
                            });
                            if braun_slider(ui, &mut params.density, 0.1..=1.0) {
                                changed = true;
                            }

                            if wp.kind == WallpaperKind::Addon {
                                let addon_meta = self
                                    .state
                                    .addons
                                    .iter()
                                    .find(|a| a.manifest.addon.id == wp.source)
                                    .cloned();
                                if let Some(addon) = addon_meta {
                                    if let Some(pdef) = addon.manifest.params.first() {
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&pdef.label).size(12.0));
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                ui.label(
                                                    RichText::new(format!("{:.2}", params.custom))
                                                        .size(12.0)
                                                        .monospace(),
                                                );
                                            });
                                        });
                                        if braun_slider(ui, &mut params.custom, pdef.min..=pdef.max) {
                                            changed = true;
                                        }
                                    }

                                    if addon.manifest.permissions.supports_obj {
                                        ui.add_space(8.0);
                                        ui.label(RichText::new("3D Model (.obj)").size(12.0));
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if ui
                                                .button(RichText::new("Load .obj Model").size(12.0))
                                                .clicked()
                                            {
                                                if let Some(p) = rfd::FileDialog::new()
                                                    .set_title("Load Wavefront 3D Model (.obj)")
                                                    .add_filter("3D Model (Wavefront OBJ)", &["obj"])
                                                    .pick_file()
                                                {
                                                    params.asset_path =
                                                        p.to_string_lossy().to_string();
                                                    changed = true;
                                                }
                                            }
                                        });
                                        if !params.asset_path.is_empty() {
                                            let fname = std::path::Path::new(&params.asset_path)
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or(&params.asset_path);
                                            ui.label(
                                                RichText::new(fname)
                                                    .size(11.0)
                                                    .monospace()
                                                    .color(tokens::INK_MUTED),
                                            );
                                        }
                                    }
                                }
                            }

                            ui.add_space(10.0);
                            ui.label(RichText::new("Surface Palette").size(12.0));
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                for name in ["charcoal", "paper", "slate", "amber", "moss"] {
                                    let (bg, _, _, acc) = palette_colors(name);
                                    let selected = params.palette == name;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(48.0, 26.0),
                                        Sense::click(),
                                    );
                                    ui.painter().rect_filled(rect, 2.0, bg);
                                    let dot = Rect::from_min_max(
                                        Pos2::new(rect.right() - 12.0, rect.top() + 4.0),
                                        Pos2::new(rect.right() - 4.0, rect.bottom() - 4.0),
                                    );
                                    ui.painter().rect_filled(dot, 1.0, acc);
                                    ui.painter().rect_stroke(
                                        rect,
                                        2.0,
                                        Stroke::new(
                                            if selected { 2.0 } else { 1.0 },
                                            if selected {
                                                tokens::ACCENT
                                            } else {
                                                tokens::BORDER_STRONG
                                            },
                                        ),
                                        StrokeKind::Inside,
                                    );
                                    if resp.clicked() {
                                        params.palette = name.to_string();
                                        changed = true;
                                    }
                                }
                            });
                        } else {
                            ui.label(RichText::new("Scaling Fit").size(12.0));
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                for (mode, lbl) in [
                                    (FitMode::Cover, "Cover"),
                                    (FitMode::Contain, "Contain"),
                                    (FitMode::Fill, "Stretch"),
                                ] {
                                    let sel = params.fit == mode;
                                    if ui.selectable_label(sel, lbl).clicked() {
                                        params.fit = mode;
                                        changed = true;
                                    }
                                }
                            });
                        }

                        if changed {
                            self.push_live_params(&wp.id, params);
                        }
                    }

                    ui.add_space(18.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("ENGINE")
                                .size(11.0)
                                .strong()
                                .color(tokens::INK_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let api_badge = match self.state.settings.graphics_api {
                                GraphicsApi::OpenGl => "siftgl · OpenGL",
                                GraphicsApi::Dx11 => "siftx11 · DX11",
                                GraphicsApi::Dx12 => "siftx12 · DX12",
                                GraphicsApi::Vulkan => "siftvulkan · Vulkan",
                            };
                            ui.label(
                                RichText::new(api_badge)
                                    .size(11.0)
                                    .monospace()
                                    .color(tokens::INK_MUTED),
                            );
                        });
                    });
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Frame Rate Cap").size(12.0));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            for fps in [60u32, 30, 24] {
                                let sel = self.state.settings.target_fps == fps;
                                if ui
                                    .selectable_label(sel, RichText::new(format!("{fps}")).monospace())
                                    .clicked()
                                {
                                    self.state.settings.target_fps = fps;
                                    for (target, assign) in &self.state.assignments {
                                        if let Some(item) = self
                                            .state
                                            .library
                                            .iter()
                                            .find(|w| w.id == assign.wallpaper_id)
                                            .cloned()
                                        {
                                            let addon_spec = self.addon_spec_for(&item);
                                            if let Ok(eng) = self.engine.lock() {
                                                eng.update_params(
                                                    target,
                                                    item,
                                                    assign.params.clone(),
                                                    fps,
                                                    addon_spec,
                                                );
                                            }
                                        }
                                    }
                                    let _ = self.state.save();
                                }
                            }
                        });
                    });

                    ui.add_space(8.0);
                    if ui
                        .checkbox(
                            &mut self.state.settings.auto_pause_fullscreen,
                            "Auto-pause on fullscreen",
                        )
                        .changed()
                    {
                        self.auto_pause_enabled.store(
                            self.state.settings.auto_pause_fullscreen,
                            Ordering::SeqCst,
                        );
                        if !self.state.settings.auto_pause_fullscreen
                            && self.auto_paused.swap(false, Ordering::SeqCst)
                        {
                            if let Ok(eng) = self.engine.lock() {
                                eng.set_all_paused(self.global_paused.load(Ordering::SeqCst));
                            }
                        }
                        let _ = self.state.save();
                    }

                    if ui
                        .checkbox(
                            &mut self.state.settings.span_all_monitors,
                            "Span across all displays",
                        )
                        .changed()
                    {
                        let _ = self.state.save();
                    }

                    if ui
                        .checkbox(
                            &mut self.state.settings.minimize_to_tray,
                            "Minimize to system tray",
                        )
                        .changed()
                    {
                        let _ = self.state.save();
                    }

                    if ui
                        .checkbox(&mut self.autostart, "Start with Windows")
                        .changed()
                    {
                        if let Err(e) = win32::set_autostart_enabled(self.autostart) {
                            self.error_banner = Some(e);
                            self.autostart = win32::is_autostart_enabled();
                        }
                    }

                    // Addons section (OFF by default)
                    ui.add_space(16.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.label(
                        RichText::new("ADDONS")
                            .size(11.0)
                            .strong()
                            .color(tokens::INK_SECONDARY),
                    );
                    ui.add_space(6.0);

                    let mut want_addons = self.state.settings.addons_enabled;
                    if ui.checkbox(&mut want_addons, "Enable Addons").changed() {
                        if want_addons && !self.state.settings.addons_risk_accepted {
                            self.consent_checkbox = false;
                            self.show_addon_consent = true;
                        } else {
                            self.state.settings.addons_enabled = want_addons;
                            self.sync_addons_to_library();
                        }
                    }

                    if self.state.settings.addons_enabled {
                        ui.add_space(6.0);
                        if ui
                            .add_sized(
                                Vec2::new(ui.available_width(), 28.0),
                                egui::Button::new(RichText::new("Import .owpe").size(12.0)),
                            )
                            .clicked()
                        {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_title("Install .owpe Addon Package")
                                .add_filter("OWPE Addon Package", &["owpe"])
                                .pick_file()
                            {
                                match osavm::install_owpe_package(&path) {
                                    Ok(installed) => {
                                        self.state
                                            .addons
                                            .retain(|a| a.manifest.addon.id != installed.manifest.addon.id);
                                        self.state.addons.push(installed);
                                        self.error_banner = None;
                                        let _ = self.state.save();
                                    }
                                    Err(err) => self.error_banner = Some(err),
                                }
                            }
                        }

                        if self.state.addons.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("No .owpe packages installed.")
                                    .size(11.5)
                                    .color(tokens::INK_MUTED),
                            );
                        } else {
                            ui.add_space(6.0);
                            let mut toggle_changed = false;
                            let mut remove_idx: Option<usize> = None;

                            for (idx, addon) in self.state.addons.iter_mut().enumerate() {
                                Frame::new()
                                    .fill(tokens::BG_CANVAS)
                                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                                    .corner_radius(CornerRadius::same(2))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if ui
                                                .checkbox(
                                                    &mut addon.enabled,
                                                    RichText::new(&addon.manifest.addon.name)
                                                        .size(12.0)
                                                        .strong(),
                                                )
                                                .changed()
                                            {
                                                toggle_changed = true;
                                            }
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui
                                                    .small_button(
                                                        RichText::new("×")
                                                            .color(tokens::STATUS_ERROR),
                                                    )
                                                    .clicked()
                                                {
                                                    remove_idx = Some(idx);
                                                }
                                            });
                                        });
                                        let mut perms = Vec::new();
                                        if addon.manifest.permissions.native_dll {
                                            perms.push("native dll");
                                        }
                                        if addon.manifest.permissions.read_time {
                                            perms.push("time");
                                        }
                                        let perm_label = if perms.is_empty() {
                                            "sandbox".to_string()
                                        } else {
                                            perms.join(", ")
                                        };
                                        let perm_str = format!(
                                            "v{} · {}",
                                            addon.manifest.addon.version, perm_label
                                        );
                                        ui.label(
                                            RichText::new(perm_str)
                                                .size(10.5)
                                                .monospace()
                                                .color(tokens::INK_MUTED),
                                        );
                                    });
                                ui.add_space(4.0);
                            }

                            if let Some(idx) = remove_idx {
                                let removed = self.state.addons.remove(idx);
                                let _ = std::fs::remove_dir_all(&removed.root_dir);
                                toggle_changed = true;
                            }
                            if toggle_changed {
                                self.sync_addons_to_library();
                            }
                        }
                    }
                });
            });
    }

    fn render_main_stage(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(tokens::BG_CANVAS).inner_margin(Margin::same(22)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // Error banner
                    if let Some(err) = self.error_banner.clone() {
                        Frame::new()
                            .fill(tokens::STATUS_ERROR_BG)
                            .stroke(Stroke::new(1.0, tokens::STATUS_ERROR))
                            .corner_radius(CornerRadius::same(2))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(err).size(12.0).color(tokens::STATUS_ERROR));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.button("Dismiss").clicked() {
                                            self.error_banner = None;
                                        }
                                    });
                                });
                            });
                        ui.add_space(12.0);
                    }

                    // Display Stage
                    Frame::new()
                        .fill(tokens::BG_SURFACE)
                        .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("DISPLAY STAGE")
                                        .size(11.0)
                                        .strong()
                                        .color(tokens::INK_SECONDARY),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let vb = self.virtual_bounds;
                                    ui.label(
                                        RichText::new(format!(
                                            "{} display{} · {}×{}",
                                            self.monitors.len(),
                                            if self.monitors.len() == 1 { "" } else { "s" },
                                            vb.width,
                                            vb.height
                                        ))
                                        .size(11.0)
                                        .monospace()
                                        .color(tokens::INK_MUTED),
                                    );
                                });
                            });
                            ui.add_space(8.0);

                            ui.columns(2, |cols| {
                                // Left: proportional monitor diagram
                                let (diag_rect, _) = cols[0].allocate_exact_size(
                                    Vec2::new(cols[0].available_width(), 150.0),
                                    Sense::hover(),
                                );
                                cols[0].painter().rect_filled(diag_rect, 2.0, tokens::BG_CANVAS);
                                cols[0].painter().rect_stroke(
                                    diag_rect,
                                    2.0,
                                    Stroke::new(1.0, tokens::BORDER_HAIRLINE),
                                    StrokeKind::Inside,
                                );

                                let vb = self.virtual_bounds;
                                let pad = 12.0;
                                let scale = ((diag_rect.width() - pad * 2.0) / vb.width as f32)
                                    .min((diag_rect.height() - pad * 2.0) / vb.height as f32);
                                let ox = diag_rect.center().x - (vb.width as f32 * scale) * 0.5;
                                let oy = diag_rect.center().y - (vb.height as f32 * scale) * 0.5;
                                let span = self.state.settings.span_all_monitors;

                                let mut clicked_mon = None;
                                for m in &self.monitors {
                                    let min_p = Pos2::new(
                                        ox + (m.x - vb.x) as f32 * scale,
                                        oy + (m.y - vb.y) as f32 * scale,
                                    );
                                    let size = Vec2::new(
                                        (m.width as f32 * scale - 4.0).max(64.0),
                                        (m.height as f32 * scale - 4.0).max(48.0),
                                    );
                                    let m_rect = Rect::from_min_size(min_p, size);
                                    let resp = cols[0].interact(
                                        m_rect,
                                        egui::Id::new(&m.id),
                                        Sense::click(),
                                    );
                                    if resp.clicked() {
                                        clicked_mon = Some(m.id.clone());
                                    }

                                    let selected = span || self.selected_monitor_id == m.id;
                                    let assign_key = if span { "span" } else { m.id.as_str() };
                                    let assigned_title = self
                                        .state
                                        .assignments
                                        .get(assign_key)
                                        .and_then(|a| {
                                            self.state
                                                .library
                                                .iter()
                                                .find(|w| w.id == a.wallpaper_id)
                                        })
                                        .map(|w| w.title.as_str());

                                    cols[0].painter().rect_filled(m_rect, 2.0, tokens::BG_SURFACE);
                                    cols[0].painter().rect_stroke(
                                        m_rect,
                                        2.0,
                                        Stroke::new(
                                            if selected { 2.0 } else { 1.0 },
                                            if selected {
                                                tokens::ACCENT
                                            } else {
                                                tokens::BORDER_STRONG
                                            },
                                        ),
                                        StrokeKind::Inside,
                                    );

                                    cols[0].painter().text(
                                        Pos2::new(m_rect.left() + 8.0, m_rect.top() + 8.0),
                                        Align2::LEFT_TOP,
                                        format!("{} · {}", m.index, m.name),
                                        FontId::proportional(11.0),
                                        tokens::INK_PRIMARY,
                                    );
                                    cols[0].painter().text(
                                        Pos2::new(m_rect.left() + 8.0, m_rect.top() + 24.0),
                                        Align2::LEFT_TOP,
                                        format!("{}×{}", m.width, m.height),
                                        FontId::monospace(10.5),
                                        tokens::INK_MUTED,
                                    );
                                    cols[0].painter().text(
                                        Pos2::new(m_rect.left() + 8.0, m_rect.bottom() - 8.0),
                                        Align2::LEFT_BOTTOM,
                                        assigned_title.unwrap_or("Windows Default"),
                                        FontId::proportional(11.0),
                                        if assigned_title.is_some() {
                                            tokens::STATUS_ACTIVE
                                        } else {
                                            tokens::INK_MUTED
                                        },
                                    );
                                }
                                if let Some(id) = clicked_mon {
                                    self.selected_monitor_id = id;
                                }

                                // Right: live animated preview box
                                let (prev_rect, _) = cols[1].allocate_exact_size(
                                    Vec2::new(cols[1].available_width(), 150.0),
                                    Sense::hover(),
                                );
                                if let Some(wp) = self.selected_wallpaper().cloned() {
                                    self.draw_schematic_preview(
                                        cols[1].painter(),
                                        prev_rect,
                                        &wp,
                                        self.preview_time,
                                    );
                                    let cap = Rect::from_min_max(
                                        Pos2::new(prev_rect.left(), prev_rect.bottom() - 26.0),
                                        prev_rect.max,
                                    );
                                    cols[1]
                                        .painter()
                                        .rect_filled(cap, 0.0, Color32::from_black_alpha(200));
                                    cols[1].painter().text(
                                        Pos2::new(cap.left() + 10.0, cap.center().y),
                                        Align2::LEFT_CENTER,
                                        &wp.title,
                                        FontId::proportional(11.5),
                                        tokens::BG_SURFACE,
                                    );
                                } else {
                                    cols[1].painter().rect_filled(prev_rect, 2.0, tokens::BG_STAGE);
                                }
                                cols[1].painter().rect_stroke(
                                    prev_rect,
                                    2.0,
                                    Stroke::new(1.0, tokens::BORDER_STRONG),
                                    StrokeKind::Inside,
                                );
                            });
                        });

                    ui.add_space(20.0);

                    // Catalog Header & Filters
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("WALLPAPER INDEX")
                                .size(11.0)
                                .strong()
                                .color(tokens::INK_SECONDARY),
                        );
                        ui.add_space(12.0);
                        for (fk, lbl) in [
                            (FilterKind::All, "All"),
                            (FilterKind::Shader, "DX12 Shader"),
                            (FilterKind::Video, "Video"),
                            (FilterKind::Image, "Image"),
                            (FilterKind::Addon, "Addons"),
                        ] {
                            if ui.selectable_label(self.filter == fk, lbl).clicked() {
                                self.filter = fk;
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .hint_text("Filter by title or tag...")
                                    .desired_width(180.0),
                            );
                        });
                    });
                    ui.add_space(10.0);

                    let q = self.search_query.trim().to_lowercase();
                    let filtered: Vec<WallpaperItem> = self
                        .state
                        .library
                        .iter()
                        .filter(|w| match self.filter {
                            FilterKind::All => true,
                            FilterKind::Shader => w.kind == WallpaperKind::Shader,
                            FilterKind::Video => w.kind == WallpaperKind::Video,
                            FilterKind::Image => w.kind == WallpaperKind::Image,
                            FilterKind::Addon => w.kind == WallpaperKind::Addon,
                        })
                        .filter(|w| {
                            q.is_empty()
                                || w.title.to_lowercase().contains(&q)
                                || w.subtitle.to_lowercase().contains(&q)
                                || w.tags.iter().any(|t| t.to_lowercase().contains(&q))
                        })
                        .cloned()
                        .collect();

                    if filtered.is_empty() {
                        Frame::new()
                            .fill(tokens::BG_SURFACE)
                            .stroke(Stroke::new(1.0, tokens::BORDER_STRONG))
                            .inner_margin(Margin::same(28))
                            .show(ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.label("No wallpapers match the current filter.");
                                    ui.add_space(8.0);
                                    if ui.button("Reset Filter").clicked() {
                                        self.filter = FilterKind::All;
                                        self.search_query.clear();
                                    }
                                });
                            });
                    } else {
                        let card_w = 220.0;
                        let cols = ((ui.available_width() / (card_w + 10.0)).floor() as usize).max(1);
                        let mut double_clicked = false;

                        egui::Grid::new("catalog_grid")
                            .num_columns(cols)
                            .spacing(Vec2::new(10.0, 10.0))
                            .show(ui, |ui| {
                                for (idx, wp) in filtered.iter().enumerate() {
                                    let is_selected = wp.id == self.selected_wallpaper_id;

                                    let (card_rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(card_w, 152.0),
                                        Sense::click(),
                                    );
                                    if resp.clicked() {
                                        self.selected_wallpaper_id = wp.id.clone();
                                    }
                                    if resp.double_clicked() {
                                        self.selected_wallpaper_id = wp.id.clone();
                                        double_clicked = true;
                                    }

                                    let p = ui.painter();
                                    p.rect_filled(card_rect, 2.0, tokens::BG_SURFACE);

                                    let thumb_rect = Rect::from_min_size(
                                        card_rect.min,
                                        Vec2::new(card_w, 96.0),
                                    );
                                    self.draw_schematic_preview(p, thumb_rect, wp, 1.2);

                                    p.text(
                                        Pos2::new(card_rect.left() + 10.0, thumb_rect.bottom() + 10.0),
                                        Align2::LEFT_TOP,
                                        &wp.title,
                                        FontId::proportional(13.0),
                                        tokens::INK_PRIMARY,
                                    );
                                    p.text(
                                        Pos2::new(card_rect.left() + 10.0, thumb_rect.bottom() + 30.0),
                                        Align2::LEFT_TOP,
                                        &wp.resolution,
                                        FontId::monospace(10.5),
                                        tokens::INK_MUTED,
                                    );

                                    p.rect_stroke(
                                        card_rect,
                                        2.0,
                                        Stroke::new(
                                            if is_selected { 2.0 } else { 1.0 },
                                            if is_selected {
                                                tokens::ACCENT
                                            } else if resp.hovered() {
                                                tokens::INK_PRIMARY
                                            } else {
                                                tokens::BORDER_HAIRLINE
                                            },
                                        ),
                                        StrokeKind::Inside,
                                    );

                                    if (idx + 1) % cols == 0 {
                                        ui.end_row();
                                    }
                                }
                            });

                        if double_clicked {
                            self.apply_selected();
                        }
                    }
                });
            });
    }
}

impl eframe::App for OwpeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Intercept OS close (e.g. Alt+F4 / taskbar close) to support minimize-to-tray
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_close.load(Ordering::SeqCst)
            && self.state.settings.minimize_to_tray
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.studio_visible.store(false, Ordering::SeqCst);
            win32::set_studio_window_visible(false);
        }

        // Process tray UI sync events
        while let Ok(act) = self.tray_rx.try_recv() {
            match act {
                TrayAction::Show => {
                    self.studio_visible.store(true, Ordering::SeqCst);
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayAction::TogglePause => {}
                TrayAction::StopAll => {
                    self.state.assignments.clear();
                    self.global_paused.store(false, Ordering::SeqCst);
                    self.auto_paused.store(false, Ordering::SeqCst);
                    let _ = self.state.save();
                }
            }
        }

        // When hidden in system tray, skip UI rendering and DO NOT schedule repaints (0% UI CPU!)
        if !self.studio_visible.load(Ordering::SeqCst) {
            return;
        }

        let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
        self.last_frame = Instant::now();
        self.preview_time += dt;

        self.render_title_bar(ctx);
        self.render_inspector(ctx);
        self.render_main_stage(ctx);

        // Settings Modal
        if self.show_settings {
            let mut open = self.show_settings;
            egui::Window::new("Settings")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(400.0, 290.0))
                .frame(
                    Frame::new()
                        .fill(tokens::BG_SURFACE)
                        .stroke(Stroke::new(1.5, tokens::INK_PRIMARY))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::same(20)),
                )
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new("GRAPHICS API")
                            .size(11.0)
                            .strong()
                            .color(tokens::INK_SECONDARY),
                    );
                    ui.add_space(8.0);

                    for api in [
                        GraphicsApi::OpenGl,
                        GraphicsApi::Dx11,
                        GraphicsApi::Dx12,
                        GraphicsApi::Vulkan,
                    ] {
                        let selected = self.state.settings.graphics_api == api;
                        let resp = ui.radio(selected, RichText::new(api.label()).size(13.0));
                        if resp.clicked() && !selected {
                            self.state.settings.graphics_api = api;
                            let _ = self.state.save();
                            // Live-switch all active wallpaper workers to the new Graphics API
                            let active_assigns: Vec<(String, MonitorAssignment)> = self
                                .state
                                .assignments
                                .iter()
                                .map(|(k, v)| (k.clone(), v.clone()))
                                .collect();
                            let paused = self.global_paused.load(Ordering::SeqCst)
                                || self.auto_paused.load(Ordering::SeqCst);
                            for (target, assign) in active_assigns {
                                if let Some(item) = self
                                    .state
                                    .library
                                    .iter()
                                    .find(|w| w.id == assign.wallpaper_id)
                                    .cloned()
                                {
                                    if let Some(rect) = resolve_target_rect(
                                        &target,
                                        &self.monitors,
                                        self.virtual_bounds,
                                    ) {
                                        let addon_spec = self.addon_spec_for(&item);
                                        if let Ok(mut eng) = self.engine.lock() {
                                            if let Err(err) = eng.apply(
                                                &target,
                                                rect,
                                                item,
                                                assign.params,
                                                paused,
                                                self.state.settings.target_fps,
                                                addon_spec,
                                                api,
                                            ) {
                                                self.error_banner = Some(err);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        ui.add_space(3.0);
                    }

                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);
                    if ui
                        .checkbox(
                            &mut self.state.settings.audio_reactive,
                            RichText::new("Audio Reactive (System Audio Loopback)").size(12.5),
                        )
                        .changed()
                    {
                        audio::set_enabled(self.state.settings.audio_reactive);
                        let _ = self.state.save();
                    }

                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Close")
                                            .size(12.0)
                                            .strong()
                                            .color(tokens::ACCENT_INK),
                                    )
                                    .fill(tokens::ACCENT),
                                )
                                .clicked()
                            {
                                self.show_settings = false;
                            }
                        });
                    });
                });
            if !open {
                self.show_settings = false;
            }
        }

        if self.show_workshop {
            let mut open = true;
            egui::Window::new("Wallpaper Alive · Steam Workshop")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(540.0)
                .default_height(460.0)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .frame(
                    Frame::new()
                        .fill(tokens::BG_SURFACE)
                        .stroke(Stroke::new(1.0, tokens::BORDER_STRONG))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::same(18)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("STEAM WORKSHOP (APPID 2003310)")
                                .size(10.5)
                                .monospace()
                                .color(tokens::INK_MUTED),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(RichText::new("Browse Folder...").size(11.5)).clicked() {
                                if let Some(dir) = rfd::FileDialog::new()
                                    .set_title("Select Steam Workshop Folder (e.g. 2003310)")
                                    .pick_folder()
                                {
                                    self.workshop_items = workshop::scan_workshop_folder(&dir);
                                    self.workshop_folders = vec![dir];
                                }
                            }
                            if ui.button(RichText::new("Rescan").size(11.5)).clicked() {
                                let (folders, items) = workshop::scan_all_wallpaper_alive();
                                self.workshop_folders = folders;
                                self.workshop_items = items;
                            }
                        });
                    });

                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.workshop_search)
                            .hint_text("Search workshop wallpapers...")
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(8.0);

                    if self.workshop_items.is_empty() {
                        Frame::new()
                            .fill(tokens::BG_CANVAS)
                            .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                            .inner_margin(Margin::same(16))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.label(
                                    RichText::new("No Wallpaper Alive workshop items found.")
                                        .size(12.5)
                                        .strong()
                                        .color(tokens::INK_PRIMARY),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "Subscribe to wallpapers in Wallpaper Alive on Steam, or click Browse Folder to select a workshop folder manually.",
                                    )
                                    .size(11.5)
                                    .color(tokens::INK_SECONDARY),
                                );
                            });
                    } else {
                        let q = self.workshop_search.trim().to_lowercase();
                        let mut import_req: Option<(workshop::WorkshopItem, bool)> = None;

                        egui::ScrollArea::vertical()
                            .max_height(310.0)
                            .show(ui, |ui| {
                                for wi in &self.workshop_items {
                                    if !q.is_empty() && !wi.title.to_lowercase().contains(&q) {
                                        continue;
                                    }
                                    Frame::new()
                                        .fill(tokens::BG_CANVAS)
                                        .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                                        .inner_margin(Margin::symmetric(10, 8))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.vertical(|ui| {
                                                    ui.label(
                                                        RichText::new(&wi.title)
                                                            .size(12.5)
                                                            .strong()
                                                            .color(tokens::INK_PRIMARY),
                                                    );
                                                    let kind_txt = match wi.kind {
                                                        WallpaperKind::Video => "VIDEO",
                                                        WallpaperKind::Image => "IMAGE",
                                                        _ => "MEDIA",
                                                    };
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{kind_txt} · {} · #{}",
                                                            wi.size_label, wi.workshop_id
                                                        ))
                                                        .size(10.5)
                                                        .monospace()
                                                        .color(tokens::INK_MUTED),
                                                    );
                                                });
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    RichText::new("Apply")
                                                                        .size(11.5)
                                                                        .strong()
                                                                        .color(tokens::ACCENT_INK),
                                                                )
                                                                .fill(tokens::ACCENT),
                                                            )
                                                            .clicked()
                                                        {
                                                            import_req = Some((wi.clone(), true));
                                                        }
                                                        if ui
                                                            .button(RichText::new("Import").size(11.5))
                                                            .clicked()
                                                        {
                                                            import_req = Some((wi.clone(), false));
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(4.0);
                                }
                            });

                        if let Some((wi, apply_now)) = import_req {
                            match self.state.import_local_file(&wi.media_path) {
                                Ok(mut item) => {
                                    item.title = wi.title.clone();
                                    item.subtitle = format!("Wallpaper Alive #{}", wi.workshop_id);
                                    if let Some(existing) =
                                        self.state.library.iter_mut().find(|w| w.id == item.id)
                                    {
                                        existing.title = item.title.clone();
                                        existing.subtitle = item.subtitle.clone();
                                    }
                                    let _ = self.state.save();
                                    self.selected_wallpaper_id = item.id;
                                    self.error_banner = None;
                                    if apply_now {
                                        self.apply_selected();
                                    }
                                    self.show_workshop = false;
                                }
                                Err(e) => self.error_banner = Some(e),
                            }
                        }
                    }

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Close").clicked() {
                                self.show_workshop = false;
                            }
                        });
                    });
                });
            if !open {
                self.show_workshop = false;
            }
        }

        // Explicit Risk Consent Modal before enabling Addons
        if self.show_addon_consent {
            egui::Window::new("Enable Addons")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(410.0, 200.0))
                .frame(
                    Frame::new()
                        .fill(tokens::BG_SURFACE)
                        .stroke(Stroke::new(1.5, tokens::INK_PRIMARY))
                        .corner_radius(CornerRadius::same(3))
                        .inner_margin(Margin::same(20)),
                )
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new("Third-Party .owpe Risk Notice")
                            .size(15.0)
                            .strong()
                            .color(tokens::INK_PRIMARY),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "Addons are disabled by default. Scripts run in an isolated sandbox \
                             with no file, network, or process access, but third-party .owpe \
                             packages still execute untrusted code and shaders.",
                        )
                        .size(12.0)
                        .color(tokens::INK_SECONDARY),
                    );
                    ui.add_space(10.0);
                    ui.checkbox(
                        &mut self.consent_checkbox,
                        "I understand and accept all security and malware risks.",
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            self.show_addon_consent = false;
                            self.consent_checkbox = false;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let confirm_btn = egui::Button::new(
                                RichText::new("Accept & Enable")
                                    .size(12.0)
                                    .strong()
                                    .color(tokens::ACCENT_INK),
                            )
                            .fill(tokens::ACCENT);
                            if ui
                                .add_enabled(self.consent_checkbox, confirm_btn)
                                .clicked()
                            {
                                self.state.settings.addons_risk_accepted = true;
                                self.state.settings.addons_enabled = true;
                                self.show_addon_consent = false;
                                self.sync_addons_to_library();
                            }
                        });
                    });
                });
        }

        // Gentle 12 FPS preview repaint only while Studio window is visible
        ctx.request_repaint_after(Duration::from_millis(80));
    }
}

fn main() -> eframe::Result<()> {
    let Some(_single_instance) = win32::acquire_single_instance() else {
        return Ok(());
    };

    let start_minimized = std::env::args().any(|a| a == "--minimized");

    let mut viewport = ViewportBuilder::default()
        .with_title("OWPE — Open Wallpaper Engine")
        .with_decorations(false)
        .with_inner_size([1160.0, 740.0])
        .with_min_inner_size([360.0, 520.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "OWPE",
        options,
        Box::new(move |cc| Ok(Box::new(OwpeApp::new(cc, start_minimized)))),
    )
}
