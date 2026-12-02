#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod exporter;
mod mesh;
mod viewport;

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Layout, Margin, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, ViewportBuilder,
    ViewportCommand,
};

use exporter::{
    export_owpe_2d_package, export_owpe_package, load_project, save_project, send_to_owpe,
    send_to_owpe_2d, Backdrop2DKind, ClockOverlayConfig, ExportSceneStyle, Studio2DConfig,
    StudioMode, StudioProject,
};
use mesh::{
    build_primitive, default_object_color, load_gltf_file, load_obj_file, mat4_mul, mat4_translate,
    write_obj_to_path, MeshData, MeshSource, PrimitiveKind, SceneObject, Transform3D,
};
use viewport::{
    make_viewport_callback, palette_colors, DrawItem, GlViewportRenderer, ViewportDrawParams,
};

mod tokens {
    use eframe::egui::Color32;

    pub const BG_CANVAS: Color32 = Color32::from_rgb(0xF4, 0xF2, 0xED);
    pub const BG_SURFACE: Color32 = Color32::from_rgb(0xFA, 0xF9, 0xF6);
    pub const BG_SUBTLE: Color32 = Color32::from_rgb(0xEA, 0xE6, 0xDD);
    pub const BG_STAGE: Color32 = Color32::from_rgb(0x16, 0x16, 0x14);

    pub const BORDER_HAIRLINE: Color32 = Color32::from_rgb(0xD6, 0xD1, 0xC6);
    pub const BORDER_STRONG: Color32 = Color32::from_rgb(0xB8, 0xB2, 0xA4);

    pub const INK_PRIMARY: Color32 = Color32::from_rgb(0x18, 0x18, 0x16);
    pub const INK_SECONDARY: Color32 = Color32::from_rgb(0x4F, 0x4D, 0x47);
    pub const INK_MUTED: Color32 = Color32::from_rgb(0x7B, 0x78, 0x70);

    pub const ACCENT: Color32 = Color32::from_rgb(0xD9, 0x43, 0x26);
    pub const SUCCESS: Color32 = Color32::from_rgb(0x2D, 0x6A, 0x4F);
    pub const ERROR: Color32 = Color32::from_rgb(0xB9, 0x1C, 0x1C);
}

const PALETTE_NAMES: [&str; 5] = ["Obsidian", "Paper", "Slate", "Amber", "Moss"];
const DATE_FORMATS: [&str; 4] = [
    "DD MMM YYYY",
    "YYYY-MM-DD",
    "Weekday, DD MMM",
    "DD.MM.YYYY",
];
const FONT_PRESETS: [(&str, &str); 7] = [
    ("Bahnschrift", r"C:\Windows\Fonts\bahnschrift.ttf"),
    ("Consolas", r"C:\Windows\Fonts\consola.ttf"),
    ("Georgia", r"C:\Windows\Fonts\georgia.ttf"),
    ("Segoe UI Light", r"C:\Windows\Fonts\segoeuil.ttf"),
    ("Impact", r"C:\Windows\Fonts\impact.ttf"),
    ("Palatino", r"C:\Windows\Fonts\pala.ttf"),
    ("Trebuchet", r"C:\Windows\Fonts\trebuc.ttf"),
];

struct StudioApp {
    mode: StudioMode,
    canvas_2d: Studio2DConfig,
    image_2d_tex: Option<egui::TextureHandle>,
    image_2d_loaded: String,

    title: String,
    author: String,
    objects: Vec<SceneObject>,
    selected_id: Option<u64>,
    next_id: u64,

    // Camera & Viewport
    cam_yaw: f32,
    cam_pitch: f32,
    cam_distance: f32,
    palette: u32,
    bg_color: [f32; 3],
    rim_color: [f32; 3],
    rim_strength: f32,
    spin_speed: f32,
    bob_amp: f32,
    audio_react: bool,
    show_grid: bool,
    wireframe: bool,
    turntable: bool,
    started_at: Instant,

    // Date & Clock overlay
    clock: ClockOverlayConfig,
    custom_font_path: String,
    font_dirty: bool,

    // GPU renderer
    renderer: Option<Arc<Mutex<GlViewportRenderer>>>,
    renderer_error: Option<String>,

    // Feedback banner
    status_msg: Option<(String, bool)>,
}

