//! 本地持久化：设置、配置草稿与运行配置副本。

use std::path::{Path, PathBuf};

use crate::model::{Profile, Settings};

pub const CLI_SETTINGS_FILE: &str = "manager/cli-settings.json";
const PORTABLE_DIRS: &[&str] = &[
    "models",
    "components",
    "install",
    "presets",
    "profiles",
    "runtime",
    "state",
    "roaming",
];

pub fn app_dir() -> PathBuf {
    crate::model::default_portable_root().join("manager")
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

pub fn prepare_cli_asset_paths(root: &Path, settings: &mut Settings) -> std::io::Result<()> {
    use serde_json::Value;
    use std::io::{Error, ErrorKind};

    fn read_object(path: &Path) -> std::io::Result<Option<serde_json::Map<String, Value>>> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        serde_json::from_slice(bytes)
            .map(Some)
            .map_err(|error| Error::new(ErrorKind::InvalidData, error))
    }

    let cli_settings_path = root.join(CLI_SETTINGS_FILE);
    let data_dir = root.to_string_lossy();
    let existing = read_object(&cli_settings_path)?;
    let migrating_legacy = existing.is_none();
    let mut cli_settings = match existing {
        Some(settings) => settings,
        None => read_object(&root.join("settings.json"))?.unwrap_or_default(),
    };
    let old_data_dir = cli_settings
        .get("data_dir")
        .and_then(Value::as_str)
        .filter(|dir| !dir.trim().is_empty());
    let mut migrated = settings.clone();
    if let Some(old) = old_data_dir {
        let old_models = Path::new(old).join("models");
        if crate::service::same_source(&settings.model_dir, &old_models.to_string_lossy())
            || (migrating_legacy && crate::service::same_source(&settings.model_dir, old))
        {
            migrated.model_dir.clear();
        }
        let old_components = Path::new(old).join("components");
        if crate::service::same_source(&settings.engine_dir, &old_components.to_string_lossy()) {
            migrated.engine_dir.clear();
        }
    }
    if migrating_legacy
        && std::env::var_os("LOCALAPPDATA").is_some_and(|local| {
            ["Strata", "StrataBaseUI"].iter().any(|app| {
                let path = Path::new(&local).join(app).join("components");
                crate::service::same_source(&settings.engine_dir, &path.to_string_lossy())
            })
        })
    {
        migrated.engine_dir.clear();
    }
    if migrated.model_dir != settings.model_dir || migrated.engine_dir != settings.engine_dir {
        let migrated_json = serde_json::to_value(&migrated)
            .map_err(|error| Error::new(ErrorKind::InvalidData, error))?;
        write_json_atomic(&root.join("manager/settings.json"), &migrated_json)?;
        *settings = migrated;
    }

    if cli_settings.get("data_dir").and_then(Value::as_str) != Some(data_dir.as_ref())
        || !cli_settings_path.is_file()
    {
        cli_settings.insert("data_dir".to_owned(), Value::String(data_dir.into_owned()));
        write_json_atomic(&cli_settings_path, &Value::Object(cli_settings))?;
    }
    for dir in PORTABLE_DIRS {
        std::fs::create_dir_all(root.join(dir))?;
    }
    Ok(())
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
        let dir = crate::model::default_portable_root().join("profiles");
        let _ = std::fs::remove_file(dir.join(format!("{cli_profile}.json")));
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
    fn portable_paths_do_not_reuse_the_old_model_root() {
        let root =
            std::env::temp_dir().join(format!("strata-portable-paths-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let legacy_path = root.join("settings.json");
        let legacy = r#"{"data_dir":"D:\\old\\models","preserve_me":true}"#;
        std::fs::write(&legacy_path, legacy).unwrap();
        let mut settings = super::Settings {
            model_dir: r"D:\old\models".to_owned(),
            engine_dir: r"D:\custom-engines".to_owned(),
            ..super::Settings::defaults()
        };

        super::prepare_cli_asset_paths(&root, &mut settings).unwrap();

        assert!(settings.model_dir.is_empty());
        assert_eq!(settings.engine_dir, r"D:\custom-engines");
        assert_eq!(std::fs::read_to_string(&legacy_path).unwrap(), legacy);
        let cli_settings_path = root.join(super::CLI_SETTINGS_FILE);
        let cli_settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&cli_settings_path).unwrap()).unwrap();
        assert_eq!(cli_settings["data_dir"].as_str(), root.to_str());
        assert_eq!(cli_settings["preserve_me"], true);
        assert!(root.join("models").is_dir());
        assert!(root.join("components").is_dir());

        // A relocated package can already have a CLI settings file and old absolute defaults.
        let mut cli_settings = cli_settings;
        cli_settings["data_dir"] = serde_json::json!(r"D:\example-package\cli");
        super::write_json_atomic(&cli_settings_path, &cli_settings).unwrap();
        settings.model_dir = r"D:\example-package\cli\models".to_owned();
        settings.engine_dir = r"D:\example-package\cli\components".to_owned();
        super::prepare_cli_asset_paths(&root, &mut settings).unwrap();
        assert!(settings.model_dir.is_empty());
        assert!(settings.engine_dir.is_empty());

        std::fs::remove_file(cli_settings_path).unwrap();
        std::fs::remove_file(root.join("manager/settings.json")).unwrap();
        std::fs::remove_dir(root.join("manager")).unwrap();
        std::fs::remove_file(legacy_path).unwrap();
        for dir in super::PORTABLE_DIRS {
            std::fs::remove_dir(root.join(dir)).unwrap();
        }
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn keyring_roundtrip() {
        let account = "strata-base-ui-test-account";
        super::write_secret(account, "test-secret");
        assert_eq!(super::read_secret(account).as_deref(), Some("test-secret"));
        super::write_secret(account, "");
        assert!(super::read_secret(account).is_none());
    }
}
