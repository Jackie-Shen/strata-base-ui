//! 本地持久化：设置、配置草稿与运行配置副本。

use std::path::{Path, PathBuf};

use crate::model::{Profile, Settings};

pub fn app_dir() -> PathBuf {
    match crate::model::default_portable_root() {
        Some(root) => root.join("manager"),
        None => legacy_app_dir(),
    }
}

fn legacy_app_dir() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\Users".to_owned());
        format!("{home}\\AppData\\Local")
    });
    PathBuf::from(local).join("StrataBaseUI")
}

/// 固定使用程序目录下的 `cli` 作为配置/状态根目录。
pub fn portable_root() -> Option<PathBuf> {
    crate::model::default_portable_root()
}

pub fn ensure_dir() -> PathBuf {
    let dir = app_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn settings_path() -> PathBuf {
    app_dir().join("settings.json")
}

pub fn profiles_path() -> PathBuf {
    app_dir().join("profiles.json")
}

pub fn run_config_dir() -> PathBuf {
    let dir = app_dir().join("run-configs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn run_config_path(cli_profile: &str) -> PathBuf {
    run_config_dir().join(format!("{cli_profile}.json"))
}

pub fn load_settings() -> Option<Settings> {
    let bytes = std::fs::read(settings_path()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_settings(settings: &Settings) {
    if let Ok(bytes) = serde_json::to_vec_pretty(settings) {
        let _ = write_atomic(&settings_path(), &bytes);
    }
}

pub fn load_profiles() -> Option<Vec<Profile>> {
    let bytes = std::fs::read(profiles_path()).ok()?;
    let mut profiles: Vec<Profile> = serde_json::from_slice(&bytes).ok()?;
    if profiles.is_empty() {
        return None;
    }
    for profile in &mut profiles {
        if let Some(key) = read_secret(&secret_key(profile)) {
            profile.api_key = key;
        }
    }
    Some(profiles)
}

pub fn save_profiles(profiles: &mut [Profile]) {
    if let Ok(bytes) = serde_json::to_vec_pretty(profiles) {
        let _ = write_atomic(&profiles_path(), &bytes);
    }
    for profile in profiles {
        // Credential Manager 写入比普通文件慢得多；只同步真正改过的 API Key。
        if profile.key_dirty {
            write_secret(&secret_key(profile), profile.api_key.trim());
            profile.key_dirty = false;
        }
    }
}

pub fn remove_cli_profile(cli_profile: &str, profile_id: u64) {
    if !cli_profile.is_empty() {
        let dir = match portable_root() {
            Some(root) => root.join("profiles"),
            None => std::env::var("APPDATA")
                .map(|appdata| PathBuf::from(appdata).join("Strata").join("profiles"))
                .unwrap_or_default(),
        };
        if !dir.as_os_str().is_empty() {
            let _ = std::fs::remove_file(dir.join(format!("{cli_profile}.json")));
        }
    }
    let account = if cli_profile.trim().is_empty() {
        format!("profile-{profile_id}")
    } else {
        cli_profile.to_owned()
    };
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &account) {
        let _ = entry.delete_credential();
    }
}

const KEYRING_SERVICE: &str = "StrataBaseUI";

fn secret_key(profile: &Profile) -> String {
    if profile.cli_profile.trim().is_empty() {
        format!("profile-{}", profile.id)
    } else {
        profile.cli_profile.clone()
    }
}

fn read_secret(account: &str) -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, account).ok()?;
    let value = entry.get_password().ok()?;
    if value.is_empty() { None } else { Some(value) }
}

fn write_secret(account: &str, value: &str) {
    let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, account) else {
        return;
    };
    if value.trim().is_empty() {
        let _ = entry.delete_credential();
    } else {
        let _ = entry.set_password(value);
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    std::fs::rename(tmp, path)
}

pub fn write_json_atomic(path: &Path, value: &serde_json::Value) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    write_atomic(path, &bytes)
}

#[cfg(test)]
mod tests {
    #[test]
    fn keyring_roundtrip() {
        let account = "strata-base-ui-test-account";
        super::write_secret(account, "test-secret");
        assert_eq!(super::read_secret(account).as_deref(), Some("test-secret"));
        super::write_secret(account, "");
        assert!(super::read_secret(account).is_none());
    }
}
