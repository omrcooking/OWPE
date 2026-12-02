#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod install;

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Frame, Layout,
    Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2, ViewportBuilder, ViewportCommand,
};

use install::{has_embedded_payload, run_install, run_uninstall, InstallOptions, APP_VERSION};

const OWPE_ICON_PNG: &[u8] = include_bytes!("../../../assets/owpe.png");

mod tokens {
    use eframe::egui::Color32;

    pub const BG_CANVAS: Color32 = Color32::from_rgb(0xF4, 0xF2, 0xED);
    pub const BG_SURFACE: Color32 = Color32::from_rgb(0xFA, 0xF9, 0xF6);
    pub const BG_SUBTLE: Color32 = Color32::from_rgb(0xEA, 0xE6, 0xDD);
    pub const BG_SIDE: Color32 = Color32::from_rgb(0x18, 0x18, 0x16);

    pub const BORDER_HAIRLINE: Color32 = Color32::from_rgb(0xD6, 0xD1, 0xC6);
    pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xB8, 0xB2, 0xA4);

    pub const INK_PRIMARY: Color32 = Color32::from_rgb(0x18, 0x18, 0x16);
    pub const INK_SECONDARY: Color32 = Color32::from_rgb(0x4F, 0x4D, 0x47);
    pub const INK_MUTED: Color32 = Color32::from_rgb(0x7B, 0x78, 0x70);
    pub const INK_ON_DARK: Color32 = Color32::from_rgb(0xF4, 0xF2, 0xED);

    pub const ACCENT: Color32 = Color32::from_rgb(0xD9, 0x43, 0x26);
    pub const SUCCESS: Color32 = Color32::from_rgb(0x2D, 0x6A, 0x4F);
    pub const ERROR: Color32 = Color32::from_rgb(0xB9, 0x1C, 0x1C);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Options,
    Running,
    Done,
}

#[derive(Default)]
struct SharedProgress {
    fraction: f32,
    message: String,
    finished: bool,
    error: Option<String>,
}

struct SetupApp {
    uninstall_mode: bool,
    step: Step,
    opts: InstallOptions,
    dir_input: String,
    launch_after: bool,
    progress: Arc<Mutex<SharedProgress>>,
}

impl SetupApp {
    fn new(cc: &eframe::CreationContext<'_>, uninstall_mode: bool) -> Self {
        configure_fonts(&cc.egui_ctx);
        configure_theme(&cc.egui_ctx);

        let mut opts = InstallOptions::default();
        if uninstall_mode {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(p) = exe.parent() {
                    opts.install_dir = p.to_path_buf();
                }
            }
        }
        let dir_input = opts.install_dir.to_string_lossy().to_string();

