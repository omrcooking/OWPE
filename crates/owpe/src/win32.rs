use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::Once;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MapWindowPoints, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowExW,
    FindWindowW, GetClassNameW, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowRect,
    PeekMessageW, RegisterClassW, SendMessageTimeoutW, SetForegroundWindow, SetParent,
    SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage, CS_OWNDC, HWND_BOTTOM, MSG,
    PM_REMOVE, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    SMTO_NORMAL, SPIF_SENDCHANGE, SPI_SETDESKWALLPAPER, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, WM_ERASEBKGND, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_VISIBLE,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: String,
    pub index: usize,
    pub name: String,
    pub primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct VirtualDesktopBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn get_virtual_desktop_bounds() -> VirtualDesktopBounds {
    unsafe {
        VirtualDesktopBounds {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        }
    }
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut monitors: Vec<MonitorInfo> = Vec::new();

    unsafe extern "system" fn callback(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = &mut *(data.0 as *mut Vec<MonitorInfo>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;

        if GetMonitorInfoW(hmonitor, &mut info.monitorInfo as *mut _ as *mut _).as_bool() {
            let rc = info.monitorInfo.rcMonitor;
            let primary = (info.monitorInfo.dwFlags & 1) != 0;
            let raw_name = &info.szDevice;
            let len = raw_name.iter().position(|&c| c == 0).unwrap_or(raw_name.len());
            let device = String::from_utf16_lossy(&raw_name[..len]);
            let clean_name = device.trim_start_matches("\\\\.\\").to_string();
            let idx = list.len() + 1;

            list.push(MonitorInfo {
                id: format!("monitor-{}", idx),
                index: idx,
                name: if clean_name.is_empty() {
                    format!("DISPLAY{}", idx)
                } else {
                    clean_name
                },
                primary,
                x: rc.left,
                y: rc.top,
                width: (rc.right - rc.left).max(1),
                height: (rc.bottom - rc.top).max(1),
            });
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(callback),
            LPARAM(&mut monitors as *mut _ as isize),
        );
    }

    monitors.sort_by(|a, b| b.primary.cmp(&a.primary).then(a.x.cmp(&b.x)));
    for (i, m) in monitors.iter_mut().enumerate() {
        m.index = i + 1;
        m.id = format!("monitor-{}", i + 1);
    }

    monitors
}

/// Locates the Windows desktop WorkerW host behind desktop icons.
pub fn find_worker_w() -> Option<HWND> {
    unsafe {
        let progman_cls = to_wide("Progman");
        let progman = FindWindowW(PCWSTR(progman_cls.as_ptr()), PCWSTR::null()).ok()?;
        if progman.0.is_null() {
            return None;
        }

        let mut result: usize = 0;
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0x0000_000D),
            LPARAM(0x0000_0001),
            SMTO_NORMAL,
            1000,
            Some(&mut result),
        );
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0),
            LPARAM(0),
            SMTO_NORMAL,
            1000,
            Some(&mut result),
        );

        let mut worker_w = HWND::default();
        unsafe extern "system" fn enum_proc(top_handle: HWND, lparam: LPARAM) -> BOOL {
            let shell_cls = to_wide("SHELLDLL_DefView");
            let worker_cls = to_wide("WorkerW");
            if let Ok(def_view) = FindWindowExW(
                Some(top_handle),
                None,
                PCWSTR(shell_cls.as_ptr()),
                PCWSTR::null(),
            ) {
                if !def_view.0.is_null() {
                    if let Ok(w) = FindWindowExW(
                        None,
                        Some(top_handle),
                        PCWSTR(worker_cls.as_ptr()),
                        PCWSTR::null(),
                    ) {
                        if !w.0.is_null() {
                            *(lparam.0 as *mut HWND) = w;
                            return BOOL(0);
                        }
                    }
                }
            }
            BOOL(1)
        }

        let _ = EnumWindows(
            Some(enum_proc),
            LPARAM(&mut worker_w as *mut HWND as isize),
        );

        if !worker_w.0.is_null() {
            return Some(worker_w);
        }

        let worker_cls = to_wide("WorkerW");
        if let Ok(child_worker) = FindWindowExW(
            Some(progman),
            None,
            PCWSTR(worker_cls.as_ptr()),
            PCWSTR::null(),
        ) {
            if !child_worker.0.is_null() {
                return Some(child_worker);
            }
        }

        Some(progman)
    }
}

static REGISTER_CLASS: Once = Once::new();
const HOST_CLASS_NAME: &str = "OWPE_DX12_WALLPAPER_HOST";

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Creates a lightweight native Win32 borderless window parented directly inside WorkerW.
/// Uses `WS_EX_NOREDIRECTIONBITMAP` (ideal for DX12 flip-model and Vulkan swapchains).
pub fn create_worker_host_window(x: i32, y: i32, width: i32, height: i32) -> Result<HWND, String> {
    create_worker_host_window_ex(x, y, width, height, true)
}

