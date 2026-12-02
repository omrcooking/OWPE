//! # `owpe-sdk`
//!
//! Official Rust SDK for authoring native `.dll` addons for **OWPE (Open Wallpaper Engine)**.
//!
//! ## Quick Start
//!
//! 1. Create a `cdylib` crate depending on `owpe-sdk`.
//! 2. Implement [`OwpeAddon`] for your struct.
//! 3. Export the C ABI entrypoints with [`export_owpe_addon!`].
//! 4. Package `Content.toml` + `Content/<your_addon>.dll` into `<your_addon>.owpe` (ZIP).

use std::ffi::c_void;

/// Stable ABI version checked by OWPE before instantiating any native `.dll` addon.
pub const OWPE_ADDON_ABI_VERSION: u32 = 1;

/// Per-frame context passed from OWPE into native `.dll` addons.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct OwpeFrameContext {
    /// Output framebuffer width in pixels.
    pub width: u32,
    /// Output framebuffer height in pixels.
    pub height: u32,
    /// Accumulated simulation time in seconds (scaled by `speed`).
    pub time: f32,
    /// Frame delta time in seconds.
    pub dt: f32,
    /// Motion speed parameter (`0.1..=2.5`).
    pub speed: f32,
    /// Density / detail parameter (`0.1..=1.0`).
    pub density: f32,
    /// Custom addon parameter defined in `Content.toml` `[[params]]`.
    pub custom: f32,
    /// Selected studio palette index (`0=charcoal, 1=paper, 2=slate, 3=amber, 4=moss`).
    pub palette: u32,
    /// Normalized desktop cursor X position relative to the target monitor (`0.0..=1.0`).
    pub mouse_x: f32,
    /// Normalized desktop cursor Y position relative to the target monitor (`0.0..=1.0`).
    pub mouse_y: f32,
    /// `1` if the left mouse button is currently pressed, `0` otherwise.
    pub mouse_down: u32,
    /// Optional UTF-8 path to a user-selected asset (e.g. `.obj` 3D model). Null if unset.
    pub asset_path_ptr: *const u8,
    /// Byte length of `asset_path_ptr`.
    pub asset_path_len: usize,
}

impl OwpeFrameContext {
    /// Safely decodes the optional user-selected asset path (e.g. a `.obj` 3D model path).
    pub fn asset_path(&self) -> Option<&str> {
        if self.asset_path_ptr.is_null() || self.asset_path_len == 0 {
            return None;
        }
        // SAFETY: OWPE guarantees `asset_path_ptr` points to valid UTF-8 for `asset_path_len` bytes
        // for the duration of `render`.
        let bytes = unsafe { std::slice::from_raw_parts(self.asset_path_ptr, self.asset_path_len) };
        std::str::from_utf8(bytes).ok()
    }
}

/// Trait implemented by every native Rust OWPE `.dll` addon.
pub trait OwpeAddon: Send + 'static {
    /// Creates a new addon instance when loaded by OWPE.
    fn new() -> Self;

    /// Renders a single frame into `rgba_out` (`width * height * 4` bytes, RGBA8 unorm).
    fn render(&mut self, ctx: &OwpeFrameContext, rgba_out: &mut [u8]);
}

