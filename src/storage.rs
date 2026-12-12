//! 本地持久化：设置、配置草稿与运行配置副本。

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::{Profile, Settings};

pub const CLI_SETTINGS_FILE: &str = "cli-settings.json";
const PORTABLE_DIRS: &[&str] = &[
    "install", "presets", "profiles", "runtime", "state", "roaming",
];

/// 应用配置目录：`<程序目录>\config`（开发时即项目根目录的 `config`）。
/// 模型、引擎等运行数据仍在 `cli\` 下，配置文件单独放，便于备份和升级。
pub fn app_dir() -> PathBuf {
    crate::model::app_install_root().join("config")
}

fn legacy_manager_dir() -> PathBuf {
    crate::model::default_portable_root().join("manager")
}

pub fn ensure_dir() -> PathBuf {
    let dir = app_dir();
    let _ = std::fs::create_dir_all(&dir);
    migrate_legacy_manager(&legacy_manager_dir(), &dir);
    dir
}

/// 旧版本把应用配置放在 `cli\manager`；升级后首次启动复制到 `config\`，
/// 旧目录保留不删，复制完成后写标记避免重复搬迁。
fn migrate_legacy_manager(source: &Path, target: &Path) {
    if source == target || !source.is_dir() {
        return;
    }
    let marker = target.join(".migrated-from-manager");
    if marker.is_file() {
        return;
    }
    let _ = std::fs::create_dir_all(target);
    // 新目录里已经有用户配置时不要用旧目录覆盖，只补缺。
    let already_configured =
        target.join("settings.json").is_file() || target.join("profiles.json").is_file();
    if !already_configured {
        for name in [
            "settings.json",
            "profiles.json",
            "download-source.json",
            "cli-settings.json",
        ] {
            copy_missing(&source.join(name), &target.join(name));
        }
        let _ = copy_dir_missing(&source.join("run-configs"), &target.join("run-configs"));
    }
    let _ = std::fs::write(&marker, b"migrated from cli\\manager\n");
}

fn copy_missing(from: &Path, to: &Path) {
    if from.is_file() && !to.exists() {
        if let Some(parent) = to.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::copy(from, to);
    }
}

fn copy_dir_missing(from: &Path, to: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(from) else {
        return false;
    };
    let mut copied = false;
    for entry in entries.flatten() {
        let path = entry.path();
        let dest = to.join(entry.file_name());
        if path.is_dir() {
            copied |= copy_dir_missing(&path, &dest);
        } else if !dest.exists() {
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::copy(&path, &dest).is_ok() {
                copied = true;
            }
        }
    }
    copied
}

pub fn settings_path() -> PathBuf {
    app_dir().join("settings.json")
}

pub fn cli_settings_path() -> PathBuf {
    app_dir().join(CLI_SETTINGS_FILE)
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
    ensure_dir();
    let bytes = std::fs::read(settings_path()).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// 把下载来源写到 CLI 设置的同一目录，供应用外运行的安装器沿用。
pub fn save_download_source(value: &str) {
    ensure_dir();
    let path = app_dir().join("download-source.json");
    let value = serde_json::json!({ "download_source": value });
    let _ = write_json_atomic(&path, &value);
}

/// CLI 自己保存的下载来源（download-source.json）；用于首次显示与沿用既有选择。
pub fn load_download_source() -> Option<String> {
    let root = crate::model::default_portable_root();
    let candidates = [
        app_dir().join("download-source.json"),
        legacy_manager_dir().join("download-source.json"),
        root.join("state")
            .join("Strata")
            .join("download-source.json"),
        root.join("roaming")
            .join("Strata")
            .join("download-source.json"),
    ];
    for path in candidates {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            continue;
        };
        let Some(choice) = value.get("download_source").and_then(|item| item.as_str()) else {
            continue;
        };
        let choice = choice.trim().to_ascii_lowercase();
        if matches!(choice.as_str(), "auto" | "huggingface" | "modelscope") {
            return Some(choice);
        }
    }
    None
}

static SETTINGS_GENERATION: AtomicU64 = AtomicU64::new(0);
static SETTINGS_WRITTEN: Mutex<u64> = Mutex::new(0);

/// 为一次设置写入领取序号；序号在“取快照”时领取，写入时只接受比已写入更新的快照。
pub fn settings_generation() -> u64 {
    SETTINGS_GENERATION.fetch_add(1, Ordering::SeqCst) + 1
}

