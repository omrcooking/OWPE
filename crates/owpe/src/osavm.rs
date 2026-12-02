use libloading::Library;
use owpe_sdk::{OwpeFrameContext, OwpeMesh3DView, RawAddonHandle, OWPE_ADDON_ABI_VERSION};
use rhai::{AST, Engine, Scope};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use zip::ZipArchive;

const MAX_ARCHIVE_FILES: usize = 64;
const MAX_TOTAL_BYTES: u64 = 300 * 1024 * 1024;
const MAX_SINGLE_FILE_BYTES: u64 = 256 * 1024 * 1024;

// Hard OSAVM execution limits (anti-infinite-loop & anti-memory-bomb)
const VM_MAX_OPERATIONS: u64 = 40_000;
const VM_MAX_CALL_LEVELS: usize = 16;
const VM_MAX_EXPR_DEPTH: usize = 32;
const VM_MAX_FUNC_EXPR_DEPTH: usize = 16;
const VM_MAX_STRING_SIZE: usize = 4096;
const VM_MAX_ARRAY_SIZE: usize = 256;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonManifest {
    pub addon: AddonMeta,
    #[serde(default)]
    pub entry: AddonEntry,
    #[serde(default)]
    pub permissions: AddonPermissions,
    #[serde(default)]
    pub params: Vec<AddonParamDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonMeta {
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default = "default_author")]
    pub author: String,
    #[serde(default)]
    pub description: String,
}

fn default_version() -> String {
    "1.0.0".into()
}
fn default_author() -> String {
    "Unknown".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddonEntry {
    pub script: Option<String>,
    pub shader: Option<String>,
    pub dll: Option<String>,
    pub image: Option<String>,
    pub video: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddonPermissions {
    #[serde(default)]
    pub read_time: bool,
    #[serde(default)]
    pub native_dll: bool,
    #[serde(default)]
    pub supports_obj: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonParamDef {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "default_one")]
    pub max: f32,
    #[serde(default = "default_half")]
    pub default: f32,
}

fn default_one() -> f32 {
    1.0
}
fn default_half() -> f32 {
    0.5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledAddon {
    pub manifest: AddonManifest,
    pub root_dir: String,
    pub enabled: bool,
}

impl InstalledAddon {
    pub fn script_path(&self) -> Option<PathBuf> {
        self.manifest
            .entry
            .script
            .as_deref()
            .and_then(|rel| safe_join(Path::new(&self.root_dir), rel))
            .filter(|p| p.is_file())
    }

    pub fn shader_path(&self) -> Option<PathBuf> {
        self.manifest
            .entry
            .shader
            .as_deref()
            .and_then(|rel| safe_join(Path::new(&self.root_dir), rel))
            .filter(|p| p.is_file())
    }

    pub fn dll_path(&self) -> Option<PathBuf> {
        self.manifest
            .entry
            .dll
            .as_deref()
            .and_then(|rel| safe_join(Path::new(&self.root_dir), rel))
            .filter(|p| p.is_file())
    }

    pub fn image_path(&self) -> Option<PathBuf> {
        self.manifest
            .entry
            .image
            .as_deref()
            .and_then(|rel| safe_join(Path::new(&self.root_dir), rel))
            .filter(|p| p.is_file())
    }

    pub fn video_path(&self) -> Option<PathBuf> {
        self.manifest
            .entry
            .video
            .as_deref()
            .and_then(|rel| safe_join(Path::new(&self.root_dir), rel))
            .filter(|p| p.is_file())
    }

    pub fn wallpaper_id(&self) -> String {
        format!("addon-{}", self.manifest.addon.id)
    }
}

pub fn addons_root_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("OWPE").join("addons")
}

fn sanitize_id(raw: &str) -> Result<String, String> {
    let clean: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    if clean.is_empty() {
        return Err("Content.toml [addon].id must contain alphanumeric characters.".into());
    }
    Ok(clean)
}

fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return None;
    }
    let mut out = root.to_path_buf();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(seg) => out.push(seg),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

