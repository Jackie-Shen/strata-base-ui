//! 预测草稿层（MTP / DFlash2）的开关与下载来源：`<程序目录>\config\drafters.json`。
//!
//! 草稿文件本身由 CLI 按固定仓库和 SHA-256 下载/构建；这里只决定界面是否提供该草稿方式，
//! 以及下载时优先用全局模型来源（auto）、Hugging Face 还是 ModelScope。`repo` 仅作说明，
//! 实际仓库由 CLI 固定，修改它不会改变下载地址。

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
    /// 仅供查看：CLI 实际固定的仓库。
    #[serde(default)]
    pub repo: String,
}

impl Default for Drafter {
    fn default() -> Self {
        Self {
            enabled: true,
            source: auto(),
            repo: String::new(),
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
                ..Drafter::default()
            },
            dflash2: Drafter {
                repo: "RadixArk/Qwen4-35B-A3B-Dflash2".to_owned(),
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
                let config = Config::default();
                write_default(&path, &config);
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

/// 该草稿方式在下载时使用的来源；`None` 表示沿用全局“模型下载来源”。
pub fn source_for(mode: &str) -> Option<&'static str> {
    let drafter = match mode {
        "mtp" => &config().mtp,
        "dflash2" => &config().dflash2,
        _ => return None,
    };
    match drafter.source.trim().to_ascii_lowercase().as_str() {
        "huggingface" | "hf" => Some("huggingface"),
        "modelscope" | "ms" => Some("modelscope"),
        _ => None,
    }
}