/// 按序号写设置：后台线程上较旧的快照晚到时直接丢弃，不会覆盖界面线程刚写入的新值；
/// 互斥锁同时保证两个写入不会争用同一个临时文件。
pub fn save_settings_at(settings: &Settings, generation: u64) {
    let Ok(mut written) = SETTINGS_WRITTEN.lock() else {
        return;
    };
    if generation < *written {
        return;
    }
    ensure_dir();
    if let Ok(bytes) = serde_json::to_vec_pretty(settings) {
        let _ = write_atomic(&settings_path(), &bytes);
    }
    *written = generation;
}

pub fn save_settings(settings: &Settings) {
    save_settings_at(settings, settings_generation());
}

fn dir_has_entries(path: &Path) -> bool {
    std::fs::read_dir(path)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
}

/// 旧版把模型和引擎放在 `cli\models`、`cli\components`；后来模型和引擎都搬到了程序根。
/// 新布局把模型放回 `cli\models`，引擎仍在程序根 `components`。
/// 模型目录不在这里移动：已有安装若仍使用程序根 `models`，由调用方沿用为显式目录，
/// 以免既有运行配置里的绝对路径失效；新安装默认使用 `cli\models`。
fn migrate_legacy_assets(portable_root: &Path) {
    let install_root = crate::model::install_root_for(portable_root);
    let legacy = portable_root.join("components");
    let target = install_root.join("components");
    if legacy == target || !legacy.is_dir() {
        return;
    }
    if !target.exists() && std::fs::rename(&legacy, &target).is_ok() {
        return;
    }
    // 新包通常已经建好空的 components；逐项搬入，跳过同名项。
    if let Ok(entries) = std::fs::read_dir(&legacy) {
        for entry in entries.flatten() {
            let dest = target.join(entry.file_name());
            if !dest.exists() {
                let _ = std::fs::rename(entry.path(), &dest);
            }
        }
    }
    if std::fs::read_dir(&legacy)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false)
    {
        let _ = std::fs::remove_dir(&legacy);
    }
}

pub fn prepare_cli_asset_paths(
    root: &Path,
    config_dir: &Path,
    settings: &mut Settings,
) -> std::io::Result<()> {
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

    let cli_settings_path = config_dir.join(CLI_SETTINGS_FILE);
    let data_dir = root.to_string_lossy();
    let install_root = crate::model::install_root_for(root);
    migrate_legacy_assets(root);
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
    let new_models_default = root.join("models");
    let old_models_default = install_root.join("models");
    // 已有安装把模型放在程序根 models；模型默认目录改到 cli\models 后，仍沿用旧目录，
    // 否则既有运行配置里的绝对模型路径会立即失效。新安装没有旧目录，默认就是 cli\models。
    if migrated.model_dir.is_empty()
        && old_models_default.is_dir()
        && !dir_has_entries(&new_models_default)
    {
        migrated.model_dir = old_models_default.to_string_lossy().into_owned();
    }
    // 旧 CLI（应用模式之前）可能把 data_dir 指到外部模型目录。应用设置里的模型目录
    // 为空时沿用它，避免用户已有的模型被重新下载到新的默认 models 目录。
    let mut external_stores: Vec<PathBuf> = Vec::new();
    if let Some(old) = old_data_dir {
        external_stores.push(PathBuf::from(old));
    }
    for path in [
        root.join("settings.json"),
        root.join("roaming").join("Strata").join("settings.json"),
    ] {
        if let Ok(Some(value)) = read_object(&path) {
            if let Some(dir) = value
                .get("data_dir")
                .and_then(Value::as_str)
                .filter(|dir| !dir.trim().is_empty())
            {
                external_stores.push(PathBuf::from(dir));
            }
        }
    }
    if migrated.model_dir.is_empty() {
        for store in &external_stores {
            if !store.is_absolute() {
                continue;
            }
            let models = store.join("models");
            let is_package = store
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("cli"))
                || store.join("components").is_dir();
            if is_package
                || !models.is_dir()
                || crate::service::same_source(
                    &models.to_string_lossy(),
                    &new_models_default.to_string_lossy(),
                )
                || crate::service::same_source(
                    &models.to_string_lossy(),
                    &old_models_default.to_string_lossy(),
                )
            {
                continue;
            }
            migrated.model_dir = models.to_string_lossy().into_owned();
            break;
        }
    }
    if let Some(old) = old_data_dir {
        let old_path = Path::new(old);
        let old_models = old_path.join("models");
        let old_is_current = crate::service::same_source(old, &root.to_string_lossy());
        let old_is_package = !old_is_current
            && (old_path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("cli"))
                || old_path.join("components").is_dir());
        let keep_old_root_models =
            crate::service::same_source(&settings.model_dir, &old_models_default.to_string_lossy())
                && old_models_default.is_dir();
        if crate::service::same_source(&settings.model_dir, &old_models.to_string_lossy())
            || (migrating_legacy && crate::service::same_source(&settings.model_dir, old))
        {
            // 只有旧目录确实是便携包自己的 cli，或还在迁移旧设置时才清空；
            // 用户显式指定的外部模型目录必须保留。程序根 models 是旧默认且仍在用，
            // 不为迁移清空它，否则既有运行配置里的绝对路径会失效。
            if (old_is_package || old_is_current || migrating_legacy) && !keep_old_root_models {
                migrated.model_dir.clear();
            }
        }
        let old_components = old_path.join("components");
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
        write_json_atomic(&config_dir.join("settings.json"), &migrated_json)?;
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
    // 模型默认放在 cli\models；引擎仍在程序根 components。
    std::fs::create_dir_all(&new_models_default)?;
    std::fs::create_dir_all(install_root.join("components"))?;
    Ok(())
}