impl StudioApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_fonts(&cc.egui_ctx);
        configure_theme(&cc.egui_ctx);

        let (renderer, renderer_error) = match cc.gl.as_ref() {
            Some(gl) => match GlViewportRenderer::new(gl) {
                Ok(r) => (Some(Arc::new(Mutex::new(r))), None),
                Err(e) => (None, Some(e)),
            },
            None => (None, Some("OpenGL viewport context unavailable.".into())),
        };

        let (init_bg, init_base, init_rim) = palette_colors(0);
        let initial_mesh = build_primitive(PrimitiveKind::TorusKnot);
        let initial_obj = SceneObject {
            id: 1,
            name: "Torus Knot".to_string(),
            source: MeshSource::Primitive(PrimitiveKind::TorusKnot),
            transform: Transform3D::default(),
            color: init_base,
            visible: true,
            mesh: Some(initial_mesh),
        };

        Self {
            mode: StudioMode::Scene3D,
            canvas_2d: Studio2DConfig::default(),
            image_2d_tex: None,
            image_2d_loaded: String::new(),
            title: "Sculpture Study 01".to_string(),
            author: "OWPE Studio".to_string(),
            objects: vec![initial_obj],
            selected_id: Some(1),
            next_id: 2,
            cam_yaw: 0.55,
            cam_pitch: 0.28,
            cam_distance: 3.4,
            palette: 0,
            bg_color: init_bg,
            rim_color: init_rim,
            rim_strength: 0.45,
            spin_speed: 1.0,
            bob_amp: 0.08,
            audio_react: true,
            show_grid: true,
            wireframe: false,
            turntable: true,
            started_at: Instant::now(),
            clock: ClockOverlayConfig::default(),
            custom_font_path: String::new(),
            font_dirty: true,
            renderer,
            renderer_error,
            status_msg: None,
        }
    }

    fn add_primitive(&mut self, kind: PrimitiveKind) {
        let id = self.next_id;
        self.next_id += 1;
        let offset = ((self.objects.len() as f32) * 0.35).min(1.4);
        let obj = SceneObject {
            id,
            name: format!("{} {:02}", kind.label(), id),
            source: MeshSource::Primitive(kind),
            transform: Transform3D {
                position: [if self.objects.is_empty() { 0.0 } else { offset }, 0.0, 0.0],
                ..Default::default()
            },
            color: default_object_color(),
            visible: true,
            mesh: Some(build_primitive(kind)),
        };
        self.objects.push(obj);
        self.selected_id = Some(id);
        self.status_msg = Some((format!("Added {}.", kind.label()), false));
    }

    fn import_model(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import 3D Model (.obj / .glb / .gltf)")
            .add_filter("3D Models (OBJ, glTF, GLB)", &["obj", "glb", "gltf"])
            .pick_file()
        else {
            return;
        };

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let res: Result<(MeshData, Option<[f32; 3]>, MeshSource), String> =
            if ext == "glb" || ext == "gltf" {
                load_gltf_file(&path).map(|(m, c)| {
                    (m, c, MeshSource::GltfFile(path.to_string_lossy().to_string()))
                })
            } else {
                load_obj_file(&path).map(|m| {
                    (m, None, MeshSource::ObjFile(path.to_string_lossy().to_string()))
                })
            };

        match res {
            Ok((mesh, maybe_col, source)) => {
                let id = self.next_id;
                self.next_id += 1;
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Imported Model")
                    .to_string();
                let tris = mesh.tri_count();
                self.objects.push(SceneObject {
                    id,
                    name: stem.clone(),
                    source,
                    transform: Transform3D::default(),
                    color: maybe_col.unwrap_or_else(default_object_color),
                    visible: true,
                    mesh: Some(mesh),
                });
                self.selected_id = Some(id);
                self.status_msg = Some((format!("Imported '{stem}' ({tris} triangles)."), false));
            }
            Err(e) => {
                self.status_msg = Some((e, true));
            }
        }
    }

    fn active_font_path(&self) -> Option<std::path::PathBuf> {
        if self.clock.font_name == "Custom" && !self.custom_font_path.is_empty() {
            let p = std::path::PathBuf::from(&self.custom_font_path);
            if p.is_file() {
                return Some(p);
            }
        }
        for (name, path) in FONT_PRESETS {
            if name == self.clock.font_name {
                let p = std::path::PathBuf::from(path);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        let fallback = std::path::PathBuf::from(r"C:\Windows\Fonts\bahnschrift.ttf");
        fallback.is_file().then_some(fallback)
    }

    fn load_custom_font(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Load Custom Font (.ttf / .otf)")
            .add_filter("Font Files (TTF, OTF)", &["ttf", "otf"])
            .pick_file()
        else {
            return;
        };
        if let Ok(bytes) = std::fs::read(&path) {
            if ab_glyph::FontVec::try_from_vec(bytes).is_ok() {
                self.custom_font_path = path.to_string_lossy().to_string();
                self.clock.font_name = "Custom".to_string();
                self.clock.enabled = true;
                self.font_dirty = true;
                let fname = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("font");
                self.status_msg = Some((format!("Loaded custom font '{fname}'."), false));
            } else {
                self.status_msg = Some(("Invalid or unsupported .ttf/.otf font file.".into(), true));
            }
        }
    }

    fn current_export_style(&self) -> ExportSceneStyle {
        let base_color = self
            .selected_id
            .and_then(|id| self.objects.iter().find(|o| o.id == id))
            .or_else(|| self.objects.iter().find(|o| o.visible))
            .map(|o| o.color)
            .unwrap_or_else(default_object_color);
        ExportSceneStyle {
            bg_color: self.bg_color,
            base_color,
            rim_color: self.rim_color,
            rim_strength: self.rim_strength,
            spin_speed: self.spin_speed,
            bob_amp: self.bob_amp,
            audio_react: self.audio_react,
            clock: self.clock.clone(),
        }
    }

    fn import_2d_image(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import 2D Background Image")
            .add_filter("Images (PNG, JPG, WEBP, GIF, BMP)", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
            .pick_file()
        else {
            return;
        };
        self.canvas_2d.image_path = path.to_string_lossy().to_string();
        self.canvas_2d.video_path.clear();
        self.canvas_2d.kind = Backdrop2DKind::Image;
        self.image_2d_loaded.clear();
        let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("image");
        self.status_msg = Some((format!("Loaded 2D image '{fname}'."), false));
    }

    fn import_2d_video(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import 2D Background Video")
            .add_filter("Videos (MP4, WebM, MOV, MKV, M4V)", &["mp4", "webm", "mov", "mkv", "m4v"])
            .pick_file()
        else {
            return;
        };
        self.canvas_2d.video_path = path.to_string_lossy().to_string();
        self.canvas_2d.image_path.clear();
        self.canvas_2d.kind = Backdrop2DKind::Video;
        self.image_2d_loaded.clear();
        let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("video");
        self.status_msg = Some((format!("Loaded 2D video '{fname}'."), false));
    }

    fn clear_2d_media(&mut self) {
        self.canvas_2d.image_path.clear();
        self.canvas_2d.video_path.clear();
        self.image_2d_loaded.clear();
        self.image_2d_tex = None;
        if matches!(self.canvas_2d.kind, Backdrop2DKind::Image | Backdrop2DKind::Video) {
            self.canvas_2d.kind = Backdrop2DKind::SolarPulse;
        }
        self.status_msg = Some(("Removed 2D media from scene.".into(), false));
    }

    fn send_to_desktop(&mut self) {
        let font_src = self.active_font_path();
        let res = match self.mode {
            StudioMode::Scene3D => {
                let style = self.current_export_style();
                send_to_owpe(
                    &self.title,
                    &self.author,
                    &self.objects,
                    &style,
                    font_src.as_deref(),
                )
            }
            StudioMode::Canvas2D => send_to_owpe_2d(
                &self.title,
                &self.author,
                &self.canvas_2d,
                &self.clock,
                font_src.as_deref(),
            ),
        };
        match res {
            Ok(msg) => self.status_msg = Some((msg, false)),
            Err(e) => self.status_msg = Some((e, true)),
        }
    }

    fn duplicate_selected(&mut self) {
        let Some(sel) = self.selected_id else { return };
        let Some(orig) = self.objects.iter().find(|o| o.id == sel).cloned() else {
            return;
        };
        let id = self.next_id;
        self.next_id += 1;
        let mut copy = orig;
        copy.id = id;
        copy.name = format!("{} Copy", copy.name);
        copy.transform.position[0] += 0.45;
        self.objects.push(copy);
        self.selected_id = Some(id);
    }

    fn delete_selected(&mut self) {
        let Some(sel) = self.selected_id else { return };
        self.objects.retain(|o| o.id != sel);
        self.selected_id = self.objects.last().map(|o| o.id);
    }

    fn export_owpe(&mut self) {
        let default_name = format!(
            "{}.owpe",
            self.title
                .to_lowercase()
                .replace(' ', "_")
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect::<String>()
        );
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export OWPE 3D Wallpaper Package")
            .set_file_name(&default_name)
            .add_filter("OWPE Wallpaper Package", &["owpe"])
            .save_file()
        else {
            return;
        };

        let font_src = self.active_font_path();
        let res = match self.mode {
            StudioMode::Scene3D => {
                let style = self.current_export_style();
                export_owpe_package(
                    &self.title,
                    &self.author,
                    &self.objects,
                    &style,
                    font_src.as_deref(),
                    &path,
                )
            }
            StudioMode::Canvas2D => export_owpe_2d_package(
                &self.title,
                &self.author,
                &self.canvas_2d,
                &self.clock,
                font_src.as_deref(),
                &path,
            ),
        };
        match res {
            Ok(note) => {
                self.status_msg = Some((format!("Exported {} — {note}", path.display()), false));
            }
            Err(e) => {
                self.status_msg = Some((e, true));
            }
        }
    }

    fn export_obj(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export Combined Wavefront .OBJ")
            .set_file_name("scene.obj")
            .add_filter("Wavefront 3D Model", &["obj"])
            .save_file()
        else {
            return;
        };

        match write_obj_to_path(&self.objects, &path) {
            Ok(()) => {
                self.status_msg = Some((format!("Saved OBJ to {}.", path.display()), false));
            }
            Err(e) => {
                self.status_msg = Some((e, true));
            }
        }
    }

    fn save_scene(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save OWPE Studio Project")
            .set_file_name("scene.owpe-scene.json")
            .add_filter("OWPE Studio Scene", &["json"])
            .save_file()
        else {
            return;
        };

        let proj = StudioProject {
            title: self.title.clone(),
            author: self.author.clone(),
            palette: self.palette,
            bg_color: self.bg_color,
            rim_color: self.rim_color,
            rim_strength: self.rim_strength,
            spin_speed: self.spin_speed,
            bob_amp: self.bob_amp,
            audio_react: self.audio_react,
            show_grid: self.show_grid,
            turntable: self.turntable,
            clock: self.clock.clone(),
            custom_font_path: self.custom_font_path.clone(),
            mode: self.mode,
            canvas_2d: self.canvas_2d.clone(),
            objects: self.objects.clone(),
        };
        match save_project(&proj, &path) {
            Ok(()) => self.status_msg = Some((format!("Saved project to {}.", path.display()), false)),
            Err(e) => self.status_msg = Some((e, true)),
        }
    }

    fn open_scene(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Open OWPE Studio Project")
            .add_filter("OWPE Studio Scene", &["json"])
            .pick_file()
        else {
            return;
        };

        match load_project(&path) {
            Ok(proj) => {
                self.title = proj.title;
                self.author = proj.author;
                self.palette = proj.palette;
                self.bg_color = proj.bg_color;
                self.rim_color = proj.rim_color;
                self.rim_strength = proj.rim_strength;
                self.spin_speed = proj.spin_speed;
                self.bob_amp = proj.bob_amp;
                self.audio_react = proj.audio_react;
                self.show_grid = proj.show_grid;
                self.turntable = proj.turntable;
                self.clock = proj.clock;
                self.custom_font_path = proj.custom_font_path;
                self.mode = proj.mode;
                self.canvas_2d = proj.canvas_2d;
                self.image_2d_loaded.clear();
                self.font_dirty = true;
                self.next_id = proj.objects.iter().map(|o| o.id).max().unwrap_or(0) + 1;
                self.selected_id = proj.objects.first().map(|o| o.id);
                self.objects = proj.objects;
                self.status_msg = Some((format!("Loaded project {}.", path.display()), false));
            }
            Err(e) => self.status_msg = Some((e, true)),
        }
    }

    fn total_triangles(&self) -> usize {
        self.objects
            .iter()
            .filter(|o| o.visible)
            .filter_map(|o| o.mesh.as_ref())
            .map(MeshData::tri_count)
            .sum()
    }

    fn render_title_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("studio_titlebar")
            .exact_height(46.0)
            .frame(
                Frame::new()
                    .fill(tokens::BG_SURFACE)
                    .inner_margin(Margin::symmetric(14, 0))
                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Drag region on title
                    let title_resp = ui.interact(
                        Rect::from_min_size(ui.cursor().min, Vec2::new(220.0, 44.0)),
                        ui.id().with("drag_title"),
                        Sense::click_and_drag(),
                    );
                    if title_resp.drag_started() {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    if title_resp.double_clicked() {
                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                    }

                    // Signal mark + Brand
                    let (mark_rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                    ui.painter().rect_filled(mark_rect, 1.0, tokens::ACCENT);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("OWPE STUDIO")
                            .size(13.0)
                            .strong()
                            .color(tokens::INK_PRIMARY),
                    );
                    ui.add_space(8.0);
                    for (m, lbl) in [
                        (StudioMode::Scene3D, "3D Scene"),
                        (StudioMode::Canvas2D, "2D Canvas"),
                    ] {
                        let active = self.mode == m;
                        if ui
                            .add(
                                egui::Button::new(RichText::new(lbl).size(11.0).color(if active {
                                    Color32::WHITE
                                } else {
                                    tokens::INK_PRIMARY
                                }))
                                .fill(if active {
                                    tokens::INK_PRIMARY
                                } else {
                                    tokens::BG_CANVAS
                                })
                                .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                                .corner_radius(CornerRadius::same(2)),
                            )
                            .clicked()
                        {
                            self.mode = m;
                        }
                    }

                    ui.add_space(12.0);
                    if self.mode == StudioMode::Scene3D {
                        if subtle_button(ui, "Import 3D").clicked() {
                            self.import_model();
                        }
                    } else {
                        if subtle_button(ui, "Import Image").clicked() {
                            self.import_2d_image();
                        }
                        if subtle_button(ui, "Import Video").clicked() {
                            self.import_2d_video();
                        }
                    }
                    if subtle_button(ui, "Open").clicked() {
                        self.open_scene();
                    }
                    if subtle_button(ui, "Save").clicked() {
                        self.save_scene();
                    }
                    ui.add_space(6.0);
                    if subtle_button(ui, "Send to OWPE").clicked() {
                        self.send_to_desktop();
                    }
                    if primary_button(ui, "Export .owpe").clicked() {
                        self.export_owpe();
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if draw_window_btn(ui, WindowBtn::Close) {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        if draw_window_btn(ui, WindowBtn::Maximize) {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                        }
                        if draw_window_btn(ui, WindowBtn::Minimize) {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }
                    });
                });
            });
    }

    fn render_outliner(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("studio_outliner")
            .exact_width(248.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(tokens::BG_CANVAS)
                    .inner_margin(Margin::same(14))
                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                if self.mode == StudioMode::Canvas2D {
                    section_header(ui, "2D SHADER PRESETS");
                    ui.add_space(8.0);
                    for kind in Backdrop2DKind::SHADERS {
                        let active = self.canvas_2d.kind == kind;
                        if ui
                            .add_sized(
                                Vec2::new(ui.available_width(), 32.0),
                                egui::Button::new(
                                    RichText::new(kind.label()).size(12.0).color(if active {
                                        Color32::WHITE
                                    } else {
                                        tokens::INK_PRIMARY
                                    }),
                                )
                                .fill(if active {
                                    tokens::INK_PRIMARY
                                } else {
                                    tokens::BG_SURFACE
                                })
                                .stroke(Stroke::new(
                                    1.0,
                                    if active {
                                        tokens::ACCENT
                                    } else {
                                        tokens::BORDER_HAIRLINE
                                    },
                                ))
                                .corner_radius(CornerRadius::same(2)),
                            )
                            .clicked()
                        {
                            self.canvas_2d.kind = kind;
                        }
                        ui.add_space(4.0);
                    }

                    ui.add_space(14.0);
                    section_header(ui, "CUSTOM 2D MEDIA");
                    ui.add_space(8.0);
                    if ui
                        .add_sized(
                            Vec2::new(ui.available_width(), 30.0),
                            egui::Button::new(
                                RichText::new("Load Image (.png / .jpg)")
                                    .size(11.5)
                                    .color(tokens::INK_PRIMARY),
                            )
                            .fill(tokens::BG_SURFACE)
                            .stroke(Stroke::new(1.0, tokens::BORDER_STRONG))
                            .corner_radius(CornerRadius::same(2)),
                        )
                        .clicked()
                    {
                        self.import_2d_image();
                    }
                    ui.add_space(6.0);
                    if ui
                        .add_sized(
                            Vec2::new(ui.available_width(), 30.0),
                            egui::Button::new(
                                RichText::new("Load Video (.mp4 / .webm)")
                                    .size(11.5)
                                    .color(tokens::INK_PRIMARY),
                            )
                            .fill(tokens::BG_SURFACE)
                            .stroke(Stroke::new(1.0, tokens::BORDER_STRONG))
                            .corner_radius(CornerRadius::same(2)),
                        )
                        .clicked()
                    {
                        self.import_2d_video();
                    }
                    let active_media = if self.canvas_2d.kind == Backdrop2DKind::Image
                        && !self.canvas_2d.image_path.is_empty()
                    {
                        Some(self.canvas_2d.image_path.clone())
                    } else if self.canvas_2d.kind == Backdrop2DKind::Video
                        && !self.canvas_2d.video_path.is_empty()
                    {
                        Some(self.canvas_2d.video_path.clone())
                    } else {
                        None
                    };
                    if let Some(mpath) = active_media {
                        ui.add_space(8.0);
                        let fname = std::path::Path::new(&mpath)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("media");
                        ui.label(
                            RichText::new(fname)
                                .family(FontFamily::Monospace)
                                .size(10.5)
                                .color(tokens::ACCENT),
                        );
                        ui.add_space(4.0);
                        if subtle_button(ui, "Remove Media").clicked() {
                            self.clear_2d_media();
                        }
                    }
                    return;
                }

                section_header(ui, "ADD 3D PRIMITIVE");
                ui.add_space(6.0);

                egui::Grid::new("primitive_grid")
                    .num_columns(2)
                    .spacing(Vec2::new(6.0, 6.0))
                    .show(ui, |ui| {
                        for (idx, kind) in PrimitiveKind::ALL.iter().enumerate() {
                            if ui
                                .add_sized(
                                    Vec2::new(106.0, 28.0),
                                    egui::Button::new(
                                        RichText::new(kind.label())
                                            .size(11.5)
                                            .color(tokens::INK_PRIMARY),
                                    )
                                    .fill(tokens::BG_SURFACE)
                                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                                    .corner_radius(CornerRadius::same(2)),
                                )
                                .clicked()
                            {
                                self.add_primitive(*kind);
                            }
                            if idx % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });

                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    section_header(ui, "SCENE OUTLINER");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}", self.objects.len()))
                                .family(FontFamily::Monospace)
                                .size(11.0)
                                .color(tokens::INK_MUTED),
                        );
                    });
                });
                ui.add_space(6.0);

                if self.objects.is_empty() {
                    Frame::new()
                        .fill(tokens::BG_SURFACE)
                        .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Scene is empty.")
                                    .size(12.0)
                                    .strong()
                                    .color(tokens::INK_PRIMARY),
                            );
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new("Add a primitive above or import a Wavefront .obj file.")
                                    .size(11.0)
                                    .color(tokens::INK_MUTED),
                            );
                        });
                } else {
                    let mut toggle_vis: Option<u64> = None;
                    egui::ScrollArea::vertical()
                        .max_height((ui.available_height() - 48.0).max(120.0))
                        .show(ui, |ui| {
                            for obj in &self.objects {
                                let selected = self.selected_id == Some(obj.id);
                                let tris = obj.mesh.as_ref().map_or(0, MeshData::tri_count);

                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 40.0),
                                    Sense::click(),
                                );
                                if resp.clicked() {
                                    self.selected_id = Some(obj.id);
                                }

                                let p = ui.painter();
                                p.rect_filled(
                                    rect,
                                    2.0,
                                    if selected {
                                        tokens::BG_SURFACE
                                    } else {
                                        Color32::TRANSPARENT
                                    },
                                );
                                if selected {
                                    p.rect_stroke(
                                        rect,
                                        2.0,
                                        Stroke::new(1.0, tokens::ACCENT),
                                        StrokeKind::Inside,
                                    );
                                    p.rect_filled(
                                        Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())),
                                        0.0,
                                        tokens::ACCENT,
                                    );
                                } else if resp.hovered() {
                                    p.rect_stroke(
                                        rect,
                                        2.0,
                                        Stroke::new(1.0, tokens::BORDER_STRONG),
                                        StrokeKind::Inside,
                                    );
                                }

                                let vis_rect = Rect::from_min_size(
                                    Pos2::new(rect.right() - 28.0, rect.center().y - 10.0),
                                    Vec2::new(20.0, 20.0),
                                );
                                let vis_resp = ui.interact(
                                    vis_rect,
                                    ui.id().with(("vis", obj.id)),
                                    Sense::click(),
                                );
                                if vis_resp.clicked() {
                                    toggle_vis = Some(obj.id);
                                }

                                p.text(
                                    Pos2::new(rect.left() + 10.0, rect.top() + 7.0),
                                    Align2::LEFT_TOP,
                                    &obj.name,
                                    FontId::proportional(12.0),
                                    if obj.visible {
                                        tokens::INK_PRIMARY
                                    } else {
                                        tokens::INK_MUTED
                                    },
                                );
                                p.text(
                                    Pos2::new(rect.left() + 10.0, rect.top() + 23.0),
                                    Align2::LEFT_TOP,
                                    format!("{tris} tris"),
                                    FontId::monospace(10.0),
                                    tokens::INK_MUTED,
                                );

                                // Minimal eye dot indicator
                                p.circle(
                                    vis_rect.center(),
                                    4.0,
                                    if obj.visible {
                                        tokens::INK_PRIMARY
                                    } else {
                                        Color32::TRANSPARENT
                                    },
                                    Stroke::new(1.2, tokens::INK_MUTED),
                                );

                                ui.add_space(4.0);
                            }
                        });

                    if let Some(id) = toggle_vis {
                        if let Some(o) = self.objects.iter_mut().find(|o| o.id == id) {
                            o.visible = !o.visible;
                        }
                    }

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let has_sel = self.selected_id.is_some();
                        ui.add_enabled_ui(has_sel, |ui| {
                            if subtle_button(ui, "Duplicate").clicked() {
                                self.duplicate_selected();
                            }
                            if subtle_button(ui, "Delete").clicked() {
                                self.delete_selected();
                            }
                        });
                    });
                }
            });
    }

    fn render_inspector(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("studio_inspector")
            .exact_width(284.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(tokens::BG_SURFACE)
                    .inner_margin(Margin::same(16))
                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    if self.mode == StudioMode::Canvas2D {
                        section_header(ui, "2D CANVAS");
                        ui.add_space(8.0);
                        if matches!(
                            self.canvas_2d.kind,
                            Backdrop2DKind::Image | Backdrop2DKind::Video
                        ) {
                            let path_lbl = if self.canvas_2d.kind == Backdrop2DKind::Video {
                                &self.canvas_2d.video_path
                            } else {
                                &self.canvas_2d.image_path
                            };
                            ui.label(
                                RichText::new(if path_lbl.is_empty() {
                                    "No media selected."
                                } else {
                                    path_lbl
                                })
                                .size(11.0)
                                .color(tokens::INK_SECONDARY),
                            );
                            if !path_lbl.is_empty() {
                                ui.add_space(6.0);
                                if subtle_button(ui, "Remove from Scene").clicked() {
                                    self.clear_2d_media();
                                }
                            }
                        } else {
                            color_picker_row(ui, "Background", &mut self.canvas_2d.bg_color);
                            ui.add_space(6.0);
                            color_picker_row(ui, "Line / Ring", &mut self.canvas_2d.fg_color);
                            ui.add_space(6.0);
                            color_picker_row(ui, "Accent", &mut self.canvas_2d.accent_color);
                            ui.add_space(10.0);
                            braun_slider(ui, "Speed", &mut self.canvas_2d.speed, 0.0..=3.0);
                            ui.add_space(6.0);
                            braun_slider(ui, "Density", &mut self.canvas_2d.density, 0.1..=1.0);
                        }

                        ui.add_space(16.0);
                        ui.separator();
                        ui.add_space(12.0);
                    } else {
                        section_header(ui, "OBJECT TRANSFORM");
                    ui.add_space(8.0);

                    if let Some(sel_id) = self.selected_id {
                        if let Some(obj) = self.objects.iter_mut().find(|o| o.id == sel_id) {
                            ui.label(RichText::new("Name").size(11.0).color(tokens::INK_MUTED));
                            ui.add(
                                egui::TextEdit::singleline(&mut obj.name)
                                    .desired_width(ui.available_width()),
                            );
                            ui.add_space(10.0);

                            vec3_row(ui, "Position", &mut obj.transform.position, 0.02, -6.0..=6.0);
                            ui.add_space(6.0);
                            vec3_row(ui, "Rotation °", &mut obj.transform.rotation_deg, 1.0, -360.0..=360.0);
                            ui.add_space(6.0);
                            vec3_row(ui, "Scale", &mut obj.transform.scale, 0.02, 0.05..=5.0);

                            ui.add_space(10.0);
                            color_picker_row(ui, "Object Color", &mut obj.color);

                            ui.add_space(8.0);
                            if subtle_button(ui, "Reset Transform").clicked() {
                                obj.transform = Transform3D::default();
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new("Select an object in the outliner to inspect its transform.")
                                .size(11.5)
                                .color(tokens::INK_MUTED),
                        );
                    }

                    ui.add_space(16.0);
                    ui.separator();
                    ui.add_space(12.0);

                    section_header(ui, "STAGE & MATERIAL");
                    ui.add_space(8.0);

                    ui.label(RichText::new("Palette").size(11.0).color(tokens::INK_MUTED));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (idx, name) in PALETTE_NAMES.iter().enumerate() {
                            let active = self.palette == idx as u32;
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(*name).size(11.0).color(if active {
                                            Color32::WHITE
                                        } else {
                                            tokens::INK_PRIMARY
                                        }),
                                    )
                                    .fill(if active {
                                        tokens::INK_PRIMARY
                                    } else {
                                        tokens::BG_CANVAS
                                    })
                                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                                    .corner_radius(CornerRadius::same(2)),
                                )
                                .clicked()
                            {
                                self.palette = idx as u32;
                                let (bg, base, rim) = palette_colors(self.palette);
                                self.bg_color = bg;
                                self.rim_color = rim;
                                if let Some(sel) = self.selected_id {
                                    if let Some(obj) = self.objects.iter_mut().find(|o| o.id == sel) {
                                        obj.color = base;
                                    }
                                }
                            }
                        }
                    });

                    ui.add_space(10.0);
                    color_picker_row(ui, "Background Color", &mut self.bg_color);
                    ui.add_space(6.0);
                    color_picker_row(ui, "Rim Light Color", &mut self.rim_color);

                    ui.add_space(10.0);
                    braun_slider(ui, "Rim Accent", &mut self.rim_strength, 0.0..=1.0);
                    ui.add_space(6.0);
                    braun_slider(ui, "Spin Speed", &mut self.spin_speed, 0.0..=3.0);
                    ui.add_space(6.0);
                    braun_slider(ui, "Float Bob", &mut self.bob_amp, 0.0..=0.45);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.show_grid, "Floor Grid");
                        ui.checkbox(&mut self.wireframe, "Wireframe");
                        ui.checkbox(&mut self.turntable, "Turntable");
                    });
                    ui.checkbox(&mut self.audio_react, "Audio Reactive in OWPE");

                    ui.add_space(16.0);
                    ui.separator();
                    ui.add_space(12.0);
                    }

                    section_header(ui, "DATE & CLOCK");
                    ui.add_space(8.0);
                    ui.checkbox(&mut self.clock.enabled, "Show Date & Clock Overlay");
                    if self.clock.enabled {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.clock.show_time, "Time");
                            ui.checkbox(&mut self.clock.show_date, "Date");
                        });

                        if self.clock.show_date {
                            ui.add_space(6.0);
                            ui.label(RichText::new("Date Format").size(11.0).color(tokens::INK_MUTED));
                            ui.add_space(3.0);
                            ui.horizontal_wrapped(|ui| {
                                for fmt in DATE_FORMATS {
                                    let active = self.clock.date_format == fmt;
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(fmt).size(10.5).color(if active {
                                                    Color32::WHITE
                                                } else {
                                                    tokens::INK_PRIMARY
                                                }),
                                            )
                                            .fill(if active {
                                                tokens::INK_PRIMARY
                                            } else {
                                                tokens::BG_CANVAS
                                            })
                                            .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                                            .corner_radius(CornerRadius::same(2)),
                                        )
                                        .clicked()
                                    {
                                        self.clock.date_format = fmt.to_string();
                                    }
                                }
                            });
                        }

                        ui.add_space(8.0);
                        ui.label(RichText::new("Font Family").size(11.0).color(tokens::INK_MUTED));
                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            for (fname, _) in FONT_PRESETS {
                                let active = self.clock.font_name == fname;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(fname).size(10.5).color(if active {
                                                Color32::WHITE
                                            } else {
                                                tokens::INK_PRIMARY
                                            }),
                                        )
                                        .fill(if active {
                                            tokens::INK_PRIMARY
                                        } else {
                                            tokens::BG_CANVAS
                                        })
                                        .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                                        .corner_radius(CornerRadius::same(2)),
                                    )
                                    .clicked()
                                {
                                    self.clock.font_name = fname.to_string();
                                    self.font_dirty = true;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if subtle_button(ui, "Load Font (.ttf / .otf)").clicked() {
                                self.load_custom_font();
                            }
                            if self.clock.font_name == "Custom" && !self.custom_font_path.is_empty() {
                                let fname = std::path::Path::new(&self.custom_font_path)
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("Custom");
                                ui.label(
                                    RichText::new(fname)
                                        .family(FontFamily::Monospace)
                                        .size(10.0)
                                        .color(tokens::ACCENT),
                                );
                            }
                        });

                        ui.add_space(8.0);
                        braun_slider(ui, "Font Size", &mut self.clock.font_size, 18.0..=120.0);
                        ui.add_space(4.0);
                        braun_slider(ui, "Pos X", &mut self.clock.pos_x, 0.08..=0.92);
                        ui.add_space(4.0);
                        braun_slider(ui, "Pos Y", &mut self.clock.pos_y, 0.08..=0.92);
                        ui.add_space(6.0);
                        color_picker_row(ui, "Text Color", &mut self.clock.color);
                    }

                    ui.add_space(16.0);
                    ui.separator();
                    ui.add_space(12.0);

                    section_header(ui, "EXPORT WALLPAPER");
                    ui.add_space(8.0);
                    ui.label(RichText::new("Wallpaper Title").size(11.0).color(tokens::INK_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.title)
                            .desired_width(ui.available_width()),
                    );
                    ui.add_space(6.0);
                    ui.label(RichText::new("Author").size(11.0).color(tokens::INK_MUTED));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.author)
                            .desired_width(ui.available_width()),
                    );

                    ui.add_space(12.0);
                    let can_export = match self.mode {
                        StudioMode::Scene3D => self.total_triangles() > 0,
                        StudioMode::Canvas2D => match self.canvas_2d.kind {
                            Backdrop2DKind::Image => !self.canvas_2d.image_path.is_empty(),
                            Backdrop2DKind::Video => !self.canvas_2d.video_path.is_empty(),
                            _ => true,
                        },
                    };
                    ui.add_enabled_ui(can_export, |ui| {
                        if ui
                            .add_sized(
                                Vec2::new(ui.available_width(), 34.0),
                                egui::Button::new(
                                    RichText::new("Export .owpe Package")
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
                            self.export_owpe();
                        }
                        if self.mode == StudioMode::Scene3D {
                            ui.add_space(6.0);
                            if ui
                                .add_sized(
                                    Vec2::new(ui.available_width(), 30.0),
                                    egui::Button::new(
                                        RichText::new("Export Combined .OBJ")
                                            .size(11.5)
                                            .color(tokens::INK_PRIMARY),
                                    )
                                    .fill(tokens::BG_CANVAS)
                                    .stroke(Stroke::new(1.0, tokens::BORDER_STRONG))
                                    .corner_radius(CornerRadius::same(2)),
                                )
                                .clicked()
                            {
                                self.export_obj();
                            }
                        }
                    });
                });
            });
    }

    fn render_viewport(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(tokens::BG_STAGE)
                    .inner_margin(Margin::same(0)),
            )
            .show(ctx, |ui| {
                // Top viewport utility bar
                Frame::new()
                    .fill(tokens::BG_CANVAS)
                    .inner_margin(Margin::symmetric(12, 6))
                    .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let bar_title = if self.mode == StudioMode::Canvas2D {
                                "2D CANVAS · LIVE PREVIEW"
                            } else {
                                "VIEWPORT · ORBIT DRAG · SCROLL ZOOM"
                            };
                            ui.label(
                                RichText::new(bar_title)
                                    .family(FontFamily::Monospace)
                                    .size(10.0)
                                    .color(tokens::INK_MUTED),
                            );
                            if self.mode == StudioMode::Scene3D {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if subtle_button(ui, "Reset Camera").clicked() {
                                        self.cam_yaw = 0.55;
                                        self.cam_pitch = 0.28;
                                        self.cam_distance = 3.4;
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "{} TRIS  |  DIST {:.2}",
                                            self.total_triangles(),
                                            self.cam_distance
                                        ))
                                        .family(FontFamily::Monospace)
                                        .size(10.5)
                                        .color(tokens::INK_SECONDARY),
                                    );
                                });
                            }
                        });
                    });

                let avail = ui.available_size();
                let (rect, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
                let t = self.started_at.elapsed().as_secs_f32();

                if self.mode == StudioMode::Canvas2D {
                    self.paint_2d_canvas_preview(ctx, ui.painter(), rect, t);
                } else {
                    // Orbit camera interaction
                    if resp.dragged_by(egui::PointerButton::Primary) {
                        let delta = resp.drag_delta();
                        self.cam_yaw -= delta.x * 0.008;
                        self.cam_pitch = (self.cam_pitch + delta.y * 0.008).clamp(-1.35, 1.35);
                    }
                    if resp.hovered() {
                        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                        if scroll.abs() > 0.01 {
                            self.cam_distance =
                                (self.cam_distance - scroll * 0.004).clamp(1.2, 12.0);
                        }
                    }
                    if resp.secondary_clicked() {
                        self.cam_yaw = 0.55;
                        self.cam_pitch = 0.28;
                        self.cam_distance = 3.4;
                    }

                    let effective_yaw = if self.turntable {
                        self.cam_yaw + t * 0.28 * self.spin_speed
                    } else {
                        self.cam_yaw
                    };
                    let bob_y = if self.bob_amp > 0.001 && self.turntable {
                        (t * 1.8).sin() * self.bob_amp
                    } else {
                        0.0
                    };

                    if let Some(renderer) = self.renderer.clone() {
                        let items: Vec<DrawItem> = self
                            .objects
                            .iter()
                            .filter(|o| o.visible)
                            .filter_map(|o| {
                                o.mesh.as_ref().map(|m| DrawItem {
                                    object_id: o.id,
                                    model: mat4_mul(
                                        mat4_translate([0.0, bob_y, 0.0]),
                                        o.transform.matrix(),
                                    ),
                                    color: o.color,
                                    selected: self.selected_id == Some(o.id),
                                    mesh: Arc::new(m.clone()),
                                })
                            })
                            .collect();

                        let params = ViewportDrawParams {
                            yaw: effective_yaw,
                            pitch: self.cam_pitch,
                            distance: self.cam_distance,
                            time: t,
                            bg_color: self.bg_color,
                            rim_color: self.rim_color,
                            rim_strength: self.rim_strength,
                            show_grid: self.show_grid,
                            wireframe: self.wireframe,
                            items,
                        };
                        ui.painter()
                            .add(make_viewport_callback(renderer, rect, params));
                    } else if let Some(err) = &self.renderer_error {
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            err,
                            FontId::monospace(12.0),
                            tokens::ERROR,
                        );
                    }
                }

                // Live Date & Clock overlay preview
                if self.clock.enabled && (self.clock.show_time || self.clock.show_date) {
                    let (time_str, date_str) = format_local_datetime(&self.clock.date_format);
                    let col = Color32::from_rgb(
                        (self.clock.color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (self.clock.color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                        (self.clock.color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    );
                    let anchor = Pos2::new(
                        rect.left() + rect.width() * self.clock.pos_x,
                        rect.top() + rect.height() * self.clock.pos_y,
                    );
                    let family = FontFamily::Name("clock_preview".into());
                    let scale = (rect.height() / 720.0).clamp(0.55, 1.2);
                    let sz = self.clock.font_size * scale;

                    if self.clock.show_time && self.clock.show_date {
                        ui.painter().text(
                            Pos2::new(anchor.x, anchor.y - sz * 0.34),
                            Align2::CENTER_CENTER,
                            &time_str,
                            FontId::new(sz, family.clone()),
                            col,
                        );
                        ui.painter().text(
                            Pos2::new(anchor.x, anchor.y + sz * 0.48),
                            Align2::CENTER_CENTER,
                            &date_str,
                            FontId::new((sz * 0.38).max(12.0), family),
                            col,
                        );
                    } else if self.clock.show_time {
                        ui.painter().text(
                            anchor,
                            Align2::CENTER_CENTER,
                            &time_str,
                            FontId::new(sz, family),
                            col,
                        );
                    } else {
                        ui.painter().text(
                            anchor,
                            Align2::CENTER_CENTER,
                            &date_str,
                            FontId::new((sz * 0.65).max(14.0), family),
                            col,
                        );
                    }
                }

                // Bottom status toast if present
                if let Some((msg, is_err)) = &self.status_msg {
                    let toast_rect = Rect::from_min_max(
                        Pos2::new(rect.left() + 14.0, rect.bottom() - 36.0),
                        Pos2::new(rect.right() - 14.0, rect.bottom() - 10.0),
                    );
                    ui.painter().rect_filled(toast_rect, 2.0, tokens::BG_SURFACE);
                    ui.painter().rect_stroke(
                        toast_rect,
                        2.0,
                        Stroke::new(
                            1.0,
                            if *is_err { tokens::ERROR } else { tokens::SUCCESS },
                        ),
                        StrokeKind::Inside,
                    );
                    ui.painter().text(
                        Pos2::new(toast_rect.left() + 10.0, toast_rect.center().y),
                        Align2::LEFT_CENTER,
                        msg,
                        FontId::proportional(11.5),
                        if *is_err {
                            tokens::ERROR
                        } else {
                            tokens::INK_PRIMARY
                        },
                    );
                }
            });
    }

    fn paint_2d_canvas_preview(
        &mut self,
        ctx: &egui::Context,
        p: &egui::Painter,
        rect: Rect,
        t: f32,
    ) {
        let to_c = |rgb: [f32; 3]| -> Color32 {
            Color32::from_rgb(
                (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            )
        };
        let bg = to_c(self.canvas_2d.bg_color);
        let fg = to_c(self.canvas_2d.fg_color);
        let acc = to_c(self.canvas_2d.accent_color);
        p.rect_filled(rect, 0.0, bg);

        if self.canvas_2d.kind == Backdrop2DKind::Image && !self.canvas_2d.image_path.is_empty() {
            if self.image_2d_loaded != self.canvas_2d.image_path {
                self.image_2d_loaded = self.canvas_2d.image_path.clone();
                self.image_2d_tex = None;
                if let Ok(img) = image::open(&self.canvas_2d.image_path) {
                    let rgba = img.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
                    self.image_2d_tex =
                        Some(ctx.load_texture("studio_2d_img", ci, egui::TextureOptions::LINEAR));
                }
            }
            if let Some(tex) = &self.image_2d_tex {
                let sz = tex.size_vec2();
                let img_ar = sz.x / sz.y.max(1.0);
                let vp_ar = rect.width() / rect.height().max(1.0);
                let uv = if vp_ar > img_ar {
                    let h = img_ar / vp_ar;
                    Rect::from_min_max(Pos2::new(0.0, 0.5 - h * 0.5), Pos2::new(1.0, 0.5 + h * 0.5))
                } else {
                    let w = vp_ar / img_ar;
                    Rect::from_min_max(Pos2::new(0.5 - w * 0.5, 0.0), Pos2::new(0.5 + w * 0.5, 1.0))
                };
                p.image(tex.id(), rect, uv, Color32::WHITE);
                return;
            }
        }

        if self.canvas_2d.kind == Backdrop2DKind::Video && !self.canvas_2d.video_path.is_empty() {
            if self.image_2d_loaded != self.canvas_2d.video_path {
                self.image_2d_loaded = self.canvas_2d.video_path.clone();
                self.image_2d_tex = None;
                if let Some(ci) = extract_video_preview_frame(&self.canvas_2d.video_path) {
                    self.image_2d_tex =
                        Some(ctx.load_texture("studio_2d_vid", ci, egui::TextureOptions::LINEAR));
                }
            }
            if let Some(tex) = &self.image_2d_tex {
                let sz = tex.size_vec2();
                let img_ar = sz.x / sz.y.max(1.0);
                let vp_ar = rect.width() / rect.height().max(1.0);
                let uv = if vp_ar > img_ar {
                    let h = img_ar / vp_ar;
                    Rect::from_min_max(Pos2::new(0.0, 0.5 - h * 0.5), Pos2::new(1.0, 0.5 + h * 0.5))
                } else {
                    let w = vp_ar / img_ar;
                    Rect::from_min_max(Pos2::new(0.5 - w * 0.5, 0.0), Pos2::new(0.5 + w * 0.5, 1.0))
                };
                p.image(tex.id(), rect, uv, Color32::WHITE);
                return;
            }
            let fname = std::path::Path::new(&self.canvas_2d.video_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("video");
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                format!("VIDEO READY: {fname}"),
                FontId::monospace(13.0),
                tokens::BG_CANVAS,
            );
            return;
        }

        let sp = self.canvas_2d.speed;
        let dens = self.canvas_2d.density;
        let c = rect.center();
        let max_r = rect.width().min(rect.height()) * 0.45;

        match self.canvas_2d.kind {
            Backdrop2DKind::SolarPulse => {
                let count = (6.0 + dens * 10.0) as usize;
                for i in 0..count {
                    let phase = ((i as f32 / count as f32) + t * 0.16 * sp).fract();
                    let r = phase * max_r;
                    let alpha = ((1.0 - phase) * 180.0) as u8;
                    let stroke_col = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), alpha);
                    p.circle_stroke(c, r, Stroke::new(1.5, stroke_col));
                }
                p.circle_filled(c, max_r * 0.08, acc);
            }
            Backdrop2DKind::HorizonWave => {
                let steps = 80usize;
                let freq = 2.5 + dens * 4.5;
                let mut pts1 = Vec::with_capacity(steps + 1);
                let mut pts2 = Vec::with_capacity(steps + 1);
                for i in 0..=steps {
                    let u = i as f32 / steps as f32;
                    let x = rect.left() + u * rect.width();
                    let y1 = rect.center().y
                        + (u * freq * std::f32::consts::PI + t * 1.2 * sp).sin() * rect.height() * 0.1;
                    let y2 = rect.center().y
                        + rect.height() * 0.06
                        + (u * freq * 1.3 * std::f32::consts::PI - t * 0.9 * sp).cos()
                            * rect.height()
                            * 0.08;
                    pts1.push(Pos2::new(x, y1));
                    pts2.push(Pos2::new(x, y2));
                }
                p.add(egui::Shape::line(pts1, Stroke::new(2.0, fg)));
                p.add(egui::Shape::line(pts2, Stroke::new(2.0, acc)));
            }
            Backdrop2DKind::RadialGrid => {
                let rings = (4.0 + dens * 6.0) as usize;
                for i in 1..=rings {
                    let r = (i as f32 / rings as f32) * max_r;
                    p.circle_stroke(c, r, Stroke::new(1.0, fg.gamma_multiply(0.35)));
                }
                let ang = t * 1.4 * sp;
                let end = Pos2::new(c.x + ang.cos() * max_r, c.y + ang.sin() * max_r);
                p.line_segment([c, end], Stroke::new(2.5, acc));
            }
            Backdrop2DKind::Solid | Backdrop2DKind::Image | Backdrop2DKind::Video => {}
        }
    }
}

