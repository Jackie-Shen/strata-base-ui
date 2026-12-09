//! Windows 集成：单实例、窗口唤起、登录自启、原生目录选择。

use std::path::PathBuf;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};

#[cfg(windows)]
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::CreateMutexW;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
};

const MUTEX: &str = "Local\\StrataBaseUI.SingleInstance";
const WINDOW_TITLE: &str = "Strata · 本地推理控制台";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "StrataBaseUI";

/// 返回 true 表示本进程是唯一实例；false 表示已有实例并已尝试唤起。
pub fn ensure_single_instance() -> bool {
    #[cfg(windows)]
    unsafe {
        let name = wide(MUTEX);
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if handle.is_null() {
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            show_main_window();
            return false;
        }
        // 句柄随进程存活，故意不关闭。
        true
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub fn show_main_window() {
    #[cfg(windows)]
    unsafe {
        let title = wide(WINDOW_TITLE);
        let mut hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            let fallback = wide("Strata · 本地推理控制台");
            hwnd = FindWindowW(std::ptr::null(), fallback.as_ptr());
        }
        if !hwnd.is_null() {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            } else {
                ShowWindow(hwnd, SW_SHOW);
            }
            SetForegroundWindow(hwnd);
        }
    }
}

pub fn set_app_user_model_id() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

        SetCurrentProcessExplicitAppUserModelID(wide("Strata.Desktop").as_ptr());
    }
}

pub fn set_taskbar_icon(window: &dyn iced::window::Window) {
    #[cfg(windows)]
    {
        use raw_window_handle::RawWindowHandle;
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON,
            SM_CXSMICON, SM_CYICON, SM_CYSMICON, SendMessageW, WM_SETICON,
        };

        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            if module.is_null() {
                return;
            }
            // The resource is shared for the lifetime of the process.
            for (kind, width, height) in [
                (ICON_BIG, SM_CXICON, SM_CYICON),
                (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
            ] {
                let icon = LoadImageW(
                    module,
                    std::ptr::without_provenance(1),
                    IMAGE_ICON,
                    GetSystemMetrics(width),
                    GetSystemMetrics(height),
                    LR_SHARED,
                );
                if !icon.is_null() {
                    SendMessageW(handle.hwnd.get() as _, WM_SETICON, kind as _, icon as _);
                }
            }
        }
    }
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(RUN_KEY)
        .map_err(|error| error.to_string())?;
    if enabled {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let value = format!("\"{}\" --tray", exe.display());
        key.set_value(RUN_VALUE, &value)
            .map_err(|error| error.to_string())
    } else {
        let _ = key.delete_value(RUN_VALUE);
        Ok(())
    }
}

pub fn autostart_enabled() -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Some(value) = hkcu
        .open_subkey_with_flags(RUN_KEY, KEY_READ)
        .ok()
        .and_then(|key| key.get_value::<String, _>(RUN_VALUE).ok())
    else {
        return false;
    };
    if value.trim().is_empty() {
        return false;
    }
    // 自启项必须指向当前可执行文件；F5/调试版留下的旧路径不应显示为已启用。
    std::env::current_exe()
        .ok()
        .map(|exe| exe.to_string_lossy().to_lowercase())
        .is_some_and(|exe| value.to_lowercase().contains(&exe))
}

pub fn read_autostart_value() -> Option<String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey_with_flags(RUN_KEY, KEY_READ)
        .ok()
        .and_then(|key| key.get_value::<String, _>(RUN_VALUE).ok())
}

pub fn ensure_run_key() -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.create_subkey(RUN_KEY)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub fn current_exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn open_url(url: &str) {
    let _ = open::that(url);
}

pub fn reveal_path(path: &str) {
    let _ = open::that(path);
}

pub async fn pick_folder(current: String) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new();
        let path = PathBuf::from(&current);
        if path.is_dir() {
            dialog = dialog.set_directory(path);
        }
        dialog
            .pick_folder()
            .map(|path| path.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

pub async fn pick_gguf(current: String) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new()
            .add_filter("GGUF", &["gguf"])
            .add_filter("所有文件", &["*"]);
        let path = PathBuf::from(&current);
        if let Some(parent) = path.parent().filter(|parent| parent.is_dir()) {
            dialog = dialog.set_directory(parent);
        }
        dialog
            .pick_file()
            .map(|path| path.to_string_lossy().to_string())
    })
    .await
    .ok()
    .flatten()
}

/// 检查目录可写（创建并删除一个临时文件）。
pub fn check_writable(dir: &str) -> Result<(), String> {
    let path = PathBuf::from(dir);
    std::fs::create_dir_all(&path).map_err(|error| format!("无法创建目录：{error}"))?;
    let probe = path.join(".strata-base-ui-write-probe");
    std::fs::write(&probe, b"probe").map_err(|error| format!("目录不可写：{error}"))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 本机首选 IPv4 地址；用 UDP connect 仅让系统选路，不发送任何数据。
pub fn lan_ipv4() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let address = socket.local_addr().ok()?;
    let ip = address.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip.to_string())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn autostart_roundtrip() {
        // 测试会写真实 HKCU；结束后必须恢复原值，不能把用户的自启项留成测试 exe。
        let before = super::read_autostart_value();
        super::set_autostart(true).expect("enable autostart");
        assert!(super::autostart_enabled());
        super::set_autostart(false).expect("disable autostart");
        assert!(!super::autostart_enabled());

        let hkcu = winreg::RegKey::predef(super::HKEY_CURRENT_USER);
        let (key, _) = hkcu.create_subkey(super::RUN_KEY).expect("run key");
        match before {
            Some(value) => {
                key.set_value(super::RUN_VALUE, &value).expect("restore");
            }
            None => {
                let _ = key.delete_value(super::RUN_VALUE);
            }
        }
    }
}