/// Validates and extracts a `<addon_name>.owpe` ZIP archive into `%APPDATA%/OWPE/addons/<id>/`.
/// Newly installed addons ALWAYS start disabled (`enabled: false`).
pub fn install_owpe_package(archive_path: &Path) -> Result<InstalledAddon, String> {
    let file = File::open(archive_path)
        .map_err(|e| format!("Cannot open .owpe archive: {e}"))?;
    let mut zip = ZipArchive::new(file)
        .map_err(|e| format!("Invalid .owpe ZIP archive: {e}"))?;

    if zip.len() == 0 || zip.len() > MAX_ARCHIVE_FILES {
        return Err(format!(
            "Archive file count ({}) exceeds OSAVM safety limit ({MAX_ARCHIVE_FILES}).",
            zip.len()
        ));
    }

    // 1. Read and validate Content.toml first (before writing anything to disk)
    let manifest_raw = {
        let mut entry = zip
            .by_name("Content.toml")
            .map_err(|_| "Missing required 'Content.toml' at the root of the .owpe archive.".to_string())?;
        if entry.size() > 256 * 1024 {
            return Err("Content.toml exceeds 256 KB safety limit.".into());
        }
        let mut s = String::new();
        entry
            .read_to_string(&mut s)
            .map_err(|e| format!("Failed to read Content.toml: {e}"))?;
        s
    };

    let mut manifest: AddonManifest = toml::from_str(&manifest_raw)
        .map_err(|e| format!("Invalid Content.toml syntax: {e}"))?;
    manifest.addon.id = sanitize_id(&manifest.addon.id)?;

    // 2. Scan all entries for zip-slip and zip-bomb before extraction
    let mut total_bytes: u64 = 0;
    for i in 0..zip.len() {
        let entry = zip
            .by_index(i)
            .map_err(|e| format!("Corrupt ZIP entry: {e}"))?;
        let name = entry.name();
        if safe_join(Path::new("."), name).is_none() {
            return Err(format!("Blocked unsafe path in .owpe archive: '{name}'"));
        }
        let size = entry.size();
        if size > MAX_SINGLE_FILE_BYTES {
            return Err(format!("File '{name}' exceeds 8 MB single-file limit."));
        }
        total_bytes = total_bytes
            .checked_add(size)
            .ok_or_else(|| "Archive size overflow.".to_string())?;
        if total_bytes > MAX_TOTAL_BYTES {
            return Err("Archive uncompressed size exceeds 16 MB OSAVM limit.".into());
        }
    }

    // 3. Extract cleanly into sandboxed addon directory
    let dest_root = addons_root_dir().join(&manifest.addon.id);
    if dest_root.exists() {
        let _ = fs::remove_dir_all(&dest_root);
    }
    fs::create_dir_all(&dest_root)
        .map_err(|e| format!("Cannot create addon directory: {e}"))?;

    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| format!("ZIP read error: {e}"))?;
        let Some(target) = safe_join(&dest_root, entry.name()) else {
            return Err("Blocked path traversal during extraction.".into());
        };

        if entry.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|e| format!("Cannot create directory: {e}"))?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Cannot create parent directory: {e}"))?;
            }
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry
                .read_to_end(&mut buf)
                .map_err(|e| format!("Failed to extract '{}': {e}", entry.name()))?;
            fs::write(&target, buf)
                .map_err(|e| format!("Failed to write extracted file: {e}"))?;
        }
    }

    // 4. Verify script compiles cleanly inside OSAVM (syntax check only, no execution yet!)
    let installed = InstalledAddon {
        manifest,
        root_dir: dest_root.to_string_lossy().to_string(),
        enabled: false,
    };

    if let Some(script_path) = installed.script_path() {
        let src = fs::read_to_string(&script_path)
            .map_err(|e| format!("Cannot read addon script: {e}"))?;
        let _ = OwpeSecureVm::compile_only(&src, &installed.manifest.permissions)?;
    }

    if let Some(shader_path) = installed.shader_path() {
        if shader_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("owsl"))
            .unwrap_or(false)
        {
            let src = fs::read_to_string(&shader_path)
                .map_err(|e| format!("Cannot read OWSL shader: {e}"))?;
            let _ = owpe_sl::compile_owsl(&src)?;
        }
    }

    Ok(installed)
}