impl eframe::App for StudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.font_dirty {
            self.font_dirty = false;
            apply_clock_preview_font(ctx, self.active_font_path().as_deref());
        }

        self.render_title_bar(ctx);
        self.render_outliner(ctx);
        self.render_inspector(ctx);
        self.render_viewport(ctx);

        if self.turntable
            || (self.mode == StudioMode::Canvas2D
                && !matches!(
                    self.canvas_2d.kind,
                    Backdrop2DKind::Solid | Backdrop2DKind::Image | Backdrop2DKind::Video
                ))
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        } else if self.clock.enabled {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }
}

fn section_header(ui: &mut egui::Ui, label: &str) {
    ui.label(
        RichText::new(label)
            .family(FontFamily::Monospace)
            .size(10.5)
            .strong()
            .color(tokens::INK_MUTED),
    );
}

fn subtle_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.5).color(tokens::INK_PRIMARY))
            .fill(tokens::BG_SUBTLE)
            .stroke(Stroke::new(1.0, tokens::BORDER_HAIRLINE))
            .corner_radius(CornerRadius::same(2)),
    )
}

fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.5).strong().color(Color32::WHITE))
            .fill(tokens::ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(2)),
    )
}

fn vec3_row(
    ui: &mut egui::Ui,
    label: &str,
    v: &mut [f32; 3],
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
) {
    ui.label(RichText::new(label).size(11.0).color(tokens::INK_MUTED));
    ui.horizontal(|ui| {
        for (axis, idx) in [("X", 0), ("Y", 1), ("Z", 2)] {
            ui.label(
                RichText::new(axis)
                    .family(FontFamily::Monospace)
                    .size(10.5)
                    .color(tokens::INK_SECONDARY),
            );
            ui.add_sized(
                Vec2::new(62.0, 22.0),
                egui::DragValue::new(&mut v[idx])
                    .speed(speed)
                    .range(range.clone())
                    .fixed_decimals(2),
            );
        }
    });
}

