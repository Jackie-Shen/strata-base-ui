//! 本机硬件快照：不依赖 Strata 运行时，启动前也能显示内存与显卡容量。

const GIB: f32 = 1024.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone, Default)]
pub struct LocalHardware {
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub vram_total_gb: f32,
    pub gpu: String,
}

/// 读取整机内存与独立显卡容量。任何一项失败都返回 0，不影响界面其他部分。
pub fn sample() -> LocalHardware {
    let (ram_used_gb, ram_total_gb) = ram_usage().unwrap_or((0.0, 0.0));
    let (vram_total_gb, gpu) = gpu_usage().unwrap_or((0.0, String::new()));
    LocalHardware {
        ram_used_gb,
        ram_total_gb,
        vram_total_gb,
        gpu,
    }
}

/// 只刷新内存占用；用于空闲时低频更新。
pub fn ram_usage() -> Option<(f32, f32)> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..std::mem::zeroed()
        };
        if GlobalMemoryStatusEx(&mut status) == 0 {
            return None;
        }
        let total = status.ullTotalPhys as f32 / GIB;
        let used = (status.ullTotalPhys.saturating_sub(status.ullAvailPhys)) as f32 / GIB;
        (total > 0.0).then_some((used, total))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// 从显示适配器注册表项读取容量最大的独立显卡。
fn gpu_usage() -> Option<(f32, String)> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};

        const DISPLAY_CLASS: &str =
            r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let class = hklm.open_subkey_with_flags(DISPLAY_CLASS, KEY_READ).ok()?;

        let mut best = 0u64;
        let mut best_name = String::new();
        for name in class.enum_keys().flatten() {
            if name.len() != 4 || !name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let Ok(adapter) = class.open_subkey_with_flags(&name, KEY_READ) else {
                continue;
            };
            let desc = adapter
                .get_value::<String, _>("DriverDesc")
                .unwrap_or_default();
            if desc.is_empty() || desc.starts_with("Microsoft") {
                continue;
            }
            let bytes = adapter_memory(&adapter);
            if bytes > best {
                best = bytes;
                best_name = desc;
            }
        }

        if best > 0 {
            Some((best as f32 / GIB, best_name))
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
fn adapter_memory(adapter: &winreg::RegKey) -> u64 {
    if let Ok(bytes) = adapter.get_value::<u64, _>("HardwareInformation.qwMemorySize") {
        return bytes;
    }
    // 旧驱动只有 4/8 字节的 REG_BINARY。
    let Ok(raw) = adapter.get_raw_value("HardwareInformation.MemorySize") else {
        return 0;
    };
    match raw.bytes.len() {
        8 => u64::from_le_bytes(raw.bytes[..8].try_into().unwrap_or_default()),
        4 => u32::from_le_bytes(raw.bytes[..4].try_into().unwrap_or_default()) as u64,
        _ => 0,
    }
}