        Self {
            uninstall_mode,
            step: Step::Options,
            opts,
            dir_input,
            launch_after: true,
            progress: Arc::new(Mutex::new(SharedProgress::default())),
        }
    }

    fn start_operation(&mut self) {
        self.opts.install_dir = PathBuf::from(self.dir_input.trim());
        self.step = Step::Running;
        let prog = Arc::clone(&self.progress);
        if let Ok(mut p) = prog.lock() {
            p.fraction = 0.02;
            p.message = if self.uninstall_mode {
                "Preparing uninstall...".into()
            } else {
                "Preparing installation...".into()
            };
            p.finished = false;
            p.error = None;
        }

        let opts = self.opts.clone();
        let uninstall = self.uninstall_mode;
        thread::spawn(move || {
            let res = if uninstall {
                run_uninstall(&opts.install_dir, |f, msg| {
                    if let Ok(mut p) = prog.lock() {
                        p.fraction = f;
                        p.message = msg.to_string();
                    }
                })
            } else {
                run_install(&opts, |f, msg| {
                    if let Ok(mut p) = prog.lock() {
                        p.fraction = f;
                        p.message = msg.to_string();
                    }
                })
            };

            if let Ok(mut p) = prog.lock() {
                match res {
                    Ok(()) => {
                        p.fraction = 1.0;
                        p.finished = true;
                    }
                    Err(e) => {
                        p.error = Some(e);
                        p.finished = true;
                    }
                }
            }
        });
    }
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.step == Step::Running {
            let done = self.progress.lock().map(|p| p.finished).unwrap_or(false);
            if done {
                self.step = Step::Done;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(32));
            }
        }

        // Full-width top custom title bar with proper drag region
        egui::TopBottomPanel::top("setup_titlebar")
            .exact_height(40.0)
            .frame(
                Frame::new()
                    .fill(tokens::BG_SURFACE)
                    .inner_margin(Margin::symmetric(14, 0))
                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect();
                let controls_w = 72.0;
                let drag_rect = Rect::from_min_max(
                    bar_rect.min,
                    Pos2::new((bar_rect.right() - controls_w).max(bar_rect.left()), bar_rect.bottom()),
                );
                let drag_resp = ui.interact(drag_rect, ui.id().with("titlebar_drag"), Sense::drag());
                if drag_resp.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }

                ui.horizontal_centered(|ui| {
                    let (dot, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                    ui.painter().rect_filled(dot, 1.0, tokens::ACCENT);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("OWPE SETUP")
                            .size(12.5)
                            .strong()
                            .color(tokens::INK_PRIMARY),
                    );
                    ui.label(
                        RichText::new(format!("v{APP_VERSION}"))
                            .family(FontFamily::Monospace)
                            .size(10.5)
                            .color(tokens::INK_MUTED),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if draw_window_btn(ui, true) {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                        ui.add_space(4.0);
                        if draw_window_btn(ui, false) {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                    });
                });
            });

        // Left dark architectural step rail (guaranteed width)
        egui::SidePanel::left("setup_rail")
            .default_width(184.0)
            .width_range(184.0..=184.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(tokens::BG_SIDE)
                    .inner_margin(Margin::same(20)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(144.0);
                ui.label(
                    RichText::new("INSTALLATION STEPS")
                        .family(FontFamily::Monospace)
                        .size(9.5)
                        .color(tokens::INK_MUTED),
                );
                ui.add_space(18.0);

                let labels = if self.uninstall_mode {
                    [("01", "Confirm"), ("02", "Removing"), ("03", "Complete")]
                } else {
                    [("01", "Configure"), ("02", "Installing"), ("03", "Complete")]
                };
                let active_idx = match self.step {
                    Step::Options => 0,
                    Step::Running => 1,
                    Step::Done => 2,
                };

                for (i, (num, title)) in labels.iter().enumerate() {
                    let is_curr = i == active_idx;
                    let is_done = i < active_idx;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(*num)
                                .family(FontFamily::Monospace)
                                .size(11.0)
                                .color(if is_curr {
                                    tokens::ACCENT
                                } else if is_done {
                                    tokens::INK_ON_DARK
                                } else {
                                    tokens::INK_MUTED
                                }),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(*title)
                                .size(12.5)
                                .strong()
                                .color(if is_curr || is_done {
                                    tokens::INK_ON_DARK
                                } else {
                                    tokens::INK_MUTED
                                }),
                        );
                    });
                    ui.add_space(12.0);
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    let mode_txt = if has_embedded_payload() {
                        "STANDALONE SETUP"
                    } else {
                        "LOCAL BUILD MODE"
                    };
                    ui.label(
                        RichText::new(mode_txt)
                            .family(FontFamily::Monospace)
                            .size(9.5)
                            .color(tokens::INK_MUTED),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("MIT · WINDOWS X64")
                            .family(FontFamily::Monospace)
                            .size(9.5)
                            .color(tokens::INK_MUTED),
                    );
                });
            });

        // Main right content stage
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(tokens::BG_CANVAS)
                    .inner_margin(Margin::same(24)),
            )
            .show(ctx, |ui| match self.step {
                Step::Options => self.render_options(ui),
                Step::Running => self.render_running(ui),
                Step::Done => self.render_done(ui, ctx),
            });
    }
}