/// Creates a WorkerW host window with a standard DWM redirection surface (`CS_OWNDC`, without
/// `WS_EX_NOREDIRECTIONBITMAP`), required for DX11 bitblt swapchains and WGL OpenGL `SwapBuffers`.
pub fn create_worker_host_window_legacy(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<HWND, String> {
    create_worker_host_window_ex(x, y, width, height, false)
}

fn create_worker_host_window_ex(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    no_redirection_bitmap: bool,
) -> Result<HWND, String> {
    let worker = find_worker_w()
        .ok_or_else(|| "Could not locate Windows WorkerW desktop host".to_string())?;

    let class_w = to_wide(HOST_CLASS_NAME);
    let title_w = to_wide("OWPE Wallpaper Host");

    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)
            .map_err(|e| format!("GetModuleHandleW failed: {e}"))?
            .into();

        REGISTER_CLASS.call_once(|| {
            let wc = WNDCLASSW {
                style: CS_OWNDC,
                lpfnWndProc: Some(host_wnd_proc),
                hInstance: hinstance,
                lpszClassName: PCWSTR(class_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });

        let mut pt = POINT { x, y };
        let _ = MapWindowPoints(None, Some(worker), std::slice::from_mut(&mut pt));

        let ex_style = if no_redirection_bitmap {
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP
        } else {
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
        };

        let hwnd = CreateWindowExW(
            ex_style,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
            pt.x,
            pt.y,
            width.max(1),
            height.max(1),
            Some(worker),
            None,
            Some(hinstance),
            None,
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        let _ = SetParent(hwnd, Some(worker));
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            pt.x,
            pt.y,
            width.max(1),
            height.max(1),
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        Ok(hwnd)
    }
}

pub fn destroy_worker_host_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = SetParent(hwnd, None);
        let _ = DestroyWindow(hwnd);
    }
}

pub fn pump_thread_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn refresh_desktop_wallpaper() {
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, None, SPIF_SENDCHANGE);
    }
}

pub struct SingleInstanceGuard(HANDLE);

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Acquires a per-user Windows named mutex so only one `owpe.exe` can run at a time.
/// Returns `None` if another instance is already running (after bringing it to the foreground).
pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
    let name = to_wide("Local\\OWPE_SingleInstance_Mutex_v1");
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            set_studio_window_visible(true);
            return None;
        }
        Some(SingleInstanceGuard(handle))
    }
}

pub fn set_studio_window_visible(visible: bool) {
    let title = to_wide("OWPE — Open Wallpaper Engine");
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
            if !hwnd.0.is_null() {
                if visible {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let _ = SetForegroundWindow(hwnd);
                } else {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }
}

/// Returns normalized desktop cursor coordinates `(0..1, 0..1)` relative to a monitor rect,
/// plus whether the left mouse button is pressed.
pub fn get_cursor_normalized(x: i32, y: i32, width: i32, height: i32) -> (f32, f32, bool) {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            let nx = ((pt.x - x) as f32 / width.max(1) as f32).clamp(0.0, 1.0);
            let ny = ((pt.y - y) as f32 / height.max(1) as f32).clamp(0.0, 1.0);
            let down = (GetAsyncKeyState(i32::from(VK_LBUTTON.0)) as u16 & 0x8000) != 0;
            return (nx, ny, down);
        }
    }
    (0.5, 0.5, false)
}

pub fn is_fullscreen_app_active() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }

        // Never pause when the desktop, taskbar, or our own wallpaper host is focused
        let mut cls_buf = [0u16; 128];
        let len = GetClassNameW(fg, &mut cls_buf) as usize;
        if len > 0 {
            let cls = String::from_utf16_lossy(&cls_buf[..len]);
            if matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "NotifyIconOverflowWindow"
                    | HOST_CLASS_NAME
            ) {
                return false;
            }
        }

        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE {
                return true;
            }
        }

        let mut fg_rect = RECT::default();
        if GetWindowRect(fg, &mut fg_rect).is_err() {
            return false;
        }

        let monitors = enumerate_monitors();
        for m in monitors {
            let covers_x = fg_rect.left <= m.x && fg_rect.right >= m.x + m.width;
            let covers_y = fg_rect.top <= m.y && fg_rect.bottom >= m.y + m.height;
            if covers_x && covers_y {
                return true;
            }
        }
    }

    false
}

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APP_REG_NAME: &str = "OWPE";

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let subkey = to_wide(RUN_KEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }

        let name = to_wide(APP_REG_NAME);
        let mut size: u32 = 0;
        let exists = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    unsafe {
        let subkey = to_wide(RUN_KEY);
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("Failed to open Run registry key: {e}"))?;

        let name = to_wide(APP_REG_NAME);
        let res = if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Cannot resolve executable path: {e}"))?;
            let cmd = format!("\"{}\" --minimized", exe.display());
            let wide = to_wide(&cmd);
            let bytes: &[u8] =
                std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("Failed to write autostart value: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        res
    }
}