pub fn load_profiles() -> Option<Vec<Profile>> {
    ensure_dir();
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
    ensure_dir();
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
        // 同时清掉本应用为它生成的运行配置副本，避免删除后留下孤儿文件。
        let _ = std::fs::remove_file(run_config_dir().join(format!("{cli_profile}.json")));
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
    fn portable_defaults_put_models_under_cli() {
        let base =
            std::env::temp_dir().join(format!("strata-portable-paths-{}", std::process::id()));
        let root = base.join("package").join("cli");
        let install = base.join("package");
        std::fs::create_dir_all(&root).unwrap();
        let legacy_path = root.join("settings.json");
        let legacy = r#"{"data_dir":"D:\\old\\models","preserve_me":true}"#;
        std::fs::write(&legacy_path, legacy).unwrap();
        let config = install.join("config");
        let mut settings = super::Settings {
            model_dir: r"D:\old\models".to_owned(),
            engine_dir: r"D:\custom-engines".to_owned(),
            ..super::Settings::defaults()
        };

        super::prepare_cli_asset_paths(&root, &config, &mut settings).unwrap();

        assert!(settings.model_dir.is_empty());
        assert_eq!(settings.engine_dir, r"D:\custom-engines");
        assert_eq!(std::fs::read_to_string(&legacy_path).unwrap(), legacy);
        let cli_settings_path = config.join(super::CLI_SETTINGS_FILE);
        let cli_settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&cli_settings_path).unwrap()).unwrap();
        assert_eq!(cli_settings["data_dir"].as_str(), root.to_str());
        assert_eq!(cli_settings["preserve_me"], true);
        // 新默认模型目录在 cli 下，程序根不再创建 models。
        assert!(root.join("models").is_dir());
        assert!(install.join("components").is_dir());
        assert!(!install.join("models").exists());

        // 把当前默认值写回设置时视为空，继续跟随默认目录。
        settings.model_dir = root.join("models").to_string_lossy().into_owned();
        settings.engine_dir = root.join("components").to_string_lossy().into_owned();
        super::prepare_cli_asset_paths(&root, &config, &mut settings).unwrap();
        assert!(settings.model_dir.is_empty());
        assert!(settings.engine_dir.is_empty());

        // A relocated package can already have a CLI settings file and old absolute defaults.
        let mut cli_settings = cli_settings;
        cli_settings["data_dir"] = serde_json::json!(r"D:\example-package\cli");
        super::write_json_atomic(&cli_settings_path, &cli_settings).unwrap();
        settings.model_dir = r"D:\example-package\cli\models".to_owned();
        settings.engine_dir = r"D:\example-package\cli\components".to_owned();
        super::prepare_cli_asset_paths(&root, &config, &mut settings).unwrap();
        assert!(settings.model_dir.is_empty());
        assert!(settings.engine_dir.is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_root_models_are_adopted_when_unset() {
        let base =
            std::env::temp_dir().join(format!("strata-adopt-root-models-{}", std::process::id()));
        let root = base.join("package").join("cli");
        let install = base.join("package");
        std::fs::create_dir_all(install.join("models").join("demo")).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let config = install.join("config");
        let mut settings = super::Settings::defaults();

        super::prepare_cli_asset_paths(&root, &config, &mut settings).unwrap();

        // 旧安装的模型仍在程序根：保留为显式目录，既有运行配置的绝对路径不失效。
        assert_eq!(
            std::path::Path::new(&settings.model_dir),
            install.join("models")
        );
        assert!(root.join("models").is_dir());

        // 再次启动时这个选择保持不变。
        super::prepare_cli_asset_paths(&root, &config, &mut settings).unwrap();
        assert_eq!(
            std::path::Path::new(&settings.model_dir),
            install.join("models")
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn external_cli_models_dir_is_adopted_when_unset() {
        let base = std::env::temp_dir().join(format!(
            "strata-adopt-external-models-{}",
            std::process::id()
        ));
        let root = base.join("package").join("cli");
        let external = base.join("Models");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(external.join("models")).unwrap();
        std::fs::write(
            root.join("settings.json"),
            format!(
                r#"{{"data_dir":{}}}"#,
                serde_json::json!(external.to_string_lossy())
            ),
        )
        .unwrap();

        let config = base.join("package").join("config");
        let mut settings = super::Settings::defaults();
        super::prepare_cli_asset_paths(&root, &config, &mut settings).unwrap();
        assert_eq!(
            std::path::Path::new(&settings.model_dir),
            external.join("models")
        );

        // 应用设置已保存这个目录后，再次启动不能被迁移逻辑清空。
        super::prepare_cli_asset_paths(&root, &config, &mut settings).unwrap();
        assert_eq!(
            std::path::Path::new(&settings.model_dir),
            external.join("models")
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_cli_components_move_to_program_root() {
        let base =
            std::env::temp_dir().join(format!("strata-legacy-assets-{}", std::process::id()));
        let root = base.join("package").join("cli");
        std::fs::create_dir_all(root.join("models").join("demo")).unwrap();
        std::fs::create_dir_all(root.join("components").join("control").join("0.1.78")).unwrap();
        std::fs::create_dir_all(root.join("components").join("shapes").join("q4_lite")).unwrap();
        // 新包已经建好空的 components：旧目录要逐项合并进来，而不是整目录跳过。
        let install = base.join("package");
        std::fs::create_dir_all(install.join("models")).unwrap();
        std::fs::write(install.join("models").join("keep.txt"), b"keep").unwrap();
        std::fs::create_dir_all(install.join("components").join("control").join("0.1.78")).unwrap();

        let config = install.join("config");
        let mut settings = super::Settings::defaults();
        super::prepare_cli_asset_paths(&root, &config, &mut settings).unwrap();

        // 模型留在 cli\models（新默认），程序根 models 不动。
        assert!(root.join("models").join("demo").is_dir());
        assert!(install.join("models").join("keep.txt").is_file());
        // 引擎仍从 cli\components 合并到程序根 components。
        assert!(!root.join("components").join("shapes").exists());
        assert!(
            install
                .join("components")
                .join("control")
                .join("0.1.78")
                .is_dir()
        );
        assert!(
            install
                .join("components")
                .join("shapes")
                .join("q4_lite")
                .is_dir()
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_manager_config_is_migrated_to_config_dir() {
        let base =
            std::env::temp_dir().join(format!("strata-config-migration-{}", std::process::id()));
        let source = base.join("cli").join("manager");
        let target = base.join("config");
        std::fs::create_dir_all(source.join("run-configs")).unwrap();
        std::fs::write(source.join("settings.json"), r#"{"model_dir":""}"#).unwrap();
        std::fs::write(source.join("profiles.json"), "[]").unwrap();
        std::fs::write(
            source.join("download-source.json"),
            r#"{"download_source":"auto"}"#,
        )
        .unwrap();
        std::fs::write(source.join("cli-settings.json"), r#"{"data_dir":"x"}"#).unwrap();
        std::fs::write(source.join("run-configs/baseui-demo.json"), "{}").unwrap();

        super::migrate_legacy_manager(&source, &target);

        assert!(target.join("settings.json").is_file());
        assert!(target.join("profiles.json").is_file());
        assert!(target.join("download-source.json").is_file());
        assert!(target.join("cli-settings.json").is_file());
        assert!(target.join("run-configs/baseui-demo.json").is_file());
        assert!(target.join(".migrated-from-manager").is_file());

        // 已迁移后修改旧目录，不会覆盖新配置。
        std::fs::write(source.join("settings.json"), r#"{"model_dir":"old"}"#).unwrap();
        super::migrate_legacy_manager(&source, &target);
        assert_eq!(
            std::fs::read_to_string(target.join("settings.json")).unwrap(),
            r#"{"model_dir":""}"#
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    #[ignore = "writes the real Windows Credential Manager; run manually with --ignored"]
    fn keyring_roundtrip() {
        let account = "strata-base-ui-test-account";
        super::write_secret(account, "test-secret");
        assert_eq!(super::read_secret(account).as_deref(), Some("test-secret"));
        super::write_secret(account, "");
        assert!(super::read_secret(account).is_none());
    }
}