impl SetupApp {
    fn render_options(&mut self, ui: &mut egui::Ui) {
        if self.uninstall_mode {
            ui.label(
                RichText::new("Uninstall OWPE")
                    .size(22.0)
                    .strong()
                    .color(tokens::INK_PRIMARY),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "This stops OWPE, removes shortcuts and registry entries, and deletes installed files.",
                )
                .size(12.0)
                .color(tokens::INK_SECONDARY),
            );
            ui.add_space(16.0);
            Frame::new()
                .fill(tokens::BG_SURFACE)
                .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new("INSTALL LOCATION")
                            .family(FontFamily::Monospace)
                            .size(10.0)
                            .color(tokens::INK_MUTED),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&self.dir_input)
                            .family(FontFamily::Monospace)
                            .size(11.5)
                            .color(tokens::INK_PRIMARY),
                    );
                });
        } else {
            ui.label(
                RichText::new("Install OWPE")
                    .size(22.0)
                    .strong()
                    .color(tokens::INK_PRIMARY),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Native DirectX 12 & Vulkan live wallpaper engine and 3D scene studio.",
                )
                .size(12.0)
                .color(tokens::INK_SECONDARY),
            );

            ui.add_space(18.0);
            ui.label(
                RichText::new("DESTINATION FOLDER")
                    .family(FontFamily::Monospace)
                    .size(10.0)
                    .color(tokens::INK_MUTED),
            );
            ui.add_space(6.0);

            let row_w = ui.available_width();
            let btn_w = 84.0;
            let gap = 8.0;
            let input_w = (row_w - btn_w - gap).max(160.0);

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_sized(
                    Vec2::new(input_w, 30.0),
                    egui::TextEdit::singleline(&mut self.dir_input)
                        .vertical_align(Align::Center)
                        .margin(Margin::symmetric(8, 6)),
                );
                if ui
                    .add_sized(
                        Vec2::new(btn_w, 30.0),
                        egui::Button::new(
                            RichText::new("Browse")
                                .size(12.0)
                                .color(tokens::INK_PRIMARY),
                        )
                        .fill(tokens::BG_SURFACE)
                        .stroke(Stroke::new(1.0, tokens::BORDER_STRONG))
                        .corner_radius(CornerRadius::same(2)),
                    )
                    .clicked()
                {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Choose OWPE Installation Folder")
                        .pick_folder()
                    {
                        self.dir_input = folder.to_string_lossy().to_string();
                    }
                }
            });

            ui.add_space(16.0);
            ui.label(
                RichText::new("COMPONENTS & SHORTCUTS")
                    .family(FontFamily::Monospace)
                    .size(10.0)
                    .color(tokens::INK_MUTED),
            );
            ui.add_space(6.0);

            Frame::new()
                .fill(tokens::BG_SURFACE)
                .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                .corner_radius(CornerRadius::same(2))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.checkbox(
                        &mut self.opts.install_studio,
                        RichText::new("Install OWPE Studio (3D Scene Editor)").size(12.5),
                    );
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.opts.desktop_shortcuts,
                        RichText::new("Create Desktop shortcuts").size(12.5),
                    );
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.opts.start_menu_shortcuts,
                        RichText::new("Create Start Menu entries").size(12.5),
                    );
                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut self.opts.start_with_windows,
                        RichText::new("Start OWPE automatically with Windows").size(12.5),
                    );
                });
        }

        ui.with_layout(Layout::bottom_up(Align::RIGHT), |ui| {
            let btn_label = if self.uninstall_mode {
                "Uninstall Now"
            } else {
                "Install OWPE"
            };
            if ui
                .add_sized(
                    Vec2::new(142.0, 34.0),
                    egui::Button::new(
                        RichText::new(btn_label)
                            .size(12.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(tokens::ACCENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(2)),
                )
                .clicked()
            {
                self.start_operation();
            }
        });
    }

    fn render_running(&self, ui: &mut egui::Ui) {
        let (frac, msg) = self
            .progress
            .lock()
            .map(|p| (p.fraction, p.message.clone()))
            .unwrap_or((0.0, String::new()));

        ui.label(
            RichText::new(if self.uninstall_mode {
                "Removing OWPE..."
            } else {
                "Installing OWPE..."
            })
            .size(22.0)
            .strong()
            .color(tokens::INK_PRIMARY),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new(&msg)
                .family(FontFamily::Monospace)
                .size(11.5)
                .color(tokens::INK_SECONDARY),
        );

        ui.add_space(24.0);
        let (bar_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 10.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(bar_rect, 1.0, tokens::BG_SUBTLE);
        let fill_w = bar_rect.width() * frac.clamp(0.0, 1.0);
        p.rect_filled(
            Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height())),
            1.0,
            tokens::ACCENT,
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new(format!("{:.0}%", frac.clamp(0.0, 1.0) * 100.0))
                .family(FontFamily::Monospace)
                .size(11.0)
                .color(tokens::INK_MUTED),
        );
    }

    fn render_done(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let err = self.progress.lock().ok().and_then(|p| p.error.clone());

        if let Some(e) = err {
            ui.label(
                RichText::new("Operation Failed")
                    .size(22.0)
                    .strong()
                    .color(tokens::ERROR),
            );
            ui.add_space(8.0);
            Frame::new()
                .fill(tokens::BG_SURFACE)
                .stroke(Stroke::new(1.0, tokens::ERROR))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(e).size(12.0).color(tokens::ERROR));
                });
        } else {
            ui.label(
                RichText::new(if self.uninstall_mode {
                    "OWPE Uninstalled"
                } else {
                    "OWPE Installed"
                })
                .size(22.0)
                .strong()
                .color(tokens::SUCCESS),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(if self.uninstall_mode {
                    "All binaries, shortcuts, and registry entries have been removed."
                } else {
                    "OWPE is ready on your system. You can launch it now or from the Start Menu."
                })
                .size(12.0)
                .color(tokens::INK_SECONDARY),
            );

            if !self.uninstall_mode {
                ui.add_space(16.0);
                ui.checkbox(
                    &mut self.launch_after,
                    RichText::new("Launch OWPE now").size(12.5),
                );
            }
        }

        ui.with_layout(Layout::bottom_up(Align::RIGHT), |ui| {
            if ui
                .add_sized(
                    Vec2::new(124.0, 34.0),
                    egui::Button::new(
                        RichText::new("Finish")
                            .size(12.5)
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(tokens::INK_PRIMARY)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(2)),
                )
                .clicked()
            {
                if !self.uninstall_mode && self.launch_after {
                    let exe = self.opts.install_dir.join("owpe.exe");
                    if exe.is_file() {
                        let _ = Command::new(exe).spawn();
                    }
                }
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        });
    }
}

