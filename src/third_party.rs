//! 第三方仓库的 GGUF 模型条目：追加在上游官方目录之后，下载后按「自有构建」登记。
//!
//! 上游安装器只认 `setup.py` 里自己的 `MODELS/FAMILIES`，不能直接从这个仓库下载；
//! 所以这里先由 App 下载文件（支持断点续传），再调用上游的
//! `--gguf-dir/--custom-label` 通道登记成一个自有构建。官方目录文件不会被改动。
//!
//! 清单来自 `<程序目录>\config\third_party.json`；文件不存在或读不懂时使用内置默认值并写回一份，
//! 所以新增模型/量化通常只需要改这个 JSON。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

const FILE: &str = "third_party.json";

/// 一个需要下载的文件：仓库里的名字、精确字节数与 SHA-256（用于核对完整性）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteFile {
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
}

/// 一个可安装的量化版本。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Build {
    /// 与 `strata models list` 的模型 id 一致（运行配置 `strata-<id>.json` 的后半段）。
    pub id: String,
    /// 量化展示名。
    pub label: String,
    /// 一句说明（下载大小 / 适合的显存）。
    pub about: String,
    /// 主 GGUF（单文件，PLE n-gram 表也在里面）。
    pub main: RemoteFile,
    /// 登记到上游时用的名字（`--custom-label`），决定运行配置的文件名。
    pub install_label: String,
}

/// 一个第三方模型家族：同一个仓库下的多个量化共用一个图片编码器和下载地址。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Family {
    /// 模型目录里的家族 key（`CatalogFamily.family`）。
    pub family: String,
    /// 目录里展示的家族名。
    pub title: String,
    /// 登记的运行配置按哪个官方家族/规格运行。
    pub base_family: String,
    pub base_model: String,
    /// 模型文件落盘的子目录（位于设置里的模型目录下）。
    pub folder: String,
    /// 第三方专用数据根目录（相对 `<程序>\cli` 或绝对路径），省略时沿用全局设置。
    /// 设置了它，本家族的 GGUF、预处理文件、pack 和草稿都放在这里，官方模型不受影响。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
    /// 仓库路径（Hugging Face 命名空间/名字）。
    pub repo: String,
    /// 仓库的固定修订：文件地址和 SHA-256 都按这个修订来。
    pub revision: String,
    /// 下载源，按顺序尝试。`hf-mirror.com` 在直连 Hugging Face 不通时可用。
    pub endpoints: Vec<String>,
    /// 每个量化共用的图片编码器。
    pub mmproj: RemoteFile,
    /// 可安装的量化列表。
    pub builds: Vec<Build>,
    /// 本家族是否提供 MTP，以及下载来源；省略时使用 `config/drafters.json` 的全局默认。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtp: Option<crate::drafters::Drafter>,
    /// 本家族是否提供 DFlash2，以及下载来源；省略时使用 `config/drafters.json` 的全局默认。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dflash2: Option<crate::drafters::Drafter>,
}

impl Family {
    fn drafter(&self, mode: &str) -> Option<&crate::drafters::Drafter> {
        match mode {
            "mtp" => self.mtp.as_ref(),
            "dflash2" => self.dflash2.as_ref(),
            _ => None,
        }
    }

    /// 本家族是否在界面提供该草稿方式；未单独配置时沿用全局 `drafters.json`。
    pub fn drafter_enabled(&self, mode: &str) -> bool {
        if let Some(drafter) = self.drafter(mode) {
            return drafter.enabled;
        }
        match mode {
            "mtp" => crate::drafters::mtp_enabled(),
            "dflash2" => crate::drafters::dflash2_enabled(),
            _ => true,
        }
    }

    /// 本家族该草稿方式的下载来源（huggingface / modelscope）；未配置时沿用全局。
    pub fn drafter_source(&self, mode: &str) -> Option<String> {
        if let Some(drafter) = self.drafter(mode) {
            return crate::drafters::source_of(drafter).map(str::to_owned);
        }
        crate::drafters::source_for(mode).map(str::to_owned)
    }

    /// 本家族的独立数据根目录；相对路径按 `<程序>\cli` 解析，绝对路径原样使用。
    pub fn data_root(&self) -> Option<PathBuf> {
        let raw = self.data_dir.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        let path = PathBuf::from(raw);
        Some(if path.is_absolute() {
            path
        } else {
            crate::model::default_portable_root().join(path)
        })
    }

