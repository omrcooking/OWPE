use std::fs;
use std::io::{Cursor, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\OWPE";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const APP_VERSION: &str = "0.1.0";

static EMBEDDED_PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/embedded_payload.zip"));

#[derive(Clone, Debug)]
pub struct InstallOptions {
    pub install_dir: PathBuf,
    pub install_studio: bool,
    pub desktop_shortcuts: bool,
    pub start_menu_shortcuts: bool,
    pub start_with_windows: bool,
}

impl Default for InstallOptions {
    fn default() -> Self {
        let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
        Self {
            install_dir: base.join("Programs").join("OWPE"),
            install_studio: true,
            desktop_shortcuts: true,
            start_menu_shortcuts: true,
            start_with_windows: false,
        }
    }
}

pub fn has_embedded_payload() -> bool {
    !EMBEDDED_PAYLOAD.is_empty()
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn reg_set_sz(hkey: HKEY, name: &str, value: &str) {
    let n = to_wide(name);
    let v = to_wide(value);
    let bytes = unsafe { std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), v.len() * 2) };
    unsafe {
        let _ = RegSetValueExW(hkey, PCWSTR(n.as_ptr()), Some(0), REG_SZ, Some(bytes));
    }
}

fn create_shortcut(lnk_path: &Path, target: &Path, work_dir: &Path, desc: &str) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Create shortcut dir failed: {e}"))?;
    }
    let esc = |p: &Path| p.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $s = $ws.CreateShortcut('{}'); \
         $s.TargetPath = '{}'; \
         $s.WorkingDirectory = '{}'; \
         $s.IconLocation = '{},0'; \
         $s.Description = '{}'; \
         $s.Save()",
        esc(lnk_path),
        esc(target),
        esc(work_dir),
        esc(target),
        desc.replace('\'', "''")
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("PowerShell shortcut creation failed: {e}"))?;
    if !status.success() {
        return Err(format!("Shortcut creation failed for {}", lnk_path.display()));
    }
    Ok(())
}

fn stop_running_apps() {
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "owpe.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "owpe-studio.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    std::thread::sleep(std::time::Duration::from_millis(250));
}

fn find_sibling_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("owpe.exe").is_file() {
                return Some(dir.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let rel = cwd.join("target").join("release");
        if rel.join("owpe.exe").is_file() {
            return Some(rel);
        }
    }
    None
}

