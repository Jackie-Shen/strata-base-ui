//! 第三方仓库的 GGUF 模型条目：追加在上游官方目录之后，下载后按「自有构建」登记。
//!
//! 上游安装器只认 `setup.py` 里自己的 `MODELS/FAMILIES`，不能直接从这个仓库下载；
//! 所以这里先由 App 下载文件（支持断点续传），再调用上游的
//! `--gguf-dir/--custom-label` 通道登记成一个自有构建。官方目录文件不会被改动。

/// 一个需要下载的文件：仓库里的名字、精确字节数与 SHA-256（用于核对完整性）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteFile {
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// 一个可安装的量化版本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Build {
    /// 与 `strata models list` 的模型 id 一致（运行配置 `strata-<id>.json` 的后半段）。
    pub id: &'static str,
    /// 量化展示名。
    pub label: &'static str,
    /// 一句说明（下载大小 / 适合的显存）。
    pub about: &'static str,
    /// 主 GGUF（单文件，PLE n-gram 表也在里面）。
    pub main: RemoteFile,
    /// 登记到上游时用的名字（`--custom-label`），决定运行配置的文件名。
    pub install_label: &'static str,
}

/// 仓库的固定修订：文件地址和 SHA-256 都按这个修订来。
pub const REVISION: &str = "81a0b3d826fcfb27cdc3a04ee91df94218a451d7";
/// 仓库路径（Hugging Face 命名空间/名字）。
pub const REPO: &str = "OpenUncensored/Qwen4-35B-A3B-Uncensored-GGUF";
/// 下载源，按顺序尝试。`hf-mirror.com` 在直连 Hugging Face 不通时可用。
pub const ENDPOINTS: [&str; 2] = ["https://hf-mirror.com", "https://huggingface.co"];

/// 模型文件落盘的子目录（位于设置里的模型目录下）。
pub const FOLDER: &str = "qwen4-uncensored";
/// 登记的运行配置按哪个官方家族/规格运行。
pub const BASE_FAMILY: &str = "qwen4-35b-a3b";
pub const BASE_MODEL: &str = "UD-Q4_K_XL";
/// 目录里展示的家族名。
pub const FAMILY_TITLE: &str = "Qwen4-35B-A3B Uncensored";

/// 每个量化共用的图片编码器。
pub const MMPROJ: RemoteFile = RemoteFile {
    name: "mmproj-Qwen4-35B-A3B-Uncensored-BF16.gguf",
    bytes: 902_822_528,
    sha256: "b655d0bee61dd8c7832840d775fc184bf264d606412f1bf19967b5fd2416fead",
};

const BUILDS: [Build; 3] = [
    Build {
        id: "qwen4-35b-a3b-custom-qwen4-uncensored-q4-k-m",
        label: "Q4_K_M",
        about: "4-bit 校准量化，36 GB，32 GB 显存可跑",
        main: RemoteFile {
            name: "Qwen4-35B-A3B-Uncensored-Q4_K_M.gguf",
            bytes: 36_007_915_296,
            sha256: "15de1f950864ffa55ab2dcfe1da06addb69cff87e83538afed2165024d329e05",
        },
        install_label: "Qwen4-Uncensored-Q4_K_M",
    },
    Build {
        id: "qwen4-35b-a3b-custom-qwen4-uncensored-q6-k",
        label: "Q6_K",
        about: "6-bit，51 GB，质量更高、需要更多显存/内存",
        main: RemoteFile {
            name: "Qwen4-35B-A3B-Uncensored-Q6_K.gguf",
            bytes: 51_009_596_992,
            sha256: "ec86bd1014fd5b7fa216a745a90ccc67b9151f9e6be1cf022e2aa286f2e2db12",
        },
        install_label: "Qwen4-Uncensored-Q6_K",
    },
    Build {
        id: "qwen4-35b-a3b-custom-qwen4-uncensored-q8-0",
        label: "Q8_0",
        about: "8-bit 近无损，59 GB，最慢",
        main: RemoteFile {
            name: "Qwen4-35B-A3B-Uncensored-Q8_0.gguf",
            bytes: 59_402_710_592,
            sha256: "5bfd1e957ebb901c1737ba6253f1fa1aa4bf1047355a06c4903d48028eb3580f",
        },
        install_label: "Qwen4-Uncensored-Q8_0",
    },
];

pub fn builds() -> &'static [Build] {
    &BUILDS
}

pub fn build(id: &str) -> Option<&'static Build> {
    BUILDS
        .iter()
        .find(|build| build.id.eq_ignore_ascii_case(id))
}

/// 某个文件在仓库里的下载地址（按 ENDPOINTS 顺序）。
pub fn urls(file: &RemoteFile) -> Vec<String> {
    ENDPOINTS
        .iter()
        .map(|endpoint| format!("{endpoint}/{REPO}/resolve/{REVISION}/{}", file.name))
        .collect()
}