    /// 本家族的模型文件目录：有 `data_dir` 时为 `<data_dir>\models\<folder>`，
    /// 否则用界面设置里的全局模型目录。已有安装的绝对路径不受影响。
    pub fn model_folder(&self, models_root: &Path) -> PathBuf {
        // 配置里漏写 folder 时不能让文件直接落到 models 根目录：退回 family 名，
        // 两者都没有时才用一个固定的兜底名。
        let folder = self.folder.trim();
        let name = if !folder.is_empty() {
            folder
        } else if !self.family.trim().is_empty() {
            self.family.trim()
        } else {
            "third-party"
        };
        match self.data_root() {
            Some(root) => root.join("models").join(name),
            None => models_root.join(name),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub families: Vec<Family>,
}

/// 内置默认清单：与 `assets/third_party.default.json` 同一份，打包脚本也复制它。
const DEFAULT_JSON: &str = include_str!("../assets/third_party.default.json");

static MANIFEST: OnceLock<Manifest> = OnceLock::new();

pub fn manifest() -> &'static Manifest {
    MANIFEST.get_or_init(|| {
        let path = crate::storage::app_dir().join(FILE);
        let parsed = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Manifest>(&bytes).ok())
            .filter(|manifest| !manifest.families.is_empty());
        match parsed {
            Some(manifest) => manifest,
            None => {
                // 只在文件不存在时写默认值：用户改坏的配置保留原样，避免覆盖掉新增的模型条目。
                let manifest: Manifest =
                    serde_json::from_str(DEFAULT_JSON).expect("assets/third_party.default.json");
                if !path.exists() {
                    write_default(&path);
                }
                manifest
            }
        }
    })
}

fn write_default(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, DEFAULT_JSON);
}

pub fn families() -> &'static [Family] {
    &manifest().families
}

/// 按 build id 找到所属家族与量化。
pub fn build(id: &str) -> Option<(&'static Family, &'static Build)> {
    families().iter().find_map(|family| {
        family
            .builds
            .iter()
            .find(|build| build.id.eq_ignore_ascii_case(id))
            .map(|build| (family, build))
    })
}

/// 某个文件在仓库里的下载地址（按 family 的 endpoints 顺序）。
pub fn urls(family: &Family, file: &RemoteFile) -> Vec<String> {
    family
        .endpoints
        .iter()
        .map(|endpoint| {
            format!(
                "{}/{}/resolve/{}/{}",
                endpoint.trim_end_matches('/'),
                family.repo.trim_end_matches('/'),
                family.revision,
                file.name
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Manifest {
        serde_json::from_str(DEFAULT_JSON).expect("assets/third_party.default.json")
    }

    #[test]
    fn default_manifest_has_downloadable_builds() {
        let manifest = defaults();
        assert!(!manifest.families.is_empty());
        for family in &manifest.families {
            assert!(!family.builds.is_empty(), "{} 没有量化", family.family);
            assert!(!family.endpoints.is_empty(), "{} 没有下载源", family.family);
            for build in &family.builds {
                assert_eq!(build.main.sha256.len(), 64);
                assert_eq!(family.mmproj.sha256.len(), 64);
            }
        }
    }

    #[test]
    fn data_dir_keeps_third_party_files_out_of_the_global_models_root() {
        let mut manifest = defaults();
        let family = &mut manifest.families[0];
        let global = std::env::temp_dir().join("strata-global-models");
        let root = std::env::temp_dir().join("strata-third-party");

        // 没配置 data_dir：沿用界面设置的全局模型目录。
        family.data_dir = None;
        assert_eq!(family.data_root(), None);
        assert_eq!(family.model_folder(&global), global.join(&family.folder));

        // 配置了绝对路径：所有第三方文件进自己的 models 子目录。
        family.data_dir = Some(root.to_string_lossy().into_owned());
        assert_eq!(family.data_root(), Some(root.clone()));
        assert_eq!(
            family.model_folder(&global),
            root.join("models").join(&family.folder)
        );

        // 空字符串按未配置处理，避免配置里留一个空字段就改变落点。
        family.data_dir = Some("  ".to_owned());
        assert_eq!(family.data_root(), None);

        // 漏写 folder 时退回 family 名，不会把文件直接倒进 models 根目录。
        family.folder = "  ".to_owned();
        assert_eq!(family.model_folder(&global), global.join(&family.family));
        family.folder = "qwen4-uncensored".to_owned();
        family.data_dir = None;
    }

    #[test]
    fn urls_follow_endpoint_order_and_revision() {
        let manifest = defaults();
        let family = &manifest.families[0];
        let build = &family.builds[0];
        let urls = urls(family, &build.main);
        assert_eq!(urls.len(), family.endpoints.len());
        assert!(urls[0].starts_with(&format!(
            "{}/{}/resolve/{}/{}",
            family.endpoints[0], family.repo, family.revision, build.main.name
        )));
    }
}
