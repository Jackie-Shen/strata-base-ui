//! 应用领域数据。当前阶段为界面骨架，数据全部可替换为真实适配器快照。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Models,
    Engines,
    Settings,
    Logs,
}

impl Page {
    pub const ALL: [Page; 5] = [
        Page::Overview,
        Page::Models,
        Page::Engines,
        Page::Settings,
        Page::Logs,
    ];

    pub fn icon(self) -> &'static [u8] {
        match self {
            Page::Overview => crate::icons::GRID,
            Page::Models => crate::icons::LAYERS,
            Page::Engines => crate::icons::CHIP,
            Page::Settings => crate::icons::GEAR,
            Page::Logs => crate::icons::LOG,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scenario {
    Ready,
    Empty,
    Stopped,
    Loading,
    External,
    Unknown,
}

impl Scenario {
    pub const ALL: [Scenario; 6] = [
        Scenario::Ready,
        Scenario::Empty,
        Scenario::Stopped,
        Scenario::Loading,
        Scenario::External,
        Scenario::Unknown,
    ];

    pub fn phase(self) -> ServicePhase {
        match self {
            Scenario::Ready => ServicePhase::Ready,
            Scenario::Empty => ServicePhase::NotConfigured,
            Scenario::Stopped => ServicePhase::Stopped,
            Scenario::Loading => ServicePhase::Starting,
            Scenario::External => ServicePhase::External,
            Scenario::Unknown => ServicePhase::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServicePhase {
    NotConfigured,
    Stopped,
    Starting,
    Ready,
    Unready,
    Stopping,
    External,
    Unknown,
}

impl ServicePhase {
    pub fn is_ready(self) -> bool {
        matches!(self, ServicePhase::Ready | ServicePhase::Unready)
    }

    /// Unknown 不可启动：上一次停止未确认时旧实例可能仍在运行，本期只允许一个受管实例。
    pub fn can_start(self) -> bool {
        matches!(self, ServicePhase::NotConfigured | ServicePhase::Stopped)
    }

    pub fn is_read_only(self) -> bool {
        matches!(self, ServicePhase::External)
    }

    pub fn tone(self) -> Tone {
        match self {
            ServicePhase::Ready => Tone::Success,
            ServicePhase::Starting | ServicePhase::Stopping => Tone::Warning,
            ServicePhase::NotConfigured
            | ServicePhase::Stopped
            | ServicePhase::External
            | ServicePhase::Unknown => Tone::Neutral,
            ServicePhase::Unready => Tone::Warning,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Success,
    Warning,
    Danger,
    Neutral,
    Accent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Drafting {
    Auto,
    Mtp,
    DFlash,
    Off,
}

impl Drafting {
    /// `strata drafting fetch --mode` 的取值。
    pub fn cli_mode(self) -> &'static str {
        match self {
            Drafting::Auto => "auto",
            Drafting::Mtp => "mtp",
            Drafting::DFlash => "dflash2",
            Drafting::Off => "off",
        }
    }

    /// 需要单独下载草稿的选择（Auto 由引擎决定，不在界面上强制下载）。
    pub fn needs_drafter(self) -> bool {
        matches!(self, Drafting::Mtp | Drafting::DFlash)
    }
}

/// `strata drafting plan` 的结论：这次选择是否还缺预测草稿文件。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DraftPlan {
    /// 选中的草稿方式确实会使用草稿，而文件还不在这台电脑上。
    pub needed: bool,
    /// 文件已就绪（或这次选择根本不需要单独的文件）。
    pub ready: bool,
    /// 引擎与显卡能运行所选草稿；false 时启动会退回无草稿。
    pub serves: bool,
    /// 需要的是 MTP 草稿层而不是 DFlash2 文件。
    pub mtp_needed: bool,
    pub gb: f64,
    /// 引擎实际会用的草稿：dflash2 / mtp / off。
    pub drafter: String,
    /// 解析后的选择：auto / mtp / dflash2 / off。
    pub choice: String,
    pub text: String,
    pub note: String,
}

impl DraftPlan {
    /// 启动前必须先下载：选择会使用草稿、文件缺失，而且这台电脑能用它。
    pub fn blocks_start(&self) -> bool {
        self.needed && self.serves
    }

    /// 这次选择要下载的草稿：`choice` 是解析后的选择，`drafter` 是缺文件时引擎
    /// 现在会退回用的那一种。提示下载时应看 `choice`，否则选了 DFlash2 也会显示 MTP。
    pub fn download_drafter(&self) -> &str {
        match self.choice.as_str() {
            "mtp" | "dflash2" => self.choice.as_str(),
            _ => self.drafter.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    Local,
    Lan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArgPair {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: u64,
    pub name: String,
    pub model: String,
    pub quant: String,
    pub context: u32,
    pub parallel: String,
    pub aliases: String,
    pub drafting: Drafting,
    /// 是否启用图片输入；开启时下载安装器会同时获取图片编码器（mmproj）。
    #[serde(default = "default_images")]
    pub images: bool,
    /// 图片编码器运行设备：`true` 用 GPU，`false` 用 CPU；默认 GPU。
    #[serde(default = "default_vision_gpu")]
    pub vision_gpu: bool,
    pub scope: Scope,
    pub port: String,
    #[serde(skip)]
    pub api_key: String,
    /// API Key 是否需要写回 Credential Manager；避免每次保存都对所有配置做一次系统凭据写入。
    #[serde(skip)]
    pub key_dirty: bool,
    pub user_args: Vec<ArgPair>,
    pub dirty: bool,
    pub missing: bool,
    #[serde(default)]
    pub source_config: Option<String>,
    /// App 侧登记的本地 GGUF 路径；只记录，不代表上游已绑定运行配置。
    #[serde(default)]
    pub local_path: Option<String>,
    #[serde(default)]
    pub cli_profile: String,
    #[serde(default)]
    pub model_id: String,
    /// 模型运行配置中的引擎组件（`exe: component:strata-engine`），用于引擎引用统计。
    #[serde(default)]
    pub engine_component: String,
    /// 该配置来自上游的自有构建（`strata install --gguf-dir --custom-label`）。
    #[serde(default)]
    pub custom: bool,
    /// 自有构建按哪个官方家族/规格运行，例如 `qwen4-35b-a3b · UD-Q4_K_XL`；官方模型为空。
    #[serde(default)]
    pub custom_base: String,
}

impl Profile {
    fn new(
        id: u64,
        name: &str,
        model: &str,
        quant: &str,
        context: u32,
        port: &str,
        scope: Scope,
    ) -> Self {
        Self {
            id,
            name: name.to_owned(),
            model: model.to_owned(),
            quant: quant.to_owned(),
            context,
            parallel: "1".to_owned(),
            aliases: String::new(),
            drafting: Drafting::Auto,
            images: true,
            vision_gpu: true,
            scope,
            port: port.to_owned(),
            api_key: String::new(),
            key_dirty: false,
            user_args: Vec::new(),
            dirty: false,
            missing: false,
            source_config: None,
            local_path: None,
            cli_profile: String::new(),
            model_id: String::new(),
            engine_component: String::new(),
            custom: false,
            custom_base: String::new(),
        }
    }

    pub fn context_label(&self) -> String {
        format_context(self.context)
    }

    pub fn base_url(&self) -> String {
        let host = match self.scope {
            Scope::Local => "127.0.0.1",
            Scope::Lan => "0.0.0.0",
        };
        format!("http://{host}:{}/v1", self.port)
    }

    pub fn client_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    pub fn model_id(&self) -> String {
        let actual = self.model_id.trim();
        if !actual.is_empty() {
            return actual.to_owned();
        }
        if let Some(alias) = self
            .aliases
            .split(',')
            .map(str::trim)
            .find(|s| !s.is_empty())
        {
            return alias.to_owned();
        }
        self.model.to_lowercase().replace(' ', "-")
    }
}

fn default_images() -> bool {
    true
}

fn default_vision_gpu() -> bool {
    true
}

pub fn format_context(k: u32) -> String {
    if k >= 1024 {
        format!("{}M", k / 1024)
    } else {
        format!("{k}K")
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ThroughputSample {
    pub decode: Option<f32>,
    pub prefill: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct CompletedThroughput {
    pub time: Option<f64>,
    pub count: u64,
    pub speed: ThroughputSample,
}

#[derive(Debug, Clone, Default)]
pub struct ThroughputHistory {
    pub samples: VecDeque<ThroughputSample>,
    pub latest: ThroughputSample,
    live_since_completion: ThroughputSample,
    last_completion: Option<(Option<f64>, u64)>,
}

impl ThroughputHistory {
    pub fn observe(&mut self, live: ThroughputSample, completed: Option<&CompletedThroughput>) {
        let mut sample = live;
        if let Some(completed) = completed {
            let key = Some((
                completed.time,
                completed.time.map_or(completed.count, |_| 0),
            ));
            if self.last_completion != key {
                self.last_completion = key;
                // A request can finish between polls. Use its final rates only for
                // phases whose live speed we didn't capture.
                if self.live_since_completion.decode.is_none() {
                    sample.decode = sample.decode.or(completed.speed.decode);
                }
                if self.live_since_completion.prefill.is_none() {
                    sample.prefill = sample.prefill.or(completed.speed.prefill);
                }
                self.live_since_completion = ThroughputSample::default();
            }
        }
        self.live_since_completion.decode = live.decode.or(self.live_since_completion.decode);
        self.live_since_completion.prefill = live.prefill.or(self.live_since_completion.prefill);
        self.push(sample);
    }

    fn push(&mut self, sample: ThroughputSample) {
        if sample.decode.is_none() && sample.prefill.is_none() {
            return;
        }
        self.latest.decode = sample.decode.or(self.latest.decode);
        self.latest.prefill = sample.prefill.or(self.latest.prefill);
        push_capped(&mut self.samples, sample);
    }
}

#[derive(Debug, Clone)]
pub struct Metrics {
    pub throughput: ThroughputHistory,
    pub pcie_history: VecDeque<f32>,
    pub ram_used: f32,
    pub ram_total: f32,
    pub vram_used: f32,
    pub vram_total: f32,
    pub gpu: String,
    pub pcie_gen: u8,
    pub pcie_lanes: u8,
    pub pcie_max_gen: u8,
    pub pcie_mbps: f32,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_tokens: u64,
    pub has_session_stats: bool,
}

impl Default for Metrics {
    fn default() -> Self {
        let mut throughput = ThroughputHistory::default();
        let mut pcie_history = VecDeque::new();

        for i in 0..60 {
            let t = i as f32;
            throughput.push(ThroughputSample {
                decode: Some(38.0 + (t * 0.31).sin() * 5.5 + (t * 0.11).cos() * 2.4),
                prefill: Some(1180.0 + (t * 0.23).cos() * 180.0 + (t * 0.07).sin() * 90.0),
            });
            pcie_history.push_back(2.6 + (t * 0.4).sin() * 0.7);
        }

        Self {
            throughput,
            pcie_history,
            ram_used: 18.2,
            ram_total: 32.0,
            vram_used: 8.4,
            vram_total: 24.0,
            gpu: "RTX 4090".to_owned(),
            pcie_gen: 1,
            pcie_lanes: 16,
            pcie_max_gen: 4,
            pcie_mbps: 3.1,
            requests: 214,
            input_tokens: 14_201,
            output_tokens: 4_441,
            cached_tokens: 3_120,
            has_session_stats: true,
        }
    }
}

impl Metrics {
    pub fn blank() -> Self {
        Self {
            throughput: ThroughputHistory::default(),
            pcie_history: VecDeque::new(),
            ram_used: 0.0,
            ram_total: 0.0,
            vram_used: 0.0,
            vram_total: 0.0,
            gpu: String::new(),
            pcie_gen: 0,
            pcie_lanes: 0,
            pcie_max_gen: 0,
            pcie_mbps: 0.0,
            requests: 0,
            input_tokens: 0,
            output_tokens: 0,
            cached_tokens: 0,
            has_session_stats: false,
        }
    }

    pub fn total_tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }

    pub fn cache_rate(&self) -> Option<f32> {
        if self.input_tokens == 0 {
            None
        } else {
            Some(self.cached_tokens as f32 / self.input_tokens as f32)
        }
    }

    pub fn tick(&mut self, tick: u64) {
        let t = tick as f32;
        let decode = 40.0 + (t * 0.13).sin() * 6.0 + (t * 0.37).cos() * 2.0;
        let prefill = 1240.0 + (t * 0.09).cos() * 210.0 + (t * 0.29).sin() * 70.0;
        let pcie = 2.8 + (t * 0.17).sin() * 0.6;

        self.throughput.push(ThroughputSample {
            decode: Some(decode),
            prefill: Some(prefill),
        });
        push_capped(&mut self.pcie_history, pcie);

        self.pcie_mbps = pcie;
        self.requests = self.requests.saturating_add((tick % 7 == 0) as u64);
        self.input_tokens = self
            .input_tokens
            .saturating_add(if tick % 7 == 0 { 68 } else { 0 });
        self.output_tokens = self
            .output_tokens
            .saturating_add(if tick % 7 == 0 { 21 } else { 0 });
        self.cached_tokens = self
            .cached_tokens
            .saturating_add(if tick % 7 == 0 { 12 } else { 0 });
    }

    pub fn reset(&mut self) {
        self.requests = 0;
        self.input_tokens = 0;
        self.output_tokens = 0;
        self.cached_tokens = 0;
    }
}

pub(crate) fn push_capped<T>(queue: &mut VecDeque<T>, value: T) {
    if queue.len() >= 60 {
        queue.pop_front();
    }
    queue.push_back(value);
}

#[cfg(test)]
mod throughput_tests {
    use super::*;

    #[test]
    fn throughput_keeps_phase_gaps_and_freezes_after_live_output() {
        let mut history = ThroughputHistory::default();
        let idle = ThroughputSample::default();
        history.observe(
            ThroughputSample {
                prefill: Some(1200.0),
                ..idle
            },
            None,
        );
        history.observe(
            ThroughputSample {
                decode: Some(40.0),
                ..idle
            },
            None,
        );
        let completed = CompletedThroughput {
            time: Some(100.0),
            count: 1,
            speed: ThroughputSample {
                decode: Some(38.0),
                prefill: Some(1100.0),
            },
        };
        for _ in 0..65 {
            history.observe(idle, Some(&completed));
        }
        assert_eq!(history.samples.len(), 2);
        assert_eq!(history.samples[0].decode, None);
        assert_eq!(history.samples[1].prefill, None);
        assert_eq!(history.latest.decode, Some(40.0));
        assert_eq!(history.latest.prefill, Some(1200.0));

        // A request completed between polls is shown once and can resume the chart.
        let next = CompletedThroughput {
            time: Some(200.0),
            count: 2,
            speed: ThroughputSample {
                decode: Some(45.0),
                prefill: None,
            },
        };
        history.observe(idle, Some(&next));
        history.observe(idle, Some(&next));
        assert_eq!(history.samples.len(), 3);
        assert_eq!(history.latest.decode, Some(45.0));
        assert_eq!(history.latest.prefill, Some(1200.0));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineState {
    Active,
    Update,
    Retained,
}

#[derive(Debug, Clone)]
pub struct EngineVersion {
    pub raw: String,
    pub version: String,
    pub state: EngineState,
    pub detail: String,
    pub note: String,
    pub size: String,
}

#[derive(Debug, Clone)]
pub struct EngineFamily {
    pub name: String,
    pub component: String,
    pub description: String,
    pub badge: Option<String>,
    pub versions: Vec<EngineVersion>,
    pub used_by: usize,
    pub shared: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub locale: Locale,
    pub window_width: f32,
    pub window_height: f32,
    pub model_dir: String,
    pub engine_dir: String,
    pub proxy: String,
    pub update_source: String,
    /// 模型文件下载来源：auto / huggingface / modelscope。空或 None 表示沿用 CLI 自己的设置。
    #[serde(default)]
    pub download_source: Option<String>,
    pub autostart: bool,
    pub auto_update: bool,
    pub auto_delete_old: bool,
    pub default_profile_id: Option<u64>,
    /// 用户删除过配置的已安装模型（运行配置路径的 source_key）。刷新模型列表时不再为它们
    /// 自动生成配置；模型被卸载后自动遗忘，重新安装会再次生成。
    #[serde(default)]
    pub dismissed_sources: Vec<String>,
}

/// 新配置的默认监听端口：8080 起按序号递增，夹在合法端口范围内（不会溢出 u16）。
pub fn default_port(offset: u64) -> String {
    8080u64
        .saturating_add(offset)
        .min(u64::from(u16::MAX))
        .to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Settings {
    pub fn defaults() -> Self {
        Self {
            locale: Locale::Zh,
            window_width: 1280.0,
            window_height: 800.0,
            model_dir: String::new(),
            engine_dir: String::new(),
            proxy: String::new(),
            update_source: "https://github.com/Niko1221/Strata/releases".to_owned(),
            download_source: None,
            autostart: false,
            auto_update: true,
            auto_delete_old: true,
            default_profile_id: None,
            dismissed_sources: Vec::new(),
        }
    }

    pub fn models_dir(&self) -> PathBuf {
        let path = self.model_dir.trim();
        if path.is_empty() {
            default_models_root()
        } else {
            app_install_root().join(path)
        }
    }

    /// 下载来源；未设置时交给 CLI 的 download-source.json 决定。
    pub fn download_source_choice(&self) -> &str {
        match self.download_source.as_deref() {
            Some("huggingface") => "huggingface",
            Some("modelscope") => "modelscope",
            _ => "auto",
        }
    }

    pub fn components_dir(&self) -> PathBuf {
        asset_dir(&self.engine_dir, "components")
    }
}

fn asset_dir(configured: &str, default: &str) -> PathBuf {
    let path = configured.trim();
    if path.is_empty() {
        app_install_root().join(default)
    } else {
        app_install_root().join(path)
    }
}

/// 发布版以 exe 目录为根；标准 Cargo Debug 构建沿用工作区根目录。
pub fn app_install_root() -> PathBuf {
    let exe = std::env::current_exe().expect("cannot locate Strata Base UI executable");
    let exe_dir = exe.parent().expect("executable has no parent directory");
    #[cfg(debug_assertions)]
    if let Some(project) = exe_dir
        .ancestors()
        .find(|dir| dir.ends_with("target/debug"))
        .and_then(|debug_dir| debug_dir.ancestors().nth(2))
        .filter(|project| project.join("Cargo.toml").is_file())
    {
        return project.to_path_buf();
    }
    exe_dir.to_path_buf()
}

/// 默认模型目录：`<程序目录>\cli\models`（开发时即 `<项目根>\cli\models`）。
pub fn default_models_root() -> PathBuf {
    default_portable_root().join("models")
}

/// 默认引擎/组件目录：`<程序目录>\components`（开发时即 `<项目根>\components`）。
pub fn default_components_root() -> PathBuf {
    app_install_root().join("components")
}

/// 默认便携目录：`<程序目录>\cli`（开发时即 `<项目根>\cli`），放 CLI 运行数据与默认模型目录。
pub fn default_portable_root() -> PathBuf {
    app_install_root().join("cli")
}

/// 由 CLI 根反推程序根：`...\cli` 的上一级，其它路径原样返回。
pub fn install_root_for(portable_root: &Path) -> &Path {
    match portable_root.file_name() {
        Some(name) if name.eq_ignore_ascii_case("cli") => {
            portable_root.parent().unwrap_or(portable_root)
        }
        _ => portable_root,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warn,
    Ok,
    Error,
    Ready,
    Command,
}

#[derive(Debug, Clone)]
pub struct LogLine {
    pub time: String,
    pub level: LogLevel,
    pub text: String,
}

pub fn fmt_duration(secs: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

pub fn fmt_int(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn fmt_gb(value: f32) -> String {
    format!("{value:.1}")
}

pub fn default_profiles() -> Vec<Profile> {
    let mut default = Profile::new(1, "default", "Qwen3-8B", "Q4_K_M", 32, "8080", Scope::Local);
    default.user_args.push(ArgPair {
        key: "--no-mmap".to_owned(),
        value: String::new(),
    });

    let mut coder = Profile::new(
        2,
        "coder",
        "Qwen2.5 Coder 7B",
        "Q5_K_M",
        32,
        "8081",
        Scope::Local,
    );
    coder.dirty = true;

    let gemma = Profile::new(3, "gemma-lan", "Gemma 3 4B", "Q8_0", 16, "8082", Scope::Lan);

    vec![default, coder, gemma]
}

pub fn default_engines() -> Vec<EngineFamily> {
    vec![
        EngineFamily {
            name: "Qwen 及通用模型".to_owned(),
            component: "strata-engine".to_owned(),
            description:
                "供 Qwen3.8-Flash-Next、Qwen3.6-35B-A3B 等共用；更新与回滚只作用于这一个族。"
                    .to_owned(),
            badge: Some("已激活 · v0.1.74 · CUDA 12".to_owned()),
            versions: vec![
                EngineVersion {
                    raw: "0.1.75".to_owned(),
                    version: "v0.1.75".to_owned(),
                    state: EngineState::Update,
                    detail: "CUDA 12 · sm_80+".to_owned(),
                    note: "下载 824 MB · 更新前需停止当前服务 · 更新后保留 v0.1.74 以便回滚"
                        .to_owned(),
                    size: "824 MB".to_owned(),
                },
                EngineVersion {
                    raw: "0.1.74".to_owned(),
                    version: "v0.1.74".to_owned(),
                    state: EngineState::Active,
                    detail: "CUDA 12 · sm_80+".to_owned(),
                    note: "当前正在使用 · 签名与文件校验通过 · 正在使用的引擎不可删除".to_owned(),
                    size: "801 MB".to_owned(),
                },
                EngineVersion {
                    raw: "0.1.73".to_owned(),
                    version: "v0.1.73".to_owned(),
                    state: EngineState::Retained,
                    detail: "CUDA 12 · sm_80+".to_owned(),
                    note: "上一个可用版本 · 801 MB · 回滚后仍保留 v0.1.74".to_owned(),
                    size: "801 MB".to_owned(),
                },
            ],
            used_by: 3,
            shared: true,
        },
        EngineFamily {
            name: "Qwen4-35B-A3B 专属引擎".to_owned(),
            component: "strata-q4-lite".to_owned(),
            description:
                "供 qwen4exp_q4_lite 几何的 Qwen4-35B-A3B 使用；装在 components\\shapes\\q4_lite\\engine\\，与通用引擎互不替换。"
                    .to_owned(),
            badge: Some("已激活 · v0.1.77 · CUDA 12".to_owned()),
            versions: vec![
                EngineVersion {
                    raw: "0.1.77".to_owned(),
                    version: "v0.1.77".to_owned(),
                    state: EngineState::Active,
                    detail: "CUDA 12 · sm_89+".to_owned(),
                    note: "当前正在使用 · 模型首次启动时下载 · 签名与文件校验通过".to_owned(),
                    size: "1.2 GB".to_owned(),
                },
                EngineVersion {
                    raw: "0.1.75.1".to_owned(),
                    version: "v0.1.75.1".to_owned(),
                    state: EngineState::Retained,
                    detail: "CUDA 12 · sm_89+".to_owned(),
                    note: "上一个可用版本 · 1.2 GB · 只影响使用该几何的模型".to_owned(),
                    size: "1.2 GB".to_owned(),
                },
            ],
            used_by: 1,
            shared: false,
        },
    ]
}

pub fn default_logs() -> Vec<LogLine> {
    let lines = [
        (
            "10:41:55",
            LogLevel::Info,
            "runtime started · pid 18420 · runtime\\current\\strata.exe",
        ),
        (
            "10:41:58",
            LogLevel::Info,
            "update check · no newer CLI or engine for this computer",
        ),
        (
            "10:42:09",
            LogLevel::Info,
            "serve · profile default · parallel 1 · host 127.0.0.1 · port 8080",
        ),
        (
            "10:42:12",
            LogLevel::Warn,
            "draft layer not found; starting without MTP",
        ),
        (
            "10:42:15",
            LogLevel::Info,
            "engine verified · strata-engine v0.1.74 · CUDA 12 · signature and hashes ok",
        ),
        (
            "10:42:17",
            LogLevel::Info,
            "model loaded in 4.2 s · Qwen3-8B · Q4_K_M · context 32768",
        ),
        (
            "10:42:18",
            LogLevel::Ready,
            "service listening at http://127.0.0.1:8080/v1",
        ),
        (
            "10:42:20",
            LogLevel::Command,
            "$ strata status --profile default",
        ),
        (
            "",
            LogLevel::Command,
            "state=ready  port=8080  model=qwen3-8b  uptime=01:24:16",
        ),
    ];

    lines
        .into_iter()
        .map(|(time, level, text)| LogLine {
            time: time.to_owned(),
            level,
            text: text.to_owned(),
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct DiscoveredModel {
    pub id: String,
    pub name: String,
    pub source_config: String,
    pub context_tokens: Option<u32>,
    pub aliases: String,
    pub drafting: Drafting,
    pub images: bool,
    pub vision_gpu: bool,
    pub model_id: String,
    pub engine_component: String,
    /// 上游 `models list` 标注的自有构建（`"custom": true`）。
    pub custom: bool,
    /// 自有构建按哪个官方家族运行（`base_family`），例如 `qwen4-35b-a3b`。
    pub base_family: String,
    /// 自有构建按哪个官方规格运行（`base_model`），例如 `UD-Q4_K_XL`。
    pub base_model: String,
    /// 自有构建权重文件的实际字节数（`custom_bytes`），未知时为 `None`。
    pub custom_bytes: Option<u64>,
}

/// Strata 模型目录中的一个家族（如 `Qwen4-35B-A3B`），`title` 是界面展示名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogFamily {
    pub family: String,
    pub title: String,
    pub sizes: Vec<CatalogSize>,
}

/// 家族下的一个量化/构建；`id` 与 `strata models list` 的模型 id 一致，用来匹配已安装配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSize {
    pub id: String,
    pub label: String,
    pub installed: bool,
    /// 上游 `setup.py --family` 的家族键；分组展示后仍保留原始键。
    pub family: String,
    /// 上游 `setup.py --model` 的原始量化/构建名（不含展示用的版本前缀）。
    pub model: String,
    /// 该量化是否支持图片输入；不支持时界面不应提供开启选项。
    pub images: bool,
    /// 第三方仓库构建的 id（`third_party::build`）；`None` 表示上游官方目录。
    pub third_party: Option<String>,
}

/// 模型下拉项：`id` 用于回查清单，`label` 是去掉量化后缀的展示名。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelChoice {
    pub id: String,
    pub label: String,
    /// 仅用于下拉展示的后缀（例如「已下载」），不参与匹配。
    pub note: String,
    /// 上游自有构建（`strata install --gguf-dir --custom-label`）：下拉里排在官方模型之后。
    pub custom: bool,
}

impl ModelChoice {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            note: String::new(),
            custom: false,
        }
    }

    /// 给下拉项附加展示后缀；`label` 本身保持干净，仍可用于匹配。
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    /// 标记为自有构建，排序时排在官方模型之后。
    pub fn with_custom(mut self) -> Self {
        self.custom = true;
        self
    }
}

impl std::fmt::Display for ModelChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.note.is_empty() {
            f.write_str(&self.label)
        } else {
            write!(f, "{}  ·  {}", self.label, self.note)
        }
    }
}

pub fn profile_id_for(model: &str) -> String {
    let mut out = String::from("baseui-");
    let mut last_dash = false;
    for ch in model.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && out.len() > 7 {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 56 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out == "baseui-" {
        out.push_str("profile");
    }
    out
}

#[cfg(test)]
mod draft_plan_tests {
    use super::*;

    fn plan(choice: &str, drafter: &str, mtp_needed: bool) -> DraftPlan {
        DraftPlan {
            needed: true,
            serves: true,
            choice: choice.to_owned(),
            drafter: drafter.to_owned(),
            mtp_needed,
            ..DraftPlan::default()
        }
    }

    #[test]
    fn download_drafter_follows_the_choice_not_the_fallback() {
        // 选了 DFlash2 但还没下载：引擎暂时退回 MTP，提示仍应是 DFlash2。
        let dflash = plan("dflash2", "mtp", false);
        assert_eq!(dflash.download_drafter(), "dflash2");
        assert!(dflash.blocks_start());

        // 选 MTP。
        assert_eq!(plan("mtp", "mtp", true).download_drafter(), "mtp");

        // 旧版 CLI 没有解析后的 choice 时，退回引擎实际会用的草稿。
        assert_eq!(plan("", "dflash2", false).download_drafter(), "dflash2");
        assert_eq!(plan("auto", "mtp", true).download_drafter(), "mtp");
    }
}