fn draw_window_btn(ui: &mut egui::Ui, is_close: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 24.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(
            rect,
            2.0,
            if is_close {
                tokens::ACCENT
            } else {
                tokens::BG_SUBTLE
            },
        );
    }
    let fg = if resp.hovered() && is_close {
        Color32::WHITE
    } else {
        tokens::INK_PRIMARY
    };
    let c = rect.center();
    let s = Stroke::new(1.3, fg);
    if is_close {
        p.line_segment([Pos2::new(c.x - 4.0, c.y - 4.0), Pos2::new(c.x + 4.0, c.y + 4.0)], s);
        p.line_segment([Pos2::new(c.x + 4.0, c.y - 4.0), Pos2::new(c.x - 4.0, c.y + 4.0)], s);
    } else {
        p.line_segment([Pos2::new(c.x - 5.0, c.y + 3.0), Pos2::new(c.x + 5.0, c.y + 3.0)], s);
    }
    resp.clicked()
}

fn load_setup_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(OWPE_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\bahnschrift.ttf") {
        fonts.font_data.insert("setup_sans".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "setup_sans".into());
    }
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\consola.ttf") {
        fonts.font_data.insert("setup_mono".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "setup_mono".into());
    }
    ctx.set_fonts(fonts);
}

fn configure_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::light();
    visuals.window_fill = tokens::BG_SURFACE;
    visuals.panel_fill = tokens::BG_CANVAS;
    visuals.extreme_bg_color = tokens::BG_SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tokens::BORDER_HAIRLINE);
    visuals.widgets.inactive.bg_fill = tokens::BG_SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens::BORDER_HAIRLINE);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens::INK_PRIMARY);
    visuals.selection.bg_fill = tokens::ACCENT;
    ctx.set_visuals(visuals);
}

fn main() -> eframe::Result<()> {
    let uninstall_mode = std::env::args().any(|a| a.eq_ignore_ascii_case("--uninstall"));

    let mut viewport = ViewportBuilder::default()
        .with_title(if uninstall_mode { "Uninstall OWPE" } else { "OWPE Setup" })
        .with_inner_size([700.0, 460.0])
        .with_min_inner_size([700.0, 460.0])
        .with_max_inner_size([700.0, 460.0])
        .with_resizable(false)
        .with_decorations(false);
    if let Some(icon) = load_setup_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "OWPE Setup",
        options,
        Box::new(move |cc| Ok(Box::new(SetupApp::new(cc, uninstall_mode)))),
    )
}