fn color_picker_row(ui: &mut egui::Ui, label: &str, rgb: &mut [f32; 3]) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.5).color(tokens::INK_SECONDARY));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let r = (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            let g = (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            let b = (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            ui.label(
                RichText::new(format!("#{r:02X}{g:02X}{b:02X}"))
                    .family(FontFamily::Monospace)
                    .size(10.5)
                    .color(tokens::INK_MUTED),
            );
            ui.color_edit_button_rgb(rgb);
        });
    });
}

fn braun_slider(ui: &mut egui::Ui, label: &str, val: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.5).color(tokens::INK_SECONDARY));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{:.2}", *val))
                    .family(FontFamily::Monospace)
                    .size(11.0)
                    .color(tokens::INK_PRIMARY),
            );
        });
    });
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::click_and_drag());
    let min = *range.start();
    let max = *range.end();
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
            *val = min + t * (max - min);
        }
    }
    let t = ((*val - min) / (max - min).max(1e-5)).clamp(0.0, 1.0);
    let cy = rect.center().y;
    let p = ui.painter();
    p.line_segment(
        [Pos2::new(rect.left(), cy), Pos2::new(rect.right(), cy)],
        Stroke::new(2.0, tokens::BORDER_STRONG),
    );
    let knob_x = rect.left() + t * rect.width();
    p.line_segment(
        [Pos2::new(rect.left(), cy), Pos2::new(knob_x, cy)],
        Stroke::new(2.0, tokens::ACCENT),
    );
    p.rect_filled(
        Rect::from_center_size(Pos2::new(knob_x, cy), Vec2::new(6.0, 14.0)),
        1.0,
        tokens::INK_PRIMARY,
    );
}

