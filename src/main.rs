#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod player;
mod protocol;
mod ui;
mod win32;

use config::{AppState, MonitorAssignment, WallpaperItem, WallpaperParams};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Window, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use wry::{Rect, WebContext, WebViewBuilder};

#[derive(Debug)]
enum UserEvent {
    Ipc(String),
    TrayMenu(String),
    TrayRestore,
    CheckFullscreen,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum IpcCommand {
    Init,
    ApplyWallpaper {
        target: String,
        wallpaper_id: String,
        params: WallpaperParams,
    },
    UpdateParams {
        wallpaper_id: String,
        target: String,
        params: WallpaperParams,
    },
    ImportFile,
    ImportUrl {
        url: String,
        title: Option<String>,
    },
    RemoveWallpaper {
        wallpaper_id: String,
    },
    StopAll,
    TogglePauseAll,
    UpdateSettings {
        auto_pause_fullscreen: Option<bool>,
        minimize_to_tray: Option<bool>,
        target_fps: Option<u32>,
        span_all_monitors: Option<bool>,
    },
    SetAutostart {
        enabled: bool,
    },
    WindowDrag,
    WindowMinimize,
    WindowToggleMaximize,
    WindowClose,
}

#[derive(Debug, Serialize)]
struct UiSnapshot {
    state: AppState,
    monitors: Vec<win32::MonitorInfo>,
    virtual_bounds: win32::VirtualDesktopBounds,
    global_paused: bool,
    auto_paused: bool,
    autostart: bool,
}

struct WallpaperHost {
    _window: Window,
    webview: wry::WebView,
    hwnd: isize,
}

impl WallpaperHost {
    fn push_state(&self, item: &WallpaperItem, params: &WallpaperParams, paused: bool, fps: u32) {
        let payload = serde_json::json!({
            "kind": item.kind,
            "source": item.source,
            "paused": paused,
            "fps": fps,
            "params": params,
        });
        let js = format!("window.__OWPE_SET_STATE__ && window.__OWPE_SET_STATE__({payload});");
        let _ = self.webview.evaluate_script(&js);
    }

    fn set_paused(&self, paused: bool) {
        let js = format!("window.__OWPE_SET_PAUSED__ && window.__OWPE_SET_PAUSED__({paused});");
        let _ = self.webview.evaluate_script(&js);
    }
}

impl Drop for WallpaperHost {
    fn drop(&mut self) {
        win32::detach_window_from_desktop(self.hwnd);
    }
}

fn build_tray_icon() -> Icon {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) * 4;
            let border = x < 2 || y < 2 || x >= size - 2 || y >= size - 2;
            let accent = x >= 18 && x <= 26 && y >= 5 && y <= 13;
            let inner_frame = (x == 7 || x == 24) && y >= 15 && y <= 25
                || (y == 15 || y == 25) && x >= 7 && x <= 24;
            let (r, g, b, a) = if accent {
                (0xD9, 0x43, 0x26, 0xFF) // Signal Vermilion
            } else if border {
                (0x3A, 0x38, 0x34, 0xFF)
            } else if inner_frame {
                (0xF4, 0xF2, 0xED, 0xFF)
            } else {
                (0x18, 0x18, 0x16, 0xFF) // Carbon ink
            };
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = a;
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).expect("valid 32x32 icon")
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