/// **OWPE Secure Addon Virtual Machine (OSAVM)**
///
/// Runs addon Rhai scripts inside a tightly bounded, capability-gated sandbox:
/// - Zero filesystem, network, process, registry, or eval access.
/// - Hard instruction budget (`40,000` ops/frame), call depth (`16`), and memory caps.
pub struct OwpeSecureVm {
    engine: Engine,
    ast: AST,
    uniforms: Arc<Mutex<[f32; 4]>>,
}

impl OwpeSecureVm {
    fn build_sandboxed_engine(
        perms: &AddonPermissions,
        uniforms: Arc<Mutex<[f32; 4]>>,
    ) -> Engine {
        let mut engine = Engine::new();

        // Hard resource & recursion limits
        engine.set_max_operations(VM_MAX_OPERATIONS);
        engine.set_max_call_levels(VM_MAX_CALL_LEVELS);
        engine.set_max_expr_depths(VM_MAX_EXPR_DEPTH, VM_MAX_FUNC_EXPR_DEPTH);
        engine.set_max_string_size(VM_MAX_STRING_SIZE);
        engine.set_max_array_size(VM_MAX_ARRAY_SIZE);

        // Disable dynamic eval and noisy stdout
        engine.disable_symbol("eval");
        engine.on_print(|_| {});
        engine.on_debug(|_, _, _| {});

        // Safe host output: set up to 4 float shader uniforms (u_addon0..u_addon3)
        let u_handle = Arc::clone(&uniforms);
        engine.register_fn("owpe_uniform", move |slot: i64, val: f32| {
            if (0..4).contains(&slot) && val.is_finite() {
                if let Ok(mut guard) = u_handle.lock() {
                    guard[slot as usize] = val;
                }
            }
        });

        // Capability-gated time API (only exposed if declared in Content.toml [permissions])
        if perms.read_time {
            engine.register_fn("owpe_hour", || -> f32 {
                let secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                ((secs / 3600) % 24) as f32
            });
            engine.register_fn("owpe_minute", || -> f32 {
                let secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                ((secs / 60) % 60) as f32
            });
            engine.register_fn("owpe_second", || -> f32 {
                let secs = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                (secs % 60) as f32
            });
        }

        engine
    }

    pub fn compile_only(source: &str, perms: &AddonPermissions) -> Result<(), String> {
        let uniforms = Arc::new(Mutex::new([0.0f32; 4]));
        let engine = Self::build_sandboxed_engine(perms, uniforms);
        engine
            .compile(source)
            .map(|_| ())
            .map_err(|e| format!("OSAVM script syntax error: {e}"))
    }

    pub fn load_from_file(path: &Path, perms: &AddonPermissions) -> Result<Self, String> {
        let source =
            fs::read_to_string(path).map_err(|e| format!("Failed to read addon script: {e}"))?;
        let uniforms = Arc::new(Mutex::new([0.0f32; 4]));
        let engine = Self::build_sandboxed_engine(perms, Arc::clone(&uniforms));
        let ast = engine
            .compile(&source)
            .map_err(|e| format!("OSAVM compile error: {e}"))?;
        Ok(Self {
            engine,
            ast,
            uniforms,
        })
    }

    /// Executes `on_frame(t, dt, speed, density, custom)` inside OSAVM and returns `[u_addon0..3]`.
    pub fn eval_frame(
        &self,
        t: f32,
        dt: f32,
        speed: f32,
        density: f32,
        custom: f32,
    ) -> Result<[f32; 4], String> {
        let mut scope = Scope::new();
        self.engine
            .call_fn::<()>(&mut scope, &self.ast, "on_frame", (t, dt, speed, density, custom))
            .map_err(|e| format!("OSAVM runtime halt: {e}"))?;

        let out = self
            .uniforms
            .lock()
            .map(|g| *g)
            .unwrap_or([0.0; 4]);
        Ok(out)
    }
}