#[derive(Clone, Copy)]
enum WindowBtn {
    Minimize,
    Maximize,
    Close,
}

fn draw_window_btn(ui: &mut egui::Ui, kind: WindowBtn) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 26.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        let bg = match kind {
            WindowBtn::Close => tokens::ACCENT,
            _ => tokens::BG_SUBTLE,
        };
        p.rect_filled(rect, 2.0, bg);
    }
    let fg = if resp.hovered() && matches!(kind, WindowBtn::Close) {
        Color32::WHITE
    } else {
        tokens::INK_PRIMARY
    };
    let c = rect.center();
    let stroke = Stroke::new(1.3, fg);
    match kind {
        WindowBtn::Minimize => {
            p.line_segment([Pos2::new(c.x - 5.0, c.y + 3.0), Pos2::new(c.x + 5.0, c.y + 3.0)], stroke);
        }
        WindowBtn::Maximize => {
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::new(9.0, 9.0)),
                0.0,
                stroke,
                StrokeKind::Inside,
            );
        }
        WindowBtn::Close => {
            p.line_segment([Pos2::new(c.x - 4.5, c.y - 4.5), Pos2::new(c.x + 4.5, c.y + 4.5)], stroke);
            p.line_segment([Pos2::new(c.x + 4.5, c.y - 4.5), Pos2::new(c.x - 4.5, c.y + 4.5)], stroke);
        }
    }
    resp.clicked()
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\bahnschrift.ttf") {
        fonts.font_data.insert("studio_sans".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "studio_sans".into());
    }
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\consola.ttf") {
        fonts.font_data.insert("studio_mono".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "studio_mono".into());
    }
    ctx.set_fonts(fonts);
}