fn create_wallpaper_host(
    event_loop: &EventLoopWindowTarget<UserEvent>,
    web_context: &mut WebContext,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    item: &WallpaperItem,
    params: &WallpaperParams,
    paused: bool,
    fps: u32,
) -> Result<WallpaperHost, String> {
    let w_u32 = width.max(1) as u32;
    let h_u32 = height.max(1) as u32;

    let window = WindowBuilder::new()
        .with_title("OWPE Desktop Layer")
        .with_decorations(false)
        .with_resizable(false)
        .with_visible(false)
        .with_skip_taskbar(true)
        .with_inner_size(PhysicalSize::new(w_u32, h_u32))
        .with_position(PhysicalPosition::new(x, y))
        .build(event_loop)
        .map_err(|e| format!("Failed to create wallpaper window: {e}"))?;

    let initial_payload = serde_json::json!({
        "kind": item.kind,
        "source": item.source,
        "paused": paused,
        "fps": fps,
        "params": params,
    });
    let init_script = format!(
        "window.addEventListener('DOMContentLoaded', () => {{ \
            if (window.__OWPE_SET_STATE__) window.__OWPE_SET_STATE__({initial_payload}); \
        }});"
    );

    // IMPORTANT: Build WebView2 BEFORE reparenting HWND into explorer.exe's WorkerW,
    // otherwise CreateCoreWebView2Controller fails with E_INVALIDARG (0x80070057).
    let webview = WebViewBuilder::with_web_context(web_context)
        .with_custom_protocol("owpe".into(), |_id, req| {
            protocol::handle_owpe_protocol(req)
        })
        .with_initialization_script(&init_script)
        .with_url("owpe://localhost/player")
        .with_autoplay(true)
        .build(&window)
        .map_err(|e| format!("Failed to create wallpaper WebView2: {e}"))?;

    let hwnd = window.hwnd();
    win32::attach_window_to_desktop(hwnd, x, y, width, height)?;

    let _ = webview.set_bounds(Rect {
        position: PhysicalPosition::new(0, 0).into(),
        size: PhysicalSize::new(w_u32, h_u32).into(),
    });

    Ok(WallpaperHost {
        _window: window,
        webview,
        hwnd,
    })
}

fn push_ui_sync(
    studio_webview: &wry::WebView,
    state: &AppState,
    monitors: &[win32::MonitorInfo],
    vb: win32::VirtualDesktopBounds,
    global_paused: bool,
    auto_paused: bool,
) {
    let snapshot = UiSnapshot {
        state: state.clone(),
        monitors: monitors.to_vec(),
        virtual_bounds: vb,
        global_paused,
        auto_paused,
        autostart: win32::is_autostart_enabled(),
    };
    if let Ok(json) = serde_json::to_string(&snapshot) {
        let js = format!("window.__OWPE_SYNC__ && window.__OWPE_SYNC__({json});");
        let _ = studio_webview.evaluate_script(&js);
    }
}

fn push_ui_error(studio_webview: &wry::WebView, msg: &str) {
    if let Ok(json) = serde_json::to_string(msg) {
        let js = format!("window.__OWPE_ERROR__ && window.__OWPE_ERROR__({json});");
        let _ = studio_webview.evaluate_script(&js);
    }
}