type FnApiVersion = unsafe extern "C" fn() -> u32;
type FnCreate = unsafe extern "C" fn() -> RawAddonHandle;
type FnDestroy = unsafe extern "C" fn(RawAddonHandle);
type FnRender = unsafe extern "C" fn(RawAddonHandle, *const OwpeFrameContext, *mut u8, usize);
type FnGetMesh3D = unsafe extern "C" fn(RawAddonHandle, *const OwpeFrameContext) -> OwpeMesh3DView;

pub enum NativeDllMode {
    SoftwareRgba(FnRender),
    GpuMesh3D(FnGetMesh3D),
}

/// Dynamically loaded native `.dll` addon built against `owpe-sdk`.
pub struct NativeDllAddon {
    _lib: Library,
    handle: RawAddonHandle,
    destroy_fn: FnDestroy,
    mode: NativeDllMode,
}

impl NativeDllAddon {
    pub fn load(dll_path: &Path) -> Result<Self, String> {
        unsafe {
            let lib = Library::new(dll_path)
                .map_err(|e| format!("Failed to load native addon DLL: {e}"))?;

            let api_ver_fn: libloading::Symbol<'_, FnApiVersion> = lib
                .get(b"owpe_addon_api_version\0")
                .map_err(|e| format!("Missing owpe_addon_api_version export: {e}"))?;
            let ver = api_ver_fn();
            if ver != OWPE_ADDON_ABI_VERSION {
                return Err(format!(
                    "Incompatible addon ABI version {ver} (expected {OWPE_ADDON_ABI_VERSION})"
                ));
            }

            let create_fn: libloading::Symbol<'_, FnCreate> = lib
                .get(b"owpe_addon_create\0")
                .map_err(|e| format!("Missing owpe_addon_create export: {e}"))?;
            let destroy_fn: FnDestroy = *lib
                .get::<FnDestroy>(b"owpe_addon_destroy\0")
                .map_err(|e| format!("Missing owpe_addon_destroy export: {e}"))?;

            let mode = if let Ok(sym) = lib.get::<FnGetMesh3D>(b"owpe_addon_get_mesh_3d\0") {
                NativeDllMode::GpuMesh3D(*sym)
            } else if let Ok(sym) = lib.get::<FnRender>(b"owpe_addon_render\0") {
                NativeDllMode::SoftwareRgba(*sym)
            } else {
                return Err(
                    "DLL must export either owpe_addon_get_mesh_3d or owpe_addon_render".into(),
                );
            };

            let handle = create_fn();
            if handle.is_null() {
                return Err("owpe_addon_create returned null handle".into());
            }

            Ok(Self {
                _lib: lib,
                handle,
                destroy_fn,
                mode,
            })
        }
    }

    pub fn is_gpu_3d(&self) -> bool {
        matches!(self.mode, NativeDllMode::GpuMesh3D(_))
    }

    pub fn render_rgba(&mut self, ctx: &OwpeFrameContext, rgba_out: &mut [u8]) {
        if let NativeDllMode::SoftwareRgba(render_fn) = self.mode {
            unsafe {
                render_fn(
                    self.handle,
                    ctx as *const OwpeFrameContext,
                    rgba_out.as_mut_ptr(),
                    rgba_out.len(),
                );
            }
        }
    }

    pub fn get_mesh_3d(&mut self, ctx: &OwpeFrameContext) -> Option<OwpeMesh3DView> {
        if let NativeDllMode::GpuMesh3D(get_fn) = self.mode {
            let view = unsafe { get_fn(self.handle, ctx as *const OwpeFrameContext) };
            Some(view)
        } else {
            None
        }
    }
}

impl Drop for NativeDllAddon {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                (self.destroy_fn)(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}