/// Exports the C-ABI symbols required by OWPE's native `.owpe` loader.
#[macro_export]
macro_rules! export_owpe_addon {
    ($addon_ty:ty) => {
        #[no_mangle]
        pub extern "C" fn owpe_addon_api_version() -> u32 {
            $crate::OWPE_ADDON_ABI_VERSION
        }

        #[no_mangle]
        pub extern "C" fn owpe_addon_create() -> *mut std::ffi::c_void {
            let instance = Box::new(<$addon_ty as $crate::OwpeAddon>::new());
            Box::into_raw(instance) as *mut std::ffi::c_void
        }

        #[no_mangle]
        pub unsafe extern "C" fn owpe_addon_destroy(ptr: *mut std::ffi::c_void) {
            if !ptr.is_null() {
                drop(Box::from_raw(ptr as *mut $addon_ty));
            }
        }

        #[no_mangle]
        pub unsafe extern "C" fn owpe_addon_render(
            ptr: *mut std::ffi::c_void,
            ctx: *const $crate::OwpeFrameContext,
            out_rgba: *mut u8,
            out_len: usize,
        ) {
            if ptr.is_null() || ctx.is_null() || out_rgba.is_null() {
                return;
            }
            let addon = &mut *(ptr as *mut $addon_ty);
            let frame_ctx = &*ctx;
            let expected = (frame_ctx.width as usize)
                .saturating_mul(frame_ctx.height as usize)
                .saturating_mul(4);
            if out_len < expected {
                return;
            }
            let buf = std::slice::from_raw_parts_mut(out_rgba, expected);
            <$addon_ty as $crate::OwpeAddon>::render(addon, frame_ctx, buf);
        }
    };
}

/// Helper alias for opaque native addon handles.
pub type RawAddonHandle = *mut c_void;

/// Interleaved 3D vertex layout uploaded directly into DirectX 12 GPU vertex buffers (`24` bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct OwpeVertex3D {
    /// Local-space XYZ position.
    pub pos: [f32; 3],
    /// Smooth unit-length XYZ normal.
    pub normal: [f32; 3],
}

/// Borrowed view of a 3D triangle mesh returned by a native GPU-3D addon.
///
/// OWPE uploads the vertex and index buffers to DirectX 12 only when `revision` changes.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct OwpeMesh3DView {
    pub vertices_ptr: *const OwpeVertex3D,
    pub vertex_count: u32,
    pub indices_ptr: *const u32,
    pub index_count: u32,
    pub revision: u64,
}

impl Default for OwpeMesh3DView {
    fn default() -> Self {
        Self {
            vertices_ptr: std::ptr::null(),
            vertex_count: 0,
            indices_ptr: std::ptr::null(),
            index_count: 0,
            revision: 0,
        }
    }
}

/// Trait implemented by native Rust GPU-3D addons that supply 3D geometry to OWPE's DirectX 12 pipeline.
pub trait Owpe3DAddon: Send + 'static {
    /// Creates a new 3D addon instance.
    fn new() -> Self;

    /// Updates internal state (e.g., loading a new `.obj` file) and returns the current mesh view.
    fn update_mesh(&mut self, ctx: &OwpeFrameContext) -> OwpeMesh3DView;
}

/// Exports the C-ABI symbols required by OWPE's hardware DirectX 12 3D addon loader.
#[macro_export]
macro_rules! export_owpe_3d_addon {
    ($addon_ty:ty) => {
        #[no_mangle]
        pub extern "C" fn owpe_addon_api_version() -> u32 {
            $crate::OWPE_ADDON_ABI_VERSION
        }

        #[no_mangle]
        pub extern "C" fn owpe_addon_create() -> *mut std::ffi::c_void {
            let instance = Box::new(<$addon_ty as $crate::Owpe3DAddon>::new());
            Box::into_raw(instance) as *mut std::ffi::c_void
        }

        #[no_mangle]
        pub unsafe extern "C" fn owpe_addon_destroy(ptr: *mut std::ffi::c_void) {
            if !ptr.is_null() {
                drop(Box::from_raw(ptr as *mut $addon_ty));
            }
        }

        #[no_mangle]
        pub unsafe extern "C" fn owpe_addon_get_mesh_3d(
            ptr: *mut std::ffi::c_void,
            ctx: *const $crate::OwpeFrameContext,
        ) -> $crate::OwpeMesh3DView {
            if ptr.is_null() || ctx.is_null() {
                return $crate::OwpeMesh3DView::default();
            }
            let addon = &mut *(ptr as *mut $addon_ty);
            let frame_ctx = &*ctx;
            <$addon_ty as $crate::Owpe3DAddon>::update_mesh(addon, frame_ctx)
        }
    };
}
