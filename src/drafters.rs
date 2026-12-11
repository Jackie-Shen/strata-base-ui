//! 预测草稿层（MTP / DFlash2）的开关与下载来源：`<程序目录>\config\drafters.json`。
//!
//! 草稿文件本身由 CLI 按固定仓库和 SHA-256 下载/构建；这里只决定界面是否提供该草稿方式，
//! 以及下载时优先用全局模型来源（auto）、Hugging Face 还是 ModelScope。
//!
//! `repo` / `revision` 是实际使用的仓库与修订，集中放在这里便于查看；下载仍由 CLI 执行，
//! 并按同一份修订校验每个文件/张量的 SHA-256。它们对同一架构的所有模型变体通用：
//! 例如所有 Qwen4-35B-A3B（含 Uncensored）共用同一份 MTP 头和 DFlash2 drafter。
//! 要换成另一个架构的草稿仓库，需要 CLI 本身支持自定义仓库，单改这里不会改变下载地址。

use std::path::Path;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

const FILE: &str = "drafters.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Drafter {
    #[serde(default = "yes")]
    pub enabled: bool,
    /// auto（沿用“模型下载来源”）/ huggingface / modelscope
    #[serde(default = "auto")]
    pub source: String,
    /// 实际使用的仓库（CLI 按它下载，并按固定修订校验 SHA-256）。
    #[serde(default)]
    pub repo: String,
    /// 实际使用的固定修订。
    #[serde(default)]
    pub revision: String,
}

impl Default for Drafter {
    fn default() -> Self {
        Self {
            enabled: true,
            source: auto(),
            repo: String::new(),
            revision: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mtp: Drafter,
    pub dflash2: Drafter,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mtp: Drafter {
                repo: "Qwen/Qwen4-35B-A3B".to_owned(),
                revision: "e45bb9529f2e6c3f4c2c91926a3e1619f296d".to_owned(),
                ..Drafter::default()
            },
            dflash2: Drafter {
                repo: "RadixArk/Qwen4-35B-A3B-Dflash2".to_owned(),
                revision: "e2d573467f835d61d460885e34eb2b0fdd52f187".to_owned(),
                ..Drafter::default()
            },
        }
    }
}

fn yes() -> bool {
    true
}

fn auto() -> String {
    "auto".to_owned()
}

static CONFIG: OnceLock<Config> = OnceLock::new();

pub fn config() -> &'static Config {
    CONFIG.get_or_init(|| {
        let path = crate::storage::app_dir().join(FILE);
        let parsed = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok());
        match parsed {
            Some(config) => config,
            None => {
                // 只在文件不存在时写默认值：用户改坏的配置保留原样，便于修正。
                let config = Config::default();
                if !path.exists() {
                    write_default(&path, &config);
                }
                config
            }
        }
    })
}

fn write_default(path: &Path, config: &Config) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(config) {
        let _ = std::fs::write(path, bytes);
    }
}

pub fn mtp_enabled() -> bool {
    config().mtp.enabled
}

pub fn dflash2_enabled() -> bool {
    config().dflash2.enabled
}

/// 某个草稿配置在下载时使用的来源；`None` 表示沿用全局“模型下载来源”。
pub fn source_of(drafter: &Drafter) -> Option<&str> {
    match drafter.source.trim().to_ascii_lowercase().as_str() {
        "huggingface" | "hf" => Some("huggingface"),
        "modelscope" | "ms" => Some("modelscope"),
        _ => None,
    }
}

/// 全局草稿配置在下载时使用的来源；`None` 表示沿用全局“模型下载来源”。
pub fn source_for(mode: &str) -> Option<&'static str> {
    let drafter = match mode {
        "mtp" => &config().mtp,
        "dflash2" => &config().dflash2,
        _ => return None,
    };
    source_of(drafter)
}