pub fn run_install<F>(opts: &InstallOptions, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(f32, &str),
{
    on_progress(0.05, "Stopping running OWPE instances...");
    stop_running_apps();

    let dir = &opts.install_dir;
    on_progress(0.12, "Creating installation directory...");
    fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;

    if has_embedded_payload() {
        on_progress(0.22, "Extracting embedded OWPE package...");
        let reader = Cursor::new(EMBEDDED_PAYLOAD);
        let mut archive =
            zip::ZipArchive::new(reader).map_err(|e| format!("Corrupt embedded payload: {e}"))?;
        let total = archive.len().max(1);
        for i in 0..archive.len() {
            let mut file = archive
                .by_index(i)
                .map_err(|e| format!("ZIP entry error: {e}"))?;
            let name = file.name().replace('\\', "/");
            if !opts.install_studio && name.eq_ignore_ascii_case("owpe-studio.exe") {
                continue;
            }
            if name.contains("..") {
                continue;
            }
            let out_path = dir.join(&name);
            if file.is_dir() {
                let _ = fs::create_dir_all(&out_path);
                continue;
            }
            if let Some(p) = out_path.parent() {
                let _ = fs::create_dir_all(p);
            }
            let mut buf = Vec::with_capacity(file.size() as usize);
            file.read_to_end(&mut buf)
                .map_err(|e| format!("Failed reading {name}: {e}"))?;
            fs::write(&out_path, &buf)
                .map_err(|e| format!("Failed writing {}: {e}", out_path.display()))?;

            let frac = 0.22 + (i as f32 / total as f32) * 0.48;
            on_progress(frac, &format!("Installing {name}..."));
        }
    } else {
        let src_dir = find_sibling_dir().ok_or_else(|| {
            "No embedded payload and could not find owpe.exe in target/release/ or beside setup."
                .to_string()
        })?;
        on_progress(0.30, "Copying owpe.exe...");
        fs::copy(src_dir.join("owpe.exe"), dir.join("owpe.exe"))
            .map_err(|e| format!("Failed copying owpe.exe: {e}"))?;
        if src_dir.join("owpe_3d.dll").is_file() {
            on_progress(0.45, "Copying owpe_3d.dll...");
            let _ = fs::copy(src_dir.join("owpe_3d.dll"), dir.join("owpe_3d.dll"));
        }
        if opts.install_studio && src_dir.join("owpe-studio.exe").is_file() {
            on_progress(0.58, "Copying owpe-studio.exe...");
            fs::copy(src_dir.join("owpe-studio.exe"), dir.join("owpe-studio.exe"))
                .map_err(|e| format!("Failed copying owpe-studio.exe: {e}"))?;
        }
    }

    // Copy uninstaller itself into install_dir
    on_progress(0.74, "Installing uninstaller...");
    let uninstaller_dest = dir.join("owpe-setup.exe");
    if let Ok(self_exe) = std::env::current_exe() {
        if self_exe != uninstaller_dest {
            let _ = fs::copy(&self_exe, &uninstaller_dest);
        }
    }

    let owpe_exe = dir.join("owpe.exe");
    let studio_exe = dir.join("owpe-studio.exe");

    // Shortcuts
    if opts.desktop_shortcuts {
        on_progress(0.80, "Creating Desktop shortcuts...");
        if let Some(desk) = dirs::desktop_dir() {
            let _ = create_shortcut(
                &desk.join("OWPE.lnk"),
                &owpe_exe,
                dir,
                "OWPE — Open Wallpaper Engine",
            );
            if opts.install_studio && studio_exe.is_file() {
                let _ = create_shortcut(
                    &desk.join("OWPE Studio.lnk"),
                    &studio_exe,
                    dir,
                    "OWPE Studio — 3D Wallpaper Authoring",
                );
            }
        }
    }

    if opts.start_menu_shortcuts {
        on_progress(0.86, "Creating Start Menu shortcuts...");
        if let Some(roaming) = dirs::config_dir() {
            let sm = roaming
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("OWPE");
            let _ = create_shortcut(&sm.join("OWPE.lnk"), &owpe_exe, dir, "OWPE — Open Wallpaper Engine");
            if opts.install_studio && studio_exe.is_file() {
                let _ = create_shortcut(
                    &sm.join("OWPE Studio.lnk"),
                    &studio_exe,
                    dir,
                    "OWPE Studio — 3D Wallpaper Authoring",
                );
            }
        }
    }

    // Windows Add/Remove Programs registration
    on_progress(0.92, "Registering in Windows Apps & Features...");
    unsafe {
        let sub = to_wide(UNINSTALL_KEY);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .is_ok()
        {
            reg_set_sz(hkey, "DisplayName", "OWPE — Open Wallpaper Engine");
            reg_set_sz(hkey, "DisplayVersion", APP_VERSION);
            reg_set_sz(hkey, "Publisher", "OWPE Contributors");
            reg_set_sz(hkey, "InstallLocation", &dir.to_string_lossy());
            reg_set_sz(hkey, "DisplayIcon", &format!("{},0", owpe_exe.display()));
            reg_set_sz(
                hkey,
                "UninstallString",
                &format!("\"{}\" --uninstall", uninstaller_dest.display()),
            );
            let _ = RegCloseKey(hkey);
        }
    }

    // Optional autostart
    if opts.start_with_windows {
        on_progress(0.96, "Enabling Windows startup...");
        unsafe {
            let sub = to_wide(RUN_KEY);
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_WRITE, &mut hkey)
                .is_ok()
            {
                reg_set_sz(hkey, "OWPE", &format!("\"{}\" --minimized", owpe_exe.display()));
                let _ = RegCloseKey(hkey);
            }
        }
    }

    on_progress(1.0, "Installation complete.");
    Ok(())
}

pub fn run_uninstall<F>(install_dir: &Path, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(f32, &str),
{
    on_progress(0.15, "Stopping OWPE processes...");
    stop_running_apps();

    on_progress(0.35, "Removing Desktop and Start Menu shortcuts...");
    if let Some(desk) = dirs::desktop_dir() {
        let _ = fs::remove_file(desk.join("OWPE.lnk"));
        let _ = fs::remove_file(desk.join("OWPE Studio.lnk"));
    }
    if let Some(roaming) = dirs::config_dir() {
        let sm = roaming
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("OWPE");
        let _ = fs::remove_dir_all(sm);
    }

    on_progress(0.60, "Removing Windows registry entries...");
    unsafe {
        let sub = to_wide(UNINSTALL_KEY);
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()));

        let run_sub = to_wide(RUN_KEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(run_sub.as_ptr()), Some(0), KEY_WRITE, &mut hkey)
            .is_ok()
        {
            let name = to_wide("OWPE");
            let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
            let _ = RegCloseKey(hkey);
        }
    }

    on_progress(0.85, "Removing installed binaries...");
    for fname in ["owpe.exe", "owpe-studio.exe", "owpe_3d.dll", "README.md", "LICENSE"] {
        let _ = fs::remove_file(install_dir.join(fname));
    }
    let _ = fs::remove_dir_all(install_dir.join("examples"));

    // Schedule self-cleanup of install_dir after uninstaller exits
    let dir_str = install_dir.to_string_lossy().to_string();
    let _ = Command::new("cmd")
        .args([
            "/C",
            &format!("ping 127.0.0.1 -n 2 > nul & rmdir /S /Q \"{dir_str}\""),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();

    on_progress(1.0, "OWPE has been uninstalled.");
    Ok(())
}