fn apply_clock_preview_font(ctx: &egui::Context, font_path: Option<&std::path::Path>) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\bahnschrift.ttf") {
        fonts.font_data.insert("studio_sans".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "studio_sans".into());
    }
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\consola.ttf") {
        fonts.font_data.insert("studio_mono".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "studio_mono".into());
    }
    if let Some(p) = font_path {
        if let Ok(bytes) = std::fs::read(p) {
            fonts.font_data.insert("clock_preview_data".into(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .insert(FontFamily::Name("clock_preview".into()), vec!["clock_preview_data".into(), "studio_sans".into()]);
            ctx.set_fonts(fonts);
            return;
        }
    }
    fonts
        .families
        .insert(FontFamily::Name("clock_preview".into()), vec!["studio_sans".into()]);
    ctx.set_fonts(fonts);
}

fn format_local_datetime(date_format: &str) -> (String, String) {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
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
    let mon = MONTHS.get((st.wMonth as usize).saturating_sub(1)).copied().unwrap_or("Jan");
    let wday = WEEKDAYS.get(st.wDayOfWeek as usize).copied().unwrap_or("");
    let date_str = match date_format {
        "YYYY-MM-DD" => format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
        "Weekday, DD MMM" => format!("{wday}, {:02} {mon}", st.wDay),
        "DD.MM.YYYY" => format!("{:02}.{:02}.{:04}", st.wDay, st.wMonth, st.wYear),
        _ => format!("{:02} {mon} {:04}", st.wDay, st.wYear),
    };
    (time_str, date_str)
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

const STUDIO_ICON_PNG: &[u8] = include_bytes!("../../../assets/owpe-studio.png");

fn extract_video_preview_frame(video_path: &str) -> Option<egui::ColorImage> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = Command::new("ffmpeg")
        .args([
            "-y",
            "-ss",
            "0.5",
            "-i",
            video_path,
            "-vframes",
            "1",
            "-vf",
            "scale=960:-1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let img = image::load_from_memory(&out.stdout).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

fn load_studio_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(STUDIO_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

fn main() -> eframe::Result<()> {
    let mut viewport = ViewportBuilder::default()
        .with_title("OWPE Studio")
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([920.0, 620.0])
        .with_decorations(false);
    if let Some(icon) = load_studio_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        depth_buffer: 24,
        ..Default::default()
    };

    eframe::run_native(
        "OWPE Studio",
        options,
        Box::new(|cc| Ok(Box::new(StudioApp::new(cc)))),
    )
}