fn main() {
    let start_minimized = std::env::args().any(|a| a == "--minimized");

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // System tray setup
    let tray_menu = Menu::new();
    let item_show = MenuItem::with_id("show", "Open OWPE Studio", true, None);
    let item_pause = MenuItem::with_id("pause", "Pause / Resume Wallpapers", true, None);
    let item_stop = MenuItem::with_id("stop", "Stop Desktop Wallpaper", true, None);
    let item_quit = MenuItem::with_id("quit", "Quit OWPE", true, None);
    let _ = tray_menu.append_items(&[&item_show, &item_pause, &item_stop, &item_quit]);

    let _tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("OWPE — Open Wallpaper Engine")
        .with_icon(build_tray_icon())
        .build()
        .ok();

    // Forward tray events into tao event loop
    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
        let _ = menu_proxy.send_event(UserEvent::TrayMenu(ev.id.0));
    }));

    let tray_proxy = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = ev
        {
            let _ = tray_proxy.send_event(UserEvent::TrayRestore);
        }
    }));

    // Periodic fullscreen detector thread (every 1.5s)
    let fs_proxy = proxy.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1500));
        if fs_proxy.send_event(UserEvent::CheckFullscreen).is_err() {
            break;
        }
    });

    // Main Studio Window (frameless for custom title bar)
    let studio_window = WindowBuilder::new()
        .with_title("OWPE — Open Wallpaper Engine")
        .with_decorations(false)
        .with_inner_size(LogicalSize::new(1180.0, 760.0))
        .with_min_inner_size(LogicalSize::new(360.0, 520.0))
        .with_visible(!start_minimized)
        .build(&event_loop)
        .expect("Failed to create OWPE Studio window");

    let studio_hwnd = studio_window.hwnd();
    let ipc_proxy = proxy.clone();

    let webview_data_dir = dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("OWPE")
        .join("WebView2");
    let mut web_context = WebContext::new(Some(webview_data_dir));

    let studio_webview = WebViewBuilder::with_web_context(&mut web_context)
        .with_custom_protocol("owpe".into(), |_id, req| {
            protocol::handle_owpe_protocol(req)
        })
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .with_url("owpe://localhost/studio")
        .with_autoplay(true)
        .build(&studio_window)
        .expect("Failed to create OWPE Studio WebView2");

    let mut state = AppState::load();
    let mut monitors = win32::enumerate_monitors();
    let mut virtual_bounds = win32::get_virtual_desktop_bounds();
    let mut hosts: HashMap<String, WallpaperHost> = HashMap::new();
    let mut global_paused = false;
    let mut auto_paused = false;

    // Restore saved wallpaper assignments on launch
    let initial_assignments = state.assignments.clone();
    for (target, assign) in initial_assignments {
        if let Some(item) = state.library.iter().find(|w| w.id == assign.wallpaper_id) {
            if let Some((x, y, w, h)) = resolve_target_rect(&target, &monitors, virtual_bounds) {
                if let Ok(host) = create_wallpaper_host(
                    &event_loop,
                    &mut web_context,
                    x,
                    y,
                    w,
                    h,
                    item,
                    &assign.params,
                    assign.paused,
                    state.settings.target_fps,
                ) {
                    hosts.insert(target, host);
                }
            }
        }
    }

    event_loop.run(move |event, event_loop_target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } if window_id == studio_window.id() => {
                if state.settings.minimize_to_tray && !hosts.is_empty() {
                    studio_window.set_visible(false);
                } else {
                    hosts.clear();
                    win32::refresh_desktop_wallpaper();
                    *control_flow = ControlFlow::Exit;
                }
            }

            Event::UserEvent(UserEvent::TrayRestore) => {
                studio_window.set_visible(true);
                studio_window.set_minimized(false);
                studio_window.set_focus();
            }

            Event::UserEvent(UserEvent::TrayMenu(id)) => match id.as_str() {
                "show" => {
                    studio_window.set_visible(true);
                    studio_window.set_minimized(false);
                    studio_window.set_focus();
                }
                "pause" => {
                    global_paused = !global_paused;
                    let effective = global_paused || auto_paused;
                    for host in hosts.values() {
                        host.set_paused(effective);
                    }
                    push_ui_sync(
                        &studio_webview,
                        &state,
                        &monitors,
                        virtual_bounds,
                        global_paused,
                        auto_paused,
                    );
                }
                "stop" => {
                    hosts.clear();
                    state.assignments.clear();
                    let _ = state.save();
                    win32::refresh_desktop_wallpaper();
                    push_ui_sync(
                        &studio_webview,
                        &state,
                        &monitors,
                        virtual_bounds,
                        global_paused,
                        auto_paused,
                    );
                }
                "quit" => {
                    hosts.clear();
                    win32::refresh_desktop_wallpaper();
                    *control_flow = ControlFlow::Exit;
                }
                _ => {}
            },

            Event::UserEvent(UserEvent::CheckFullscreen) => {
                if !hosts.is_empty() && state.settings.auto_pause_fullscreen {
                    let fs_active = win32::is_fullscreen_app_active(Some(studio_hwnd));
                    if fs_active != auto_paused {
                        auto_paused = fs_active;
                        let effective = global_paused || auto_paused;
                        for host in hosts.values() {
                            host.set_paused(effective);
                        }
                        push_ui_sync(
                            &studio_webview,
                            &state,
                            &monitors,
                            virtual_bounds,
                            global_paused,
                            auto_paused,
                        );
                    }
                } else if auto_paused {
                    auto_paused = false;
                    for host in hosts.values() {
                        host.set_paused(global_paused);
                    }
                }
            }

            Event::UserEvent(UserEvent::Ipc(raw)) => {
                let cmd: IpcCommand = match serde_json::from_str(&raw) {
                    Ok(c) => c,
                    Err(e) => {
                        push_ui_error(&studio_webview, &format!("Invalid IPC command: {e}"));
                        return;
                    }
                };

                match cmd {
                    IpcCommand::Init => {
                        monitors = win32::enumerate_monitors();
                        virtual_bounds = win32::get_virtual_desktop_bounds();
                        push_ui_sync(
                            &studio_webview,
                            &state,
                            &monitors,
                            virtual_bounds,
                            global_paused,
                            auto_paused,
                        );
                    }

                    IpcCommand::ApplyWallpaper {
                        target,
                        wallpaper_id,
                        params,
                    } => {
                        monitors = win32::enumerate_monitors();
                        virtual_bounds = win32::get_virtual_desktop_bounds();

                        let Some(item) = state.library.iter().find(|w| w.id == wallpaper_id).cloned()
                        else {
                            push_ui_error(&studio_webview, "Selected wallpaper was not found.");
                            return;
                        };

                        // If switching between span and per-monitor, clear conflicting hosts
                        if target == "span" {
                            hosts.retain(|k, _| k == "span");
                            state.assignments.retain(|k, _| k == "span");
                        } else {
                            hosts.remove("span");
                            state.assignments.remove("span");
                        }

                        let effective_paused = global_paused || auto_paused;

                        if let Some(existing) = hosts.get(&target) {
                            existing.push_state(&item, &params, effective_paused, state.settings.target_fps);
                        } else if let Some((x, y, w, h)) =
                            resolve_target_rect(&target, &monitors, virtual_bounds)
                        {
                            match create_wallpaper_host(
                                event_loop_target,
                                &mut web_context,
                                x,
                                y,
                                w,
                                h,
                                &item,
                                &params,
                                effective_paused,
                                state.settings.target_fps,
                            ) {
                                Ok(host) => {
                                    hosts.insert(target.clone(), host);
                                }
                                Err(err) => {
                                    push_ui_error(&studio_webview, &err);
                                    return;
                                }
                            }
                        }

                        state.assignments.insert(
                            target,
                            MonitorAssignment {
                                wallpaper_id: item.id.clone(),
                                paused: false,
                                params: params.clone(),
                            },
                        );
                        if let Some(lib_item) =
                            state.library.iter_mut().find(|w| w.id == item.id)
                        {
                            lib_item.params = params;
                        }
                        let _ = state.save();
                        push_ui_sync(
                            &studio_webview,
                            &state,
                            &monitors,
                            virtual_bounds,
                            global_paused,
                            auto_paused,
                        );
                    }

                    IpcCommand::UpdateParams {
                        wallpaper_id,
                        target,
                        params,
                    } => {
                        if let Some(lib_item) =
                            state.library.iter_mut().find(|w| w.id == wallpaper_id)
                        {
                            lib_item.params = params.clone();
                        }
                        if let Some(assign) = state.assignments.get_mut(&target) {
                            if assign.wallpaper_id == wallpaper_id {
                                assign.params = params.clone();
                                if let (Some(host), Some(item)) = (
                                    hosts.get(&target),
                                    state.library.iter().find(|w| w.id == wallpaper_id),
                                ) {
                                    host.push_state(
                                        item,
                                        &params,
                                        global_paused || auto_paused,
                                        state.settings.target_fps,
                                    );
                                }
                            }
                        }
                        let _ = state.save();
                    }

                    IpcCommand::ImportFile => {
                        let picked = rfd::FileDialog::new()
                            .set_title("Import Wallpaper Media")
                            .add_filter(
                                "Wallpapers (Video, Image, HTML)",
                                &[
                                    "mp4", "webm", "mov", "mkv", "m4v", "png", "jpg", "jpeg",
                                    "webp", "gif", "html", "htm",
                                ],
                            )
                            .pick_file();

                        if let Some(path) = picked {
                            match state.import_local_file(&path) {
                                Ok(_) => push_ui_sync(
                                    &studio_webview,
                                    &state,
                                    &monitors,
                                    virtual_bounds,
                                    global_paused,
                                    auto_paused,
                                ),
                                Err(err) => push_ui_error(&studio_webview, &err),
                            }
                        }
                    }

                    IpcCommand::ImportUrl { url, title } => {
                        match state.import_web_url(&url, title) {
                            Ok(_) => push_ui_sync(
                                &studio_webview,
                                &state,
                                &monitors,
                                virtual_bounds,
                                global_paused,
                                auto_paused,
                            ),
                            Err(err) => push_ui_error(&studio_webview, &err),
                        }
                    }

                    IpcCommand::RemoveWallpaper { wallpaper_id } => {
                        state
                            .library
                            .retain(|w| w.builtin || w.id != wallpaper_id);
                        let keys_to_stop: Vec<String> = state
                            .assignments
                            .iter()
                            .filter(|(_, a)| a.wallpaper_id == wallpaper_id)
                            .map(|(k, _)| k.clone())
                            .collect();
                        for k in keys_to_stop {
                            state.assignments.remove(&k);
                            hosts.remove(&k);
                        }
                        if hosts.is_empty() {
                            win32::refresh_desktop_wallpaper();
                        }
                        let _ = state.save();
                        push_ui_sync(
                            &studio_webview,
                            &state,
                            &monitors,
                            virtual_bounds,
                            global_paused,
                            auto_paused,
                        );
                    }

                    IpcCommand::StopAll => {
                        hosts.clear();
                        state.assignments.clear();
                        global_paused = false;
                        auto_paused = false;
                        let _ = state.save();
                        win32::refresh_desktop_wallpaper();
                        push_ui_sync(
                            &studio_webview,
                            &state,
                            &monitors,
                            virtual_bounds,
                            global_paused,
                            auto_paused,
                        );
                    }

                    IpcCommand::TogglePauseAll => {
                        global_paused = !global_paused;
                        let effective = global_paused || auto_paused;
                        for host in hosts.values() {
                            host.set_paused(effective);
                        }
                        push_ui_sync(
                            &studio_webview,
                            &state,
                            &monitors,
                            virtual_bounds,
                            global_paused,
                            auto_paused,
                        );
                    }

                    IpcCommand::UpdateSettings {
                        auto_pause_fullscreen,
                        minimize_to_tray,
                        target_fps,
                        span_all_monitors,
                    } => {
                        if let Some(v) = auto_pause_fullscreen {
                            state.settings.auto_pause_fullscreen = v;
                            if !v && auto_paused {
                                auto_paused = false;
                                for host in hosts.values() {
                                    host.set_paused(global_paused);
                                }
                            }
                        }
                        if let Some(v) = minimize_to_tray {
                            state.settings.minimize_to_tray = v;
                        }
                        if let Some(fps) = target_fps {
                            state.settings.target_fps = fps.clamp(15, 120);
                            for (target, assign) in &state.assignments {
                                if let (Some(host), Some(item)) = (
                                    hosts.get(target),
                                    state.library.iter().find(|w| w.id == assign.wallpaper_id),
                                ) {
                                    host.push_state(
                                        item,
                                        &assign.params,
                                        global_paused || auto_paused,
                                        state.settings.target_fps,
                                    );
                                }
                            }
                        }
                        if let Some(v) = span_all_monitors {
                            state.settings.span_all_monitors = v;
                        }
                        let _ = state.save();
                        push_ui_sync(
                            &studio_webview,
                            &state,
                            &monitors,
                            virtual_bounds,
                            global_paused,
                            auto_paused,
                        );
                    }

                    IpcCommand::SetAutostart { enabled } => {
                        if let Err(err) = win32::set_autostart_enabled(enabled) {
                            push_ui_error(&studio_webview, &err);
                        }
                        push_ui_sync(
                            &studio_webview,
                            &state,
                            &monitors,
                            virtual_bounds,
                            global_paused,
                            auto_paused,
                        );
                    }

                    IpcCommand::WindowDrag => {
                        let _ = studio_window.drag_window();
                    }

                    IpcCommand::WindowMinimize => {
                        studio_window.set_minimized(true);
                    }

                    IpcCommand::WindowToggleMaximize => {
                        studio_window.set_maximized(!studio_window.is_maximized());
                    }

                    IpcCommand::WindowClose => {
                        if state.settings.minimize_to_tray && !hosts.is_empty() {
                            studio_window.set_visible(false);
                        } else {
                            hosts.clear();
                            win32::refresh_desktop_wallpaper();
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                }
            }

            _ => {}
        }
    });
}
