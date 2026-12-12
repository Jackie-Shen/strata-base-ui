//! 应用状态机与消息调度。UI 只发意图、读取快照。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::{Task, window};

use crate::cli::{self, Cli, RunOptions};
use crate::gateway;
use crate::hardware;
use crate::i18n::{Lang, Locale};
use crate::model::*;
use crate::platform;
use crate::service::{self, RuntimeInfo};
use crate::storage;
use crate::telemetry::{self, Telemetry};
use crate::tray;

#[derive(Debug, Clone)]
pub enum Dialog {
    Connect,
    /// 待确认局域网启动的配置 id。
    ConfirmLan {
        profile: u64,
    },
    RemoveArg {
        index: usize,
    },
    RemoveProfile,
    RemoveEngine {
        engine: String,
    },
    History,
    UpdatePlan,
    Download,
    CloseConfirm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathTarget {
    ModelDir,
    EngineDir,
    RelocateModel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliState {
    Checking,
    Ready,
    Missing,
    Error,
}

#[derive(Debug, Clone)]
pub enum Message {
    Navigate(Page),
    SetScenario(Scenario),
    SetLocale(Locale),
    ToggleLocale,
    Tick,
    DownloadsPolled(u64, Result<serde_json::Value, String>),
    LocalHardwareLoaded(hardware::LocalHardware),

    CliReady(Option<Cli>),
    ModelsLoaded(Result<Vec<DiscoveredModel>, String>),
    CatalogLoaded(Result<Vec<CatalogFamily>, String>),
    EnginesLoaded(Result<Vec<EngineFamily>, String>),
    ProfileSynced(Result<(), String>),
    ServiceAction,
    ToggleSelected,
    StartConfirmed(u64),
    RestartService,
    UnloadModel,
    ServiceStarted {
        profile: u64,
        result: Result<RuntimeInfo, String>,
    },
    ServiceRestarted {
        profile: u64,
        result: Result<RuntimeInfo, String>,
    },
    ServiceStopped(Result<RuntimeInfo, String>),
    ServiceStatus(u64, Result<RuntimeInfo, String>),
    ServiceSettled(ServicePhase),
    GatewayClosed {
        seq: u64,
        host: String,
        external: u16,
        error: Option<String>,
    },
    TelemetryLoaded(u64, Result<Telemetry, String>),
    CopyBaseUrl,
    ToggleKeyVisibility,

    OpenDialog(Dialog),
    CloseDialog,
    LanAddressLoaded(Option<String>),

    SelectProfile(usize),
    NewProfile,
    SaveProfile,
    RequestRemoveProfile,
    ConfirmRemoveProfile,
    SetDefaultProfile,
    EditorName(String),
    EditorModel(ModelChoice),
    EditorQuant(ModelChoice),
    EditorContext(u32),
    EditorParallel(String),
    EditorAliases(String),
    EditorDrafting(Drafting),
    EditorImages(bool),
    EditorVisionGpu(bool),
    EditorScope(Scope),
    EditorPort(String),
    EditorApiKey(String),
    ArgKey(usize, String),
    ArgValue(usize, String),
    AddArg,
    RequestRemoveArg(usize),
    ConfirmRemoveArg,
    RelocateModel,

    PickPath(PathTarget),
    PathPicked(PathTarget, Option<String>),
    ModelDir(String),
    EngineDir(String),
    RestoreModelDir,
    RestoreEngineDir,
    CheckSpace,
    RefreshEngines,
    BeginDownload,
    CancelDownload,
    DownloadProgress(u64, DownloadEvent),
    DraftPlanLoaded(u64, Result<serde_json::Value, String>),
    CheckUpdates,
    CheckRuntimeUpdate,
    RuntimeUpdateChecked(Result<serde_json::Value, String>),
    InstallRuntimeUpdate,
    CheckEngineUpdate(String),
    EngineUpdateChecked(String, Result<serde_json::Value, String>),
    InstallUpdate,
    UpdateChecked(Result<serde_json::Value, String>),
    VerifyEngine(String),
    OperationDone(String, Result<serde_json::Value, String>),
    RollbackEngine(String),
    DeleteEngine(String),
    RequestRemoveEngine(String),
    ConfirmRemoveEngine,

    Proxy(String),
    UpdateSource(String),
    SetDownloadSource(String),
    ToggleAutostart(bool),
    SetAutoUpdate(bool),
    SetAutoDeleteOld(bool),
    RestoreDefaults,
    HistoryAction(String),
    OpenReleases,

    ClearLogs,
    CopyLogs,
    CopyText(String),
    WindowOpened(window::Id),
    WindowClose(window::Id),
    WindowResized(iced::Size),
    WindowFocused,
    MinimizeToTray,
    TrayStarted(bool),
    RequestQuit,
    QuitAfterStop,
    TrayAction(tray::Action),
    ExternalProbed(Option<(String, String)>),
}

enum StopAction {
    Pause,
    Unload,
    /// 停止后启动的配置 id。
    SwitchTo(u64),
}

/// 右上角任务通知里由 `strata downloads` 回报的真实下载进度。
#[derive(Debug, Clone, Copy, Default)]
pub struct TaskProgress {
    pub percent: f32,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub eta_s: Option<u64>,
    pub verifying: bool,
}

/// 右上角任务通知：启动、卸载、下载/更新等耗时操作的真实状态。
#[derive(Debug, Clone)]
pub struct TaskNotice {
    pub id: u64,
    pub title: String,
    pub detail: String,
    pub started: Instant,
    pub progress: Option<TaskProgress>,
}

/// 下载的目标：模型库中尚未安装的那个量化，以及上游安装器需要的家族/构建名。
#[derive(Debug, Clone)]
pub struct DownloadTarget {
    pub family: String,
    pub model: String,
    pub title: String,
    pub quant: String,
    /// 第三方仓库构建 id；`None` 走上游 `strata install`。
    pub third_party: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Running,
    Done,
    Failed,
    Stopped,
}

#[derive(Debug, Clone)]
pub struct DownloadStep {
    pub title: String,
    pub state: StepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    Running,
    Done,
    Failed,
    Stopped,
}

/// 下载弹窗的状态：模型 / 预测草稿 / 引擎的分步进度。
#[derive(Debug, Clone)]
pub struct DownloadJob {
    /// 发起下载时选中的配置 id（稳定，不随删除/重排变化）。
    pub profile_id: u64,
    /// 本次下载的序号：用来丢弃停止后旧任务迟到的进度事件。
    pub seq: u64,
    pub title: String,
    pub target: DownloadTarget,
    pub steps: Vec<DownloadStep>,
    pub current: String,
    pub progress: Option<TaskProgress>,
    pub detail: String,
    pub state: DownloadState,
    /// 本次只下载预测草稿（模型本来已安装）。
    pub draft_only: bool,
    /// 弹窗打开时间，用于无字节进度（例如引擎组件准备）时显示不定进度条。
    pub started: Instant,
}

/// 所选配置的预测草稿检查。key 与选中的配置/选择/运行配置一致时才可用，避免切换后显示旧结果。
#[derive(Debug, Clone)]
pub struct DraftCheck {
    pub seq: u64,
    pub profile_id: u64,
    pub drafting: Drafting,
    pub source_config: Option<String>,
    pub loading: bool,
    pub plan: Option<DraftPlan>,
    pub error: Option<String>,
}

/// 后台安装器（`strata install --output jsonl` 与 `strata drafting fetch`）回报的事件。
#[derive(Debug, Clone)]
pub enum DownloadEvent {
    Step(String),
    /// 安装器确认图片编码器（mmproj）已就绪（本次下载或复用已有文件）。
    VisionEncoder,
    Progress {
        label: String,
        done: u64,
        total: u64,
    },
    Detail(String),
    Finished {
        ok: bool,
        message: String,
    },
}

/// 正在运行的下载安装器的控制句柄：停止按钮和退出应用都通过它结束整棵进程树。
#[derive(Default)]
struct DownloadControl {
    cancelled: AtomicBool,
    job: Mutex<Option<Arc<platform::ProcessJob>>>,
    pid: Mutex<Option<u32>>,
}

impl DownloadControl {
    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn bind_job(&self, job: Arc<platform::ProcessJob>) {
        if let Ok(mut slot) = self.job.lock() {
            *slot = Some(job);
        }
    }

    fn set_pid(&self, pid: Option<u32>) {
        if let Ok(mut slot) = self.pid.lock() {
            *slot = pid;
        }
    }

    fn clear(&self) {
        if let Ok(mut slot) = self.job.lock() {
            *slot = None;
        }
        self.set_pid(None);
    }

    /// 立即停止：优先结束 Job（连同所有派生下载进程），Job 不可用时退回 taskkill 进程树。
    fn stop(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let job = self.job.lock().ok().and_then(|slot| slot.clone());
        if let Some(job) = job {
            job.terminate();
        } else if let Some(pid) = self.pid.lock().ok().and_then(|slot| *slot) {
            platform::kill_process_tree(pid);
        }
    }
}

pub struct App {
    pub page: Page,
    pub locale: Locale,
    pub scenario: Scenario,
    pub phase: ServicePhase,
    /// 运行中（或启动中）实例对应的配置 id；用 id 而不是列表下标，删除/重排配置后仍指向同一配置。
    pub service_profile: Option<u64>,
    last_started_profile_id: Option<u64>,
    active_profile: Option<Profile>,
    pub uptime_secs: u64,
    pub profiles: Vec<Profile>,
    /// 最近一次落盘的配置快照；用于丢弃未保存草稿，避免草稿覆盖已保存值。
    saved_profiles: Vec<Profile>,
    pub selected: usize,
    pub metrics: Metrics,
    pub chart_revision: u64,
    local_hardware: hardware::LocalHardware,
    pub engines: Vec<EngineFamily>,
    pub settings: Settings,
    pub logs: Vec<LogLine>,
    pub dialog: Option<Dialog>,
    pub download: Option<DownloadJob>,
    download_control: Option<Arc<DownloadControl>>,
    download_seq: u64,
    pub toast: Option<(String, Instant)>,
    demo_tick: u64,
    /// 暂停当前实例后要启动的配置 id。
    pub pending_start: Option<u64>,
    pub state_dirty: bool,
    pub settings_dirty: bool,
    pub show_key: bool,
    pub connect_lan_ip: Option<String>,
    pub last_update_info: Option<serde_json::Value>,
    pub runtime_update_info: Option<serde_json::Value>,
    pub engine_update: Option<String>,

    pub cli: Option<Cli>,
    pub cli_state: CliState,
    pub cli_version: String,
    pub available_models: Vec<DiscoveredModel>,
    /// Strata 的完整模型目录（家庭 + 量化），模型/量化下拉框的数据源。
    pub catalog: Vec<CatalogFamily>,
    pub(crate) model_options: crate::ui::models::ModelOptions,
    pub service_api_url: Option<String>,
    /// 前置网关：对外端口 = 配置端口，转发到 CLI 的随机端口。
    gateway: Option<gateway::GatewayHandle>,
    /// 对外地址变更时，等旧监听真正退出后再绑定。
    gateway_pending: Option<(String, u16, u16)>,
    gateway_seq: u64,
    /// 绑定失败的地址；同样的地址不再自动重试，直到服务重启或配置保存。
    gateway_failed: Option<(String, u16)>,
    pub service_api_key: String,
    pub external_model: String,
    pub service_instance: String,
    pub service_owner: String,
    pub service_child_pid: Option<u32>,
    pub engine_version: String,
    telemetry_in_flight: bool,
    status_in_flight: bool,
    observation_generation: u64,
    last_telemetry_poll: Option<Instant>,
    last_status_poll: Option<Instant>,
    last_download_poll: Option<Instant>,
    last_ram_sample: Option<Instant>,
    pub last_telemetry_sample: Option<Instant>,
    pub window_visible: bool,
    /// 主窗口句柄；关闭确认里最小化到托盘时用它隐藏窗口。
    window_id: Option<window::Id>,
    pub telemetry_failures: u32,
    pub external_probe_in_flight: bool,
    pub last_external_probe: Instant,
    pub tray_active: bool,
    /// 关闭时补启动托盘的请求进行中，避免连续点关闭重复启动。
    tray_retry_pending: bool,
    /// 正在停止服务并退出；期间忽略再次关闭/最小化。
    quitting: bool,
    pub last_update_check: Option<String>,
    pub engine_busy: bool,
    pub checking_updates: bool,
    pub auto_check: bool,
    /// 更新安装到程序目录后，成功后把引擎目录切过去。
    pub pending_portable_engine: Option<String>,
    /// 页头任务通知（运行中/完成/失败）。
    pub tasks: Vec<TaskNotice>,
    task_seq: u64,
    start_task: Option<u64>,
    stop_task: Option<u64>,
    engine_task: Option<u64>,
    downloads_in_flight: bool,
    /// 当前选中配置的草稿文件检查（MTP / DFlash2）。
    draft_check: Option<DraftCheck>,
    draft_check_seq: u64,
}

/// 已绑定配置在模型列表刷新时，只同步由安装记录派生的字段。
/// 图片输入开关和编码器设备是用户保存的配置（profiles.json），
/// 不能拿安装记录里的默认值覆盖，否则保存后重启会回退。
fn refresh_discovered_metadata(profile: &mut Profile, model: &DiscoveredModel) {
    profile.model = service::model_display_name(&model.name);
    profile.quant = service::quant_for_name(&model.name);
    profile.model_id = if model.model_id.is_empty() {
        model.id.clone()
    } else {
        model.model_id.clone()
    };
    profile.engine_component = model.engine_component.clone();
    profile.custom = model.custom;
    profile.custom_base = if model.custom {
        service::custom_base_label(&model.base_family, &model.base_model)
    } else {
        String::new()
    };
}

/// 生成要落盘的配置列表：未保存草稿用上次落盘快照代替，从未保存过的新配置不写入。
/// 这样退出、刷新模型或保存其他配置时，不会把编辑中的草稿偷偷变成已保存配置。
fn profiles_for_disk(profiles: &[Profile], saved: &[Profile]) -> Vec<Profile> {
    let mut out = Vec::with_capacity(profiles.len());
    for profile in profiles {
        if !profile.dirty {
            out.push(profile.clone());
        } else if let Some(snapshot) = saved.iter().find(|saved| saved.id == profile.id) {
            let mut snapshot = snapshot.clone();
            snapshot.dirty = false;
            out.push(snapshot);
        }
    }
    out
}

/// 把一个已安装模型的元数据写入配置（不处理 CLI profile 名的唯一性）。
fn apply_discovered(profile: &mut Profile, model: &DiscoveredModel) {
    profile.model = service::model_display_name(&model.name);
    profile.model_id = if model.model_id.is_empty() {
        model.id.clone()
    } else {
        model.model_id.clone()
    };
    profile.source_config = Some(model.source_config.clone());
    profile.local_path = None;
    profile.quant = service::quant_for_name(&model.name);
    if let Some(tokens) = model.context_tokens {
        profile.context = (tokens / 1024).max(1);
    }
    profile.aliases = model.aliases.clone();
    // API Key 只由用户在本应用设置，不从上游安装记录导出（设计 §7.2）；绑定模型时保留配置原有 Key。
    profile.drafting = model.drafting;
    profile.images = model.images;
    profile.vision_gpu = model.vision_gpu;
    profile.missing = false;
    profile.engine_component = model.engine_component.clone();
    profile.custom = model.custom;
    profile.custom_base = if model.custom {
        service::custom_base_label(&model.base_family, &model.base_model)
    } else {
        String::new()
    };
}

impl App {
    pub fn new() -> (Self, Task<Message>) {
        let mut settings = storage::load_settings().unwrap_or_default();
        settings.autostart = platform::autostart_enabled();
        let probe_root = crate::model::default_portable_root();
        let config_dir = storage::app_dir();
        let storage_error =
            storage::prepare_cli_asset_paths(&probe_root, &config_dir, &mut settings).err();
        let saved_download_source = settings.download_source.clone();
        if settings.download_source.is_none() {
            settings.download_source = storage::load_download_source();
        }
        let mut profiles = storage::load_profiles().unwrap_or_else(|| {
            if dev_env("STRATA_PAGE").is_some() {
                default_profiles()
            } else {
                vec![service::blank_profile(1)]
            }
        });
        for profile in &mut profiles {
            if let Some(source) = profile.source_config.as_deref() {
                profile.missing = !std::path::Path::new(source).is_file();
            } else if let Some(local) = profile.local_path.as_deref() {
                profile.missing = !std::path::Path::new(local).is_file();
            }
        }
        let saved_default = settings.default_profile_id;
        settings.default_profile_id = saved_default.filter(|id| {
            profiles
                .iter()
                .any(|profile| profile.id == *id && !profile.cli_profile.is_empty())
        });
        let settings_dirty = settings.default_profile_id != saved_default
            || settings.download_source != saved_download_source;

        let page = match dev_env("STRATA_PAGE").as_deref() {
            Some("models") => Page::Models,
            Some("engines") => Page::Engines,
            Some("settings") => Page::Settings,
            Some("logs") => Page::Logs,
            _ => Page::Overview,
        };
        let locale = if dev_env("STRATA_LANG").as_deref() == Some("en") {
            Locale::En
        } else {
            settings.locale
        };
        let dialog = match dev_env("STRATA_DIALOG").as_deref() {
            Some("connect") => Some(Dialog::Connect),
            Some("lan") => Some(Dialog::ConfirmLan {
                profile: profiles.first().map(|profile| profile.id).unwrap_or(0),
            }),
            Some("remove-profile") => Some(Dialog::RemoveProfile),
            Some("remove-arg") => Some(Dialog::RemoveArg { index: 0 }),
            Some("history") => Some(Dialog::History),
            Some("update-plan") => Some(Dialog::UpdatePlan),
            _ => None,
        };

        let tray_active = tray::start();
        let window_visible = !(tray_active && std::env::args().any(|arg| arg == "--tray"));
        let mut app = Self::assemble(
            settings,
            profiles,
            page,
            locale,
            dialog,
            tray_active,
            window_visible,
            settings_dirty,
        );

        // 低完整性目录（常见于安全软件解压出的程序）无法注册托盘图标。
        // 明确告知用户原因，避免窗口行为看起来像“托盘坏了”。
        if !tray_active && tray::low_integrity() {
            app.log(
                LogLevel::Warn,
                "system tray unavailable: app runs from a low integrity folder",
            );
            let hint = app.lang().toast_tray_low_integrity();
            app.toast(hint);
        }

        // 截图/联调辅助：STRATA_TASK=running|all 预置任务卡片。
        match dev_env("STRATA_TASK").as_deref() {
            Some("running") => {
                let title = app.lang().task_download_runtime();
                let id = app.begin_task(title, "Strata runtime v0.2.30".to_owned());
                if let Some(task) = app.tasks.iter_mut().find(|task| task.id == id) {
                    task.progress = Some(TaskProgress {
                        percent: 42.0,
                        done_bytes: 4_200_000_000,
                        total_bytes: 10_000_000_000,
                        speed_bps: 18_300_000,
                        eta_s: Some(320),
                        verifying: false,
                    });
                }
            }
            Some("all") => {
                let title = app.lang().task_start();
                app.begin_task(title, "iq3_s · Qwen3.8-Flash-Next");
                let title = app.lang().task_download_runtime();
                app.begin_task(title, "Strata runtime v0.2.30");
            }
            _ => {}
        }

        app.log(LogLevel::Info, "Strata 启动 · 正在探测 Strata 运行时");
        app.log(
            if tray_active {
                LogLevel::Ok
            } else {
                LogLevel::Info
            },
            if tray_active {
                "system tray ready"
            } else {
                "system tray disabled or unavailable"
            },
        );
        let probe = if let Some(error) = storage_error {
            app.cli_state = CliState::Error;
            app.log(LogLevel::Error, format!("portable storage · {error}"));
            app.toast(app.lang().portable_storage_error());
            Task::none()
        } else {
            let options = app.run_options();
            Task::perform(
                async move {
                    match tokio::task::spawn_blocking(move || cli::discover(&probe_root))
                        .await
                        .ok()
                        .flatten()
                    {
                        Some(candidate) => Cli::probe(candidate, &options).await,
                        None => None,
                    }
                },
                Message::CliReady,
            )
        };
        let hardware = Task::perform(
            async {
                tokio::task::spawn_blocking(hardware::sample)
                    .await
                    .unwrap_or_default()
            },
            Message::LocalHardwareLoaded,
        );
        (app, Task::batch([probe, hardware]))
    }

    /// 只组装状态、不做任何 IO / 托盘 / 子进程副作用；`new` 与单元测试共用。
    fn assemble(
        settings: Settings,
        profiles: Vec<Profile>,
        page: Page,
        locale: Locale,
        dialog: Option<Dialog>,
        tray_active: bool,
        window_visible: bool,
        settings_dirty: bool,
    ) -> Self {
        let selected = 0;
        let mut saved_profiles = profiles.clone();
        for profile in &mut saved_profiles {
            profile.dirty = false;
        }
        Self {
            page,
            locale,
            scenario: Scenario::Stopped,
            phase: ServicePhase::Stopped,
            service_profile: None,
            last_started_profile_id: None,
            active_profile: None,
            uptime_secs: 0,
            profiles,
            saved_profiles,
            selected,
            metrics: Metrics::blank(),
            chart_revision: 0,
            local_hardware: hardware::LocalHardware::default(),
            engines: Vec::new(),
            settings,
            logs: Vec::new(),
            dialog,
            download: None,
            download_control: None,
            download_seq: 0,
            toast: None,
            demo_tick: 0,
            pending_start: None,
            state_dirty: false,
            settings_dirty,
            show_key: false,
            connect_lan_ip: None,
            last_update_info: None,
            runtime_update_info: None,
            engine_update: None,
            cli: None,
            cli_state: CliState::Checking,
            cli_version: String::new(),
            available_models: Vec::new(),
            catalog: Vec::new(),
            model_options: Default::default(),
            service_api_url: None,
            gateway: None,
            gateway_pending: None,
            gateway_seq: 0,
            gateway_failed: None,
            service_api_key: String::new(),
            external_model: String::new(),
            service_instance: String::new(),
            service_owner: String::new(),
            service_child_pid: None,
            engine_version: String::new(),
            telemetry_in_flight: false,
            status_in_flight: false,
            observation_generation: 0,
            last_telemetry_poll: None,
            last_status_poll: None,
            last_download_poll: None,
            last_ram_sample: None,
            last_telemetry_sample: None,
            window_visible,
            window_id: None,
            telemetry_failures: 0,
            external_probe_in_flight: false,
            last_external_probe: Instant::now(),
            tray_active,
            tray_retry_pending: false,
            quitting: false,
            last_update_check: None,
            engine_busy: false,
            checking_updates: false,
            auto_check: false,
            pending_portable_engine: None,
            tasks: Vec::new(),
            task_seq: 0,
            start_task: None,
            stop_task: None,
            engine_task: None,
            downloads_in_flight: false,
            draft_check: None,
            draft_check_seq: 0,
        }
    }

    pub fn lang(&self) -> Lang {
        Lang::new(self.locale)
    }

    pub fn demo_mode(&self) -> bool {
        self.cli.is_none() && self.cli_state != CliState::Checking
    }

    pub fn cli_short_version(&self) -> String {
        self.cli
            .as_ref()
            .map(|cli| {
                cli.version
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or(&cli.version)
                    .to_owned()
            })
            .unwrap_or_else(|| "—".to_owned())
    }

    pub fn cli_entry(&self) -> String {
        self.cli
            .as_ref()
            .map(|cli| cli.launcher.to_string_lossy().to_string())
            .unwrap_or_else(|| "—".to_owned())
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    /// 开始一个任务卡片，返回任务 id。
    pub fn begin_task(&mut self, title: impl Into<String>, detail: impl Into<String>) -> u64 {
        self.task_seq = self.task_seq.wrapping_add(1);
        let id = self.task_seq;
        self.tasks.push(TaskNotice {
            id,
            title: title.into(),
            detail: detail.into(),
            started: Instant::now(),
            progress: None,
        });
        id
    }

    /// 任务结束时立即收起进度卡片。
    fn finish_task(&mut self, id: Option<u64>) {
        self.tasks.retain(|task| Some(task.id) != id);
    }

    /// 把 `strata downloads list` 的活动条目挂到下载类任务卡片上。
    fn apply_download_progress(&mut self, task_id: u64, value: &serde_json::Value) {
        let Some(task) = self.tasks.iter_mut().find(|task| task.id == task_id) else {
            return;
        };
        let Some(items) = value.get("items").and_then(serde_json::Value::as_array) else {
            return;
        };
        fn state(item: &serde_json::Value) -> &str {
            item.get("state")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
        }
        let item = items
            .iter()
            .rev()
            .find(|item| matches!(state(item), "running" | "verifying"))
            .or_else(|| items.iter().rev().find(|item| state(item) == "queued"));
        let Some(item) = item else {
            // 队列里没有活动下载了：退回不定进度，把“加载模型/启动实例”阶段如实展示。
            task.progress = None;
            return;
        };

        let done_bytes = item
            .get("done_bytes")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let total_bytes = item
            .get("total_bytes")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let progress = TaskProgress {
            percent: 100.0 * done_bytes as f32 / total_bytes.max(1) as f32,
            done_bytes,
            total_bytes,
            speed_bps: item
                .get("speed_bps")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            eta_s: item.get("eta_s").and_then(serde_json::Value::as_u64),
            verifying: item.get("phase").and_then(serde_json::Value::as_str) == Some("verifying")
                || state(item) == "verifying",
        };

        task.progress = Some(progress);
    }

    pub fn log(&mut self, level: LogLevel, text: impl Into<String>) {
        if self.logs.len() >= 200 {
            self.logs.remove(0);
        }
        self.logs.push(LogLine {
            time: clock_now(),
            level,
            text: text.into(),
        });
    }

    pub fn running_profile(&self) -> Option<&Profile> {
        let id = self.service_profile?;
        self.profiles.iter().find(|profile| profile.id == id)
    }

    fn profile_index(&self, id: u64) -> Option<usize> {
        self.profiles.iter().position(|profile| profile.id == id)
    }

    /// 列表中第 `index` 个配置是否就是当前运行（就绪/未就绪）的实例。
    pub fn is_running_index(&self, index: usize) -> bool {
        self.phase.is_ready()
            && self.service_profile.is_some()
            && self.profiles.get(index).map(|profile| profile.id) == self.service_profile
    }

    /// 局域网暴露必须配置 API Token（设计 §5）；缺失时阻止启动并带用户去补。
    fn block_lan_without_key(&mut self, index: usize) -> bool {
        let Some(profile) = self.profiles.get(index) else {
            return false;
        };
        if profile.scope != Scope::Lan || !profile.api_key.trim().is_empty() {
            return false;
        }
        self.toast(self.lang().lan_requires_key());
        self.log(
            LogLevel::Warn,
            "start blocked · LAN access needs an API token",
        );
        self.dialog = None;
        self.selected = index;
        self.page = Page::Models;
        true
    }

    pub fn quick_start_profile(&self) -> Option<(usize, &Profile)> {
        [
            self.last_started_profile_id,
            self.settings.default_profile_id,
        ]
        .into_iter()
        .flatten()
        .find_map(|id| {
            self.profiles
                .iter()
                .enumerate()
                .find(|(_, profile)| profile.id == id)
        })
    }

    pub fn runtime_profile(&self) -> Option<&Profile> {
        self.active_profile
            .as_ref()
            .or_else(|| self.running_profile())
    }

    pub fn telemetry_fresh(&self) -> bool {
        self.demo_mode()
            || self
                .last_telemetry_sample
                .is_some_and(|time| time.elapsed() < Duration::from_secs(5))
    }

    pub fn selected_profile(&self) -> &Profile {
        &self.profiles[self.selected.min(self.profiles.len().saturating_sub(1))]
    }

    pub fn selected_profile_mut(&mut self) -> &mut Profile {
        let index = self.selected.min(self.profiles.len().saturating_sub(1));
        &mut self.profiles[index]
    }

    /// 把一个已安装模型绑定到当前配置（来源配置、引擎、上下文等）。
    fn bind_model(&mut self, model: &DiscoveredModel) {
        let need_profile_id = self.selected_profile().cli_profile.trim().is_empty();
        let profile_id = self.selected_profile().id;
        let unique = if need_profile_id {
            self.unique_cli_profile(&profile_id_for(&model.id), profile_id)
        } else {
            String::new()
        };
        let profile = self.selected_profile_mut();
        apply_discovered(profile, model);
        if need_profile_id {
            profile.cli_profile = unique;
        }
        Self::normalize_drafting(profile);
    }

    /// 当前配置在模型目录中对应的量化；用于判断「启动」还是「下载」。
    pub fn selected_catalog_size(&self) -> Option<&CatalogSize> {
        let profile = self.selected_profile();
        self.catalog.iter().find_map(|family| {
            family.sizes.iter().find(|size| {
                (!profile.model_id.is_empty() && size.id.eq_ignore_ascii_case(&profile.model_id))
                    || (!profile.quant.is_empty()
                        && size.label.eq_ignore_ascii_case(&profile.quant)
                        && family.title.eq_ignore_ascii_case(&profile.model))
            })
        })
    }

    /// 官方模型都支持 MTP；第三方家族按 `third_party.json` 的 `mtp.enabled`，
    /// 未配置时沿用 `config/drafters.json` 的全局默认。
    pub fn mtp_available(&self) -> bool {
        self.third_party_drafter_available("mtp")
    }

    /// 官方模型都支持 DFlash2；第三方家族按 `third_party.json` 的 `dflash2.enabled`，
    /// 未配置时沿用 `config/drafters.json` 的全局默认。
    pub fn dflash_available(&self) -> bool {
        self.third_party_drafter_available("dflash2")
    }

    fn third_party_drafter_available(&self, mode: &str) -> bool {
        let profile = self.selected_profile();
        match crate::third_party::build(&profile.model_id) {
            Some((family, _)) => family.drafter_enabled(mode),
            None => true,
        }
    }

    /// 关闭了某种草稿方式时，把历史配置里已不可用的选择回退到仍可用的方式。
    fn normalize_drafting(profile: &mut Profile) -> bool {
        let (mtp, dflash) = match crate::third_party::build(&profile.model_id) {
            Some((family, _)) => (
                family.drafter_enabled("mtp"),
                family.drafter_enabled("dflash2"),
            ),
            None => (true, true),
        };
        let next = match profile.drafting {
            Drafting::Mtp if !mtp => Some(if dflash {
                Drafting::DFlash
            } else {
                Drafting::Off
            }),
            Drafting::DFlash if !dflash => Some(if mtp { Drafting::Mtp } else { Drafting::Off }),
            Drafting::Auto if !mtp => Some(if dflash {
                Drafting::DFlash
            } else {
                Drafting::Off
            }),
            Drafting::Auto if !dflash => Some(Drafting::Mtp),
            _ => None,
        };
        match next {
            Some(value) => {
                profile.drafting = value;
                true
            }
            None => false,
        }
    }

    /// 草稿检查的结果只有在配置/选择/运行配置都没变时才可信。
    fn selected_draft_check(&self) -> Option<&DraftCheck> {
        let profile = self.selected_profile();
        let check = self.draft_check.as_ref()?;
        (check.profile_id == profile.id
            && check.drafting == profile.drafting
            && check.source_config == profile.source_config)
            .then_some(check)
    }

    /// 选中的草稿检查结果；只有配置/选择/运行配置未变时才有值。
    pub fn selected_draft_plan(&self) -> Option<&DraftPlan> {
        self.selected_draft_check()
            .and_then(|check| check.plan.as_ref())
    }

    /// 选中的草稿方式是否需要先下载文件（仅当本机确实能运行该草稿）。
    pub fn draft_download_required(&self) -> bool {
        let profile = self.selected_profile();
        if !profile.drafting.needs_drafter() {
            return false;
        }
        self.selected_draft_check()
            .and_then(|check| check.plan.as_ref())
            .map(DraftPlan::blocks_start)
            .unwrap_or(false)
    }

    /// 正在检查所选草稿：此时启动按钮先等待检查结果。
    pub fn draft_check_pending(&self) -> bool {
        let profile = self.selected_profile();
        if !profile.drafting.needs_drafter() {
            return false;
        }
        self.selected_draft_check()
            .is_some_and(|check| check.loading)
    }

    /// 所选草稿检查失败（不影响其他配置，仅用于界面提示）。
    pub fn draft_check_error(&self) -> Option<&str> {
        let profile = self.selected_profile();
        if !profile.drafting.needs_drafter() {
            return None;
        }
        self.selected_draft_check()
            .and_then(|check| check.error.as_deref())
    }

    /// 已绑定/已安装，且不需要先下载所选草稿。
    pub fn selected_ready_to_start(&self) -> bool {
        self.selected_ready_to_start_without_draft() && !self.draft_download_required()
    }

    fn selected_ready_to_start_without_draft(&self) -> bool {
        let profile = self.selected_profile();
        let bound = profile.source_config.is_some() && !profile.missing;
        let installed = self
            .selected_catalog_size()
            .map(|size| size.installed)
            .unwrap_or(false);
        (bound || installed) && !profile.dirty
    }

    /// 当前配置是否需要下载（模型库里没有对应安装、也没有绑定运行配置）。
    pub fn download_target(&self) -> Option<DownloadTarget> {
        let profile = self.selected_profile();
        if profile.source_config.is_some() && !profile.missing {
            return None;
        }
        if profile.local_path.is_some() {
            return None;
        }
        let size = self.selected_catalog_size()?;
        if size.installed {
            return None;
        }
        let family = self
            .catalog
            .iter()
            .find(|family| family.sizes.iter().any(|s| s.id == size.id))?;
        Some(DownloadTarget {
            family: size.family.clone(),
            model: size.model.clone(),
            title: family.title.clone(),
            quant: size.label.clone(),
            third_party: size.third_party.clone(),
        })
    }

    /// 启动前把「已安装但未绑定」或「来源已失效」的配置补上运行来源。
    fn bind_selected_if_needed(&mut self) {
        let profile = self.selected_profile();
        if profile.source_config.is_some() && !profile.missing {
            return;
        }
        let Some(size) = self.selected_catalog_size().cloned() else {
            return;
        };
        let Some(model) = self
            .available_models
            .iter()
            .find(|model| model.id.eq_ignore_ascii_case(&size.id))
            .cloned()
        else {
            return;
        };
        self.bind_model(&model);
        self.state_dirty = true;
        self.persist();
    }

    /// 打开下载弹窗并启动后台安装器（模型 + 预测草稿；引擎状态随安装步骤显示）。
    fn start_download(&mut self) -> Task<Message> {
        if self.download_target().is_none() && self.draft_download_required() {
            return self.start_draft_download();
        }
        let Some(target) = self.download_target() else {
            return Task::none();
        };
        if let Some(id) = target.third_party.clone()
            && let Some((family, build)) = crate::third_party::build(&id)
        {
            return self.start_third_party_download(family, build, target);
        }
        let Some(cli) = self.cli.clone() else {
            return Task::none();
        };
        if self
            .download
            .as_ref()
            .is_some_and(|job| job.state == DownloadState::Running)
        {
            self.dialog = Some(Dialog::Download);
            return Task::none();
        }
        let profile_id = self.selected_profile().id;
        let drafting = self.selected_profile().drafting;
        // 图片组件只在当前量化支持、且配置开启时随模型一起下载。
        let images = self.selected_profile().images
            && self
                .selected_catalog_size()
                .map(|size| size.images)
                .unwrap_or(true);
        let title = format!("{} · {}", target.title, target.quant);
        self.log(
            LogLevel::Info,
            format!("download requested · {} / {}", target.family, target.model),
        );
        self.download_seq = self.download_seq.wrapping_add(1);
        let seq = self.download_seq;
        let control = Arc::new(DownloadControl::default());
        self.download_control = Some(control.clone());
        let prepare = self.lang().download_stage_prepare().to_owned();
        self.download = Some(DownloadJob {
            profile_id,
            seq,
            title,
            target: target.clone(),
            steps: vec![DownloadStep {
                title: prepare.clone(),
                state: StepState::Running,
            }],
            current: prepare,
            progress: None,
            detail: String::new(),
            state: DownloadState::Running,
            draft_only: false,
            started: Instant::now(),
        });
        self.dialog = Some(Dialog::Download);
        let options = self.long_options();
        let draft_stage = self.lang().download_stage_draft().to_owned();
        Task::run(
            download_stream(cli, options, target, drafting, images, draft_stage, control),
            move |event| Message::DownloadProgress(seq, event),
        )
    }

    /// 第三方仓库的下载：App 先把 GGUF 拉到模型目录，再让上游把它登记成自有构建。
    fn start_third_party_download(
        &mut self,
        family: &'static crate::third_party::Family,
        build: &'static crate::third_party::Build,
        target: DownloadTarget,
    ) -> Task<Message> {
        let Some(cli) = self.cli.clone() else {
            return Task::none();
        };
        if self
            .download
            .as_ref()
            .is_some_and(|job| job.state == DownloadState::Running)
        {
            self.dialog = Some(Dialog::Download);
            return Task::none();
        }
        // tokenizer 不在这里准备：Qwen4 安装器会优先用本机已有的 HF tokenizer，
        // 没有就按固定大小/SHA-256 从官方源下载（tokenizer-compat 的四个文件）。
        let models_root = self.settings.models_dir();
        let steps = [
            self.lang().download_stage_model().to_owned(),
            self.lang().download_stage_vision().to_owned(),
            self.lang().download_stage_register().to_owned(),
        ];
        let profile_id = self.selected_profile().id;
        let title = format!("{} · {}", target.title, target.quant);
        self.log(
            LogLevel::Info,
            format!("third-party download requested · {}", build.id),
        );
        self.download_seq = self.download_seq.wrapping_add(1);
        let seq = self.download_seq;
        let control = Arc::new(DownloadControl::default());
        self.download_control = Some(control.clone());
        let prepare = self.lang().download_stage_prepare().to_owned();
        self.download = Some(DownloadJob {
            profile_id,
            seq,
            title,
            target,
            steps: vec![DownloadStep {
                title: prepare.clone(),
                state: StepState::Running,
            }],
            current: prepare,
            progress: None,
            detail: String::new(),
            state: DownloadState::Running,
            draft_only: false,
            started: Instant::now(),
        });
        self.dialog = Some(Dialog::Download);
        let options = self.long_options();
        let proxy = (!self.settings.proxy.trim().is_empty()).then(|| self.settings.proxy.clone());
        Task::run(
            third_party_download_stream(
                cli,
                options,
                family,
                build,
                models_root,
                steps,
                proxy,
                control,
            ),
            move |event| Message::DownloadProgress(seq, event),
        )
    }

    /// 只下载已安装模型缺的预测草稿（不重新安装模型）。
    fn start_draft_download(&mut self) -> Task<Message> {
        let Some(cli) = self.cli.clone() else {
            return Task::none();
        };
        if self
            .download
            .as_ref()
            .is_some_and(|job| job.state == DownloadState::Running)
        {
            self.dialog = Some(Dialog::Download);
            return Task::none();
        }
        let profile = self.selected_profile().clone();
        let size = self.selected_catalog_size().cloned();
        let title = format!("{} · {}", profile.model, profile.quant);
        let target = DownloadTarget {
            family: size
                .as_ref()
                .map(|size| size.family.clone())
                .unwrap_or_default(),
            model: size
                .as_ref()
                .map(|size| size.model.clone())
                .unwrap_or_default(),
            title: profile.model.clone(),
            quant: profile.quant.clone(),
            third_party: None,
        };
        self.log(
            LogLevel::Info,
            format!("draft download requested · {}", profile.name),
        );
        self.download_seq = self.download_seq.wrapping_add(1);
        let seq = self.download_seq;
        let control = Arc::new(DownloadControl::default());
        self.download_control = Some(control.clone());
        let stage = self.lang().download_stage_draft().to_owned();
        self.download = Some(DownloadJob {
            profile_id: profile.id,
            seq,
            title,
            target,
            steps: vec![DownloadStep {
                title: stage.clone(),
                state: StepState::Running,
            }],
            current: stage.clone(),
            progress: None,
            detail: String::new(),
            state: DownloadState::Running,
            draft_only: true,
            started: Instant::now(),
        });
        self.dialog = Some(Dialog::Download);
        let options = self.long_options();
        let config = profile.source_config.clone();
        let mode = profile.drafting.cli_mode();
        let family = size
            .as_ref()
            .map(|size| size.family.clone())
            .unwrap_or_default();
        let model = size
            .as_ref()
            .map(|size| size.model.clone())
            .unwrap_or_default();
        // Auto 由引擎决定用 MTP 还是 DFlash2：按草稿检查的结论选来源，避免家族单独配置的
        // source 在 Auto 下被忽略。检查结果还没到时沿用全局默认。
        let source_mode = match profile.drafting {
            Drafting::Auto => match self.selected_draft_plan().map(|plan| plan.drafter.as_str()) {
                Some("mtp") => "mtp",
                Some("dflash2") => "dflash2",
                _ => mode,
            },
            _ => mode,
        };
        // 第三方家族可以单独指定草稿来源和数据目录；官方模型沿用全局 drafters.json。
        let third_party = crate::third_party::build(&profile.model_id).map(|(family, _)| family);
        let drafter_source = third_party
            .map(|family| family.drafter_source(source_mode))
            .unwrap_or_else(|| crate::drafters::source_for(source_mode).map(str::to_owned));
        let data_dir = third_party
            .and_then(|family| family.data_root())
            .map(|root| root.to_string_lossy().into_owned());
        Task::run(
            draft_download_stream(
                cli,
                options,
                config,
                family,
                model,
                mode,
                drafter_source,
                data_dir,
                stage,
                control,
            ),
            move |event| Message::DownloadProgress(seq, event),
        )
    }

    /// 停止按钮：先结束下载进程树，再把弹窗切到「已停止」，后续迟到事件按序号丢弃。
    fn cancel_download(&mut self) -> Task<Message> {
        if let Some(control) = &self.download_control {
            control.stop();
        }
        if let Some(job) = self.download.as_mut() {
            if job.state == DownloadState::Running {
                for step in &mut job.steps {
                    if step.state == StepState::Running {
                        step.state = StepState::Stopped;
                    }
                }
                job.state = DownloadState::Stopped;
                job.progress = None;
                self.log(LogLevel::Warn, "download stopped by user".to_owned());
            }
        }
        Task::none()
    }

    fn apply_download_event(&mut self, seq: u64, event: DownloadEvent) -> Task<Message> {
        let images_encoder = self.lang().images_encoder();
        let Some(job) = self.download.as_mut() else {
            return Task::none();
        };
        // 已经结束后还可能收到被放弃的 stderr 转发任务或旧任务发来的迟到事件。
        if job.seq != seq || job.state != DownloadState::Running {
            return Task::none();
        }
        match event {
            DownloadEvent::Step(title) => {
                for step in &mut job.steps {
                    if step.state == StepState::Running {
                        step.state = StepState::Done;
                    }
                }
                if let Some(step) = job.steps.iter_mut().find(|step| step.title == title) {
                    step.state = StepState::Running;
                } else {
                    job.steps.push(DownloadStep {
                        title: title.clone(),
                        state: StepState::Running,
                    });
                }
                job.current = title;
                job.progress = None;
            }
            DownloadEvent::VisionEncoder => {
                for step in &mut job.steps {
                    if step.state == StepState::Running {
                        step.state = StepState::Done;
                    }
                }
                if let Some(step) = job
                    .steps
                    .iter_mut()
                    .find(|step| step.title == images_encoder)
                {
                    step.state = StepState::Done;
                } else {
                    job.steps.push(DownloadStep {
                        title: images_encoder.to_owned(),
                        state: StepState::Done,
                    });
                }
                job.current = images_encoder.to_owned();
                job.progress = None;
            }
            DownloadEvent::Progress { label, done, total } => {
                if !label.trim().is_empty() {
                    job.current = label;
                }
                // 草稿转换等阶段用 0/1、1/1 表示“进行中/完成”，没有字节量：
                // 交给上面的跑马灯，别显示 0.0 / 0.0 GB。
                if total <= 1 {
                    job.progress = None;
                } else {
                    let percent = (done as f32 / total as f32 * 100.0).clamp(0.0, 100.0);
                    job.progress = Some(TaskProgress {
                        percent,
                        done_bytes: done,
                        total_bytes: total,
                        speed_bps: 0,
                        eta_s: None,
                        verifying: false,
                    });
                }
            }
            DownloadEvent::Detail(line) => {
                if !line.trim().is_empty() {
                    job.detail = line;
                }
            }
            DownloadEvent::Finished { ok, message } => {
                let state = if ok {
                    for step in &mut job.steps {
                        if step.state == StepState::Running {
                            step.state = StepState::Done;
                        }
                    }
                    DownloadState::Done
                } else {
                    if let Some(step) = job
                        .steps
                        .iter_mut()
                        .rev()
                        .find(|step| step.state == StepState::Running)
                    {
                        step.state = StepState::Failed;
                    }
                    DownloadState::Failed
                };
                job.state = state;
                if ok {
                    job.detail.clear();
                }
                if !message.trim().is_empty() {
                    job.detail = message.clone();
                }
                job.progress = None;
                let title = job.title.clone();
                let job_profile_id = job.profile_id;
                if ok {
                    self.log(LogLevel::Ok, format!("download finished · {title}"));
                } else {
                    self.log(LogLevel::Error, format!("download failed · {message}"));
                }
                let mut tasks = Vec::new();
                // 选择未下载模型会把配置标成未保存；下载成功后先保存，刷新后才能绑定并启动。
                if ok
                    && let Some(index) = self
                        .profiles
                        .iter()
                        .position(|profile| profile.id == job_profile_id)
                    && self.profiles[index].dirty
                    && self.profiles[index].source_config.is_none()
                {
                    self.selected = index;
                    tasks.push(self.update(Message::SaveProfile));
                }
                tasks.push(self.load_remote());
                tasks.push(self.start_draft_check());
                tasks.push(self.poll_service_status(true));
                return Task::batch(tasks);
            }
        }
        Task::none()
    }

    /// 选中目录里的一个量化：已安装则绑定其运行配置，未安装则保留为草稿（不可启动）。
    fn select_catalog_size(&mut self, family: &CatalogFamily, size: &CatalogSize) {
        let installed = self
            .available_models
            .iter()
            .find(|model| model.id.eq_ignore_ascii_case(&size.id))
            .cloned();
        if let Some(model) = installed {
            self.bind_model(&model);
            let profile = self.selected_profile_mut();
            profile.model = family.title.clone();
            profile.quant = size.label.clone();
            profile.model_id = size.id.clone();
            if !size.images {
                profile.images = false;
            }
        } else {
            let profile = self.selected_profile_mut();
            profile.model = family.title.clone();
            profile.quant = size.label.clone();
            profile.model_id = size.id.clone();
            profile.source_config = None;
            profile.local_path = None;
            profile.missing = false;
            profile.aliases.clear();
            if !size.images {
                profile.images = false;
            }
        }
        let profile = self.selected_profile_mut();
        Self::normalize_drafting(profile);
    }

    pub fn client_base_url(&self) -> Option<String> {
        if self.phase != ServicePhase::Ready {
            return None;
        }
        // 受管实例的对外地址始终是配置里的端口；CLI 的随机内部端口不对外展示。
        if let Some(profile) = self.runtime_profile() {
            return Some(profile.client_url());
        }
        // 外部实例没有本地配置，用探测到的地址。
        if let Some(url) = &self.service_api_url {
            let base = url.trim_end_matches('/');
            let base = base.strip_suffix("/v1").unwrap_or(base);
            return Some(format!("{base}/v1"));
        }
        None
    }

    /// 当前配置的对外监听地址：本机回环，或局域网的全部网卡。
    fn gateway_endpoint(&self) -> Option<(String, u16)> {
        if self.demo_mode()
            || !matches!(
                self.phase,
                ServicePhase::Starting | ServicePhase::Ready | ServicePhase::Unready
            )
        {
            return None;
        }
        let profile = self.runtime_profile()?;
        let port = profile
            .port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|port| *port >= 1)?;
        let host = match profile.scope {
            Scope::Local => "127.0.0.1",
            Scope::Lan => "0.0.0.0",
        };
        Some((host.to_owned(), port))
    }

    /// 运行时状态里的 CLI 端口（随机端口，来自 `api_url`）。
    fn internal_api_port(&self) -> Option<u16> {
        let url = self.service_api_url.as_deref()?;
        let authority = url.split("//").nth(1)?.split('/').next()?;
        authority.rsplit(':').next()?.parse().ok()
    }

    /// 让网关与当前服务对齐：必要时启动、更新转发目标、或换绑对外地址。
    fn sync_gateway(&mut self) -> Task<Message> {
        let Some((host, external)) = self.gateway_endpoint() else {
            self.stop_gateway();
            return Task::none();
        };
        let target = self.internal_api_port().unwrap_or(0);
        let same_endpoint = self
            .gateway
            .as_ref()
            .is_some_and(|handle| handle.host == host && handle.external_port == external);
        if same_endpoint {
            let mut retargeted = None;
            if let Some(handle) = self.gateway.as_ref() {
                if target > 0 && handle.retarget(target) != target {
                    retargeted = Some(target);
                }
            }
            if let Some(port) = retargeted {
                self.log(
                    LogLevel::Info,
                    format!("gateway · {host}:{external} -> 127.0.0.1:{port}"),
                );
            }
            return Task::none();
        }
        if self.gateway.is_some() {
            // 对外地址变了：先停旧的，等监听任务真正退出后再绑新地址。
            self.gateway_pending = Some((host, external, target));
            self.gateway = None; // Drop 发送停止信号
            return Task::none();
        }
        if self.gateway_pending.is_some() {
            // 旧监听还没退出；以最新配置为准。
            self.gateway_pending = Some((host, external, target));
            return Task::none();
        }
        if let Some((failed_host, failed_port)) = &self.gateway_failed {
            if *failed_host == host && *failed_port == external {
                return Task::none();
            }
        }
        self.start_gateway(host, external, target)
    }

    fn start_gateway(&mut self, host: String, external: u16, target: u16) -> Task<Message> {
        self.gateway_seq = self.gateway_seq.wrapping_add(1);
        let seq = self.gateway_seq;
        let target = Arc::new(AtomicU16::new(target));
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let target_port = target.load(Ordering::Relaxed);
        self.log(
            LogLevel::Info,
            if target_port > 0 {
                format!("gateway · {host}:{external} -> 127.0.0.1:{target_port}")
            } else {
                format!("gateway · listening on {host}:{external} (service starting)")
            },
        );
        self.gateway = Some(gateway::GatewayHandle::new(
            seq,
            host.clone(),
            external,
            target.clone(),
            stop_tx,
        ));
        Task::perform(
            gateway::serve(host.clone(), external, target, stop_rx),
            move |error| Message::GatewayClosed {
                seq,
                host,
                external,
                error,
            },
        )
    }

    fn stop_gateway(&mut self) {
        self.gateway = None;
        self.gateway_pending = None;
    }

    /// CLI profile 名必须全局唯一，否则两个运行配置会互相覆盖上游 profile 文件。
    fn unique_cli_profile(&self, candidate: &str, owner_id: u64) -> String {
        let base = if candidate.trim().is_empty() {
            "baseui-profile"
        } else {
            candidate.trim()
        };
        let used = |name: &str| {
            self.profiles
                .iter()
                .any(|profile| profile.id != owner_id && profile.cli_profile == name)
        };
        if !used(base) {
            return base.to_owned();
        }
        let mut index = 2u32;
        loop {
            let next = format!("{base}-{index}");
            if !used(&next) {
                return next;
            }
            index = index.saturating_add(1);
        }
    }

    fn touch(&mut self) {
        if let Some(profile) = self.profiles.get_mut(self.selected) {
            profile.dirty = true;
        }
        self.state_dirty = true;
    }

    fn persist(&mut self) {
        self.settings.locale = self.locale;
        storage::save_settings(&self.settings);
        if self.state_dirty {
            self.persist_profiles();
            self.refresh_engine_usage();
            self.state_dirty = false;
        }
        self.settings_dirty = false;
    }

    /// 只把非草稿配置写盘；编辑中的草稿保留在内存，但绝不覆盖已保存值。
    fn persist_profiles(&mut self) {
        let mut disk = profiles_for_disk(&self.profiles, &self.saved_profiles);
        storage::save_profiles(&mut disk);
        let persisted: HashSet<u64> = disk.iter().map(|profile| profile.id).collect();
        for profile in &mut self.profiles {
            if !profile.dirty && persisted.contains(&profile.id) {
                profile.key_dirty = false;
            }
        }
        self.saved_profiles = disk;
    }

    /// 丢弃未保存草稿，恢复到最近一次落盘的配置。
    fn discard_dirty_drafts(&mut self) -> bool {
        if !self.profiles.iter().any(|profile| profile.dirty) {
            return false;
        }
        let selected_id = self.profiles.get(self.selected).map(|profile| profile.id);
        self.profiles = self.saved_profiles.clone();
        if self.profiles.is_empty() {
            self.profiles.push(service::blank_profile(1));
        }
        self.selected = selected_id
            .and_then(|id| self.profiles.iter().position(|profile| profile.id == id))
            .unwrap_or(0)
            .min(self.profiles.len() - 1);
        self.state_dirty = true;
        self.persist();
        true
    }

    fn run_options(&self) -> RunOptions {
        RunOptions {
            timeout: Duration::from_secs(60),
            feed: {
                let source = self.settings.update_source.trim();
                if source.ends_with(".json") || source.contains("strata-feed") {
                    Some(source.to_owned())
                } else {
                    None
                }
            },
            components_dir: Some(self.settings.components_dir().to_string_lossy().to_string()),
            models_dir: Some(self.settings.models_dir().to_string_lossy().to_string()),
            install_dir: Some(
                crate::model::default_portable_root()
                    .join("install")
                    .to_string_lossy()
                    .into_owned(),
            ),
            proxy: Some(self.settings.proxy.clone()),
            api_key: None,
            download_source: self.settings.download_source.clone(),
        }
    }

    fn long_options(&self) -> RunOptions {
        RunOptions {
            timeout: Duration::from_secs(960),
            ..self.run_options()
        }
    }

    fn service_task(&self, target: ServicePhase, delay_ms: u64) -> Task<Message> {
        Task::perform(
            async move {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            },
            move |()| Message::ServiceSettled(target),
        )
    }

    /// 外部实例探测会读目录并做 TCP 连接，不能在 UI 线程上执行。
    fn probe_external(&mut self) -> Task<Message> {
        self.last_external_probe = Instant::now();
        if self.external_probe_in_flight {
            return Task::none();
        }
        self.external_probe_in_flight = true;
        Task::perform(
            async {
                tokio::task::spawn_blocking(service::external_ready)
                    .await
                    .unwrap_or(None)
            },
            Message::ExternalProbed,
        )
    }

    fn apply_catalog(&mut self, mut families: Vec<CatalogFamily>) {
        let installed: HashSet<String> = self
            .available_models
            .iter()
            .map(|model| model.id.to_ascii_lowercase())
            .collect();
        for family in &mut families {
            for size in &mut family.sizes {
                if installed.contains(&size.id.to_ascii_lowercase()) {
                    size.installed = true;
                }
            }
        }

        for profile in &mut self.profiles {
            if profile.dirty {
                continue;
            }
            if Self::normalize_drafting(profile) {
                self.state_dirty = true;
            }
            // 自有构建不在官方目录里：不要用目录的标题/量化回写它的名字，只记录「自有」状态。
            let custom = self.available_models.iter().find(|model| {
                model.custom
                    && ((!profile.model_id.is_empty()
                        && (model.id.eq_ignore_ascii_case(&profile.model_id)
                            || model.model_id.eq_ignore_ascii_case(&profile.model_id)))
                        || profile.source_config.as_deref().is_some_and(|source| {
                            service::same_source(&model.source_config, source)
                        }))
            });
            if let Some(model) = custom {
                let base = service::custom_base_label(&model.base_family, &model.base_model);
                profile.custom = true;
                if !base.is_empty() {
                    profile.custom_base = base;
                }
                continue;
            }
            let installed_id = profile.source_config.as_deref().and_then(|source| {
                self.available_models
                    .iter()
                    .find(|model| service::same_source(&model.source_config, source))
                    .map(|model| model.id.clone())
            });
            let family = installed_id
                .as_deref()
                .and_then(|id| {
                    families.iter().find(|family| {
                        family
                            .sizes
                            .iter()
                            .any(|size| size.id.eq_ignore_ascii_case(id))
                    })
                })
                .or_else(|| {
                    families.iter().find(|family| {
                        !profile.model_id.is_empty()
                            && family
                                .sizes
                                .iter()
                                .any(|size| size.id.eq_ignore_ascii_case(&profile.model_id))
                    })
                })
                .or_else(|| {
                    families
                        .iter()
                        .find(|family| family.title.eq_ignore_ascii_case(&profile.model))
                })
                .or_else(|| {
                    // 量化名只有在目录里唯一时才可用来反查，避免 `UD-Q4_K_XL` 同时命中两个家庭。
                    if profile.quant.is_empty() {
                        return None;
                    }
                    let mut matches = families.iter().filter(|family| {
                        family
                            .sizes
                            .iter()
                            .any(|size| size.label.eq_ignore_ascii_case(&profile.quant))
                    });
                    let first = matches.next()?;
                    matches.next().is_none().then_some(first)
                });
            let Some(family) = family else {
                continue;
            };
            let title = family.title.clone();
            let quant = family
                .sizes
                .iter()
                .find(|size| size.label.eq_ignore_ascii_case(&profile.quant))
                .map(|size| size.label.clone());
            if profile.model != title {
                profile.model = title;
                self.state_dirty = true;
            }
            if let Some(quant) = quant {
                if profile.quant != quant {
                    profile.quant = quant;
                    self.state_dirty = true;
                }
            }
        }

        self.catalog = families;
        self.refresh_model_options();
    }

    fn refresh_model_options(&mut self) {
        self.model_options = crate::ui::models::ModelOptions::build(
            &self.catalog,
            &self.available_models,
            &self.lang(),
        );
    }

    fn apply_models(&mut self, models: Vec<DiscoveredModel>) {
        let by_source: HashMap<_, _> = models
            .iter()
            .map(|model| (service::source_key(&model.source_config), model))
            .collect();
        let mut by_id = HashMap::new();
        for model in models.iter().filter(|model| !model.model_id.is_empty()) {
            by_id
                .entry(model.model_id.to_ascii_lowercase())
                .and_modify(|entry| *entry = None)
                .or_insert(Some(model));
        }
        for profile in &mut self.profiles {
            let Some(source) = profile.source_config.as_deref() else {
                if let Some(local) = profile.local_path.as_deref() {
                    profile.missing = !std::path::Path::new(local).is_file();
                }
                continue;
            };
            profile.missing = !std::path::Path::new(source).is_file();
            if profile.dirty {
                continue;
            }
            let found = by_source
                .get(&service::source_key(source))
                .copied()
                .or_else(|| {
                    if profile.missing {
                        by_id
                            .get(&profile.model_id.to_ascii_lowercase())
                            .copied()
                            .flatten()
                    } else {
                        None
                    }
                });
            if let Some(model) = found {
                if profile.missing && model.source_config != source {
                    profile.source_config = Some(model.source_config.clone());
                    profile.missing = !std::path::Path::new(&model.source_config).is_file();
                }
                refresh_discovered_metadata(profile, model);
            }
        }

        // 刚下载/刚安装完成、还没有来源配置的草稿：按模型 id 自动绑定，界面随即从「下载」变成「启动」。
        let bindings: Vec<(usize, DiscoveredModel)> = self
            .profiles
            .iter()
            .enumerate()
            .filter(|(_, profile)| {
                profile.source_config.is_none()
                    && profile.local_path.is_none()
                    && !profile.dirty
                    && !profile.model_id.trim().is_empty()
            })
            .filter_map(|(index, profile)| {
                models
                    .iter()
                    .find(|model| model.id.eq_ignore_ascii_case(&profile.model_id))
                    .map(|model| (index, model.clone()))
            })
            .collect();
        for (index, model) in bindings {
            let need_profile_id = self.profiles[index].cli_profile.trim().is_empty();
            let owner = self.profiles[index].id;
            let unique = if need_profile_id {
                self.unique_cli_profile(&profile_id_for(&model.id), owner)
            } else {
                String::new()
            };
            apply_discovered(&mut self.profiles[index], &model);
            if need_profile_id {
                self.profiles[index].cli_profile = unique;
            }
            self.state_dirty = true;
            self.log(
                LogLevel::Ok,
                format!("model installed · bound {}", profile_id_for(&model.id)),
            );
        }

        let mut existing: HashSet<String> = self
            .profiles
            .iter()
            .filter_map(|profile| profile.source_config.as_deref())
            .map(service::source_key)
            .collect();
        // 只记住仍已安装、且没有配置引用的被删模型；卸载或重新绑定后自动遗忘。
        let installed_sources: HashSet<String> = models
            .iter()
            .map(|model| service::source_key(&model.source_config))
            .collect();
        let dismissed_before = self.settings.dismissed_sources.len();
        self.settings
            .dismissed_sources
            .retain(|key| installed_sources.contains(key) && !existing.contains(key));
        if self.settings.dismissed_sources.len() != dismissed_before {
            self.settings_dirty = true;
        }
        let dismissed: HashSet<String> = self.settings.dismissed_sources.iter().cloned().collect();
        let models: Vec<DiscoveredModel> = models;
        let offered: Vec<&DiscoveredModel> = models
            .iter()
            .filter(|model| !dismissed.contains(&service::source_key(&model.source_config)))
            .collect();
        // 仅替换首次启动的内置占位配置。多个用户配置可以引用同一个模型。
        let replace_placeholder = self.service_profile.is_none()
            && !offered.is_empty()
            && self.profiles.len() == 1
            && self.profiles[0].cli_profile.is_empty()
            && !self.profiles[0].dirty
            && self.profiles[0].source_config.is_none()
            && self.profiles[0].local_path.is_none();
        if replace_placeholder {
            self.profiles = service::profiles_from_models(offered.iter().copied());
        } else {
            let next_id = self
                .profiles
                .iter()
                .map(|profile| profile.id)
                .max()
                .unwrap_or(0);
            let mut added = 0u64;
            let new_models: Vec<_> = offered
                .iter()
                .copied()
                .filter(|model| {
                    !model.source_config.is_empty()
                        && existing.insert(service::source_key(&model.source_config))
                })
                .collect();
            for profile in service::profiles_from_models(new_models) {
                added += 1;
                let mut profile = profile;
                profile.id = next_id + added;
                profile.name = format!("{}-{}", profile.name, profile.id);
                profile.cli_profile =
                    self.unique_cli_profile(&profile_id_for(&profile.name), profile.id);
                profile.port = crate::model::default_port(profile.id);
                self.profiles.push(profile);
            }
        }

        if self.profiles.is_empty() {
            self.profiles.push(service::blank_profile(1));
        }
        if self.selected >= self.profiles.len() {
            self.selected = 0;
        }
        self.available_models = models;
        self.refresh_engine_usage();
        self.state_dirty = true;
    }

    /// 引擎卡片底部要显示“模型库中 n 个配置使用此引擎”；数据来自模型运行配置的 exe 组件名。
    fn refresh_engine_usage(&mut self) {
        for family in &mut self.engines {
            family.used_by = self
                .profiles
                .iter()
                .filter(|profile| profile.engine_component == family.component)
                .count();
        }
    }

    /// 把 `update --check` 的候选版本注入引擎列表，让“有可用更新”和更新行动作可见。
    fn apply_update_info(&mut self, value: &serde_json::Value) {
        let (summary, update) = summarize_update(value);
        self.last_update_info = Some(value.clone());
        self.engine_update = update.then_some(summary);

        for family in &mut self.engines {
            family
                .versions
                .retain(|version| version.state != EngineState::Update);
        }

        if let Some(engine) = value.get("engine") {
            let installed = engine
                .pointer("/installed/version")
                .and_then(serde_json::Value::as_str);
            let offered = engine
                .pointer("/offered/version")
                .and_then(serde_json::Value::as_str);
            if let (Some(offered), Some(installed)) = (offered, installed)
                && offered != installed
                && let Some(family) = self.engines.iter_mut().find(|family| family.shared)
            {
                let details = engine.get("offered");
                let backend = details
                    .and_then(|value| value.get("backend"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_ascii_uppercase();
                let platform = details
                    .and_then(|value| value.get("platform"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let bytes = details
                    .and_then(|value| value.get("size"))
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                family.versions.insert(
                    0,
                    EngineVersion {
                        raw: offered.to_owned(),
                        version: format!("v{offered}"),
                        state: EngineState::Update,
                        detail: format!("{backend} · {platform}"),
                        note: format!(
                            "下载 {} · 更新前需停止当前服务 · 更新后保留 v{installed} 以便回滚",
                            format_bytes(bytes)
                        ),
                        size: format_bytes(bytes),
                    },
                );
            }
        }

        if let Some(shapes) = value
            .get("shape_engines")
            .and_then(serde_json::Value::as_array)
        {
            for shape in shapes {
                let Some(component) = shape.get("component").and_then(serde_json::Value::as_str)
                else {
                    continue;
                };
                let Some(installed) = shape.get("installed").and_then(serde_json::Value::as_str)
                else {
                    continue;
                };
                let Some(offered) = shape.get("offered").and_then(serde_json::Value::as_str) else {
                    continue;
                };
                if offered == installed {
                    continue;
                }
                let Some(family) = self
                    .engines
                    .iter_mut()
                    .find(|family| family.component == component)
                else {
                    continue;
                };
                let bytes = shape
                    .get("download_bytes")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                let detail = family
                    .versions
                    .first()
                    .map(|version| version.detail.clone())
                    .unwrap_or_default();
                family.versions.insert(
                    0,
                    EngineVersion {
                        raw: offered.to_owned(),
                        version: format!("v{offered}"),
                        state: EngineState::Update,
                        detail,
                        note: format!(
                            "下载 {} · 只影响使用该几何的模型 · 回滚后仍保留 v{installed}",
                            format_bytes(bytes)
                        ),
                        size: format_bytes(bytes),
                    },
                );
            }
        }

        self.refresh_engine_usage();
    }

    /// 检查当前选择是否还需要下载预测草稿（MTP / DFlash2）。
    fn start_draft_check(&mut self) -> Task<Message> {
        let profile = self.selected_profile().clone();
        if !profile.drafting.needs_drafter() {
            self.draft_check = None;
            return Task::none();
        }
        let Some(cli) = self.cli.clone() else {
            return Task::none();
        };
        let size = self.selected_catalog_size().cloned();
        let config = profile
            .source_config
            .clone()
            .filter(|path| std::path::Path::new(path).is_file());
        if config.is_none() && size.is_none() {
            self.draft_check = None;
            return Task::none();
        }
        self.draft_check_seq = self.draft_check_seq.wrapping_add(1);
        let seq = self.draft_check_seq;
        self.draft_check = Some(DraftCheck {
            seq,
            profile_id: profile.id,
            drafting: profile.drafting,
            source_config: profile.source_config.clone(),
            loading: true,
            plan: None,
            error: None,
        });
        let family = size
            .as_ref()
            .map(|size| size.family.clone())
            .unwrap_or_default();
        let model = size
            .as_ref()
            .map(|size| size.model.clone())
            .unwrap_or_default();
        let mode = profile.drafting.cli_mode();
        let options = self.run_options();
        Task::perform(
            async move {
                let value = cli
                    .drafting_plan(
                        config.as_deref(),
                        (!family.is_empty()).then_some(family.as_str()),
                        (!model.is_empty()).then_some(model.as_str()),
                        mode,
                        &options,
                    )
                    .await
                    .map_err(|error| error.message)?;
                if value.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
                    let message = value
                        .pointer("/error/message")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("无法检查预测草稿")
                        .to_owned();
                    return Err(message);
                }
                Ok(value)
            },
            move |result| Message::DraftPlanLoaded(seq, result),
        )
    }

    fn load_remote(&self) -> Task<Message> {
        let Some(cli) = &self.cli else {
            return Task::none();
        };
        let options = self.run_options();
        Task::batch([
            Task::perform(
                {
                    let cli = cli.clone();
                    let options = options.clone();
                    async move {
                        cli.models(&options)
                            .await
                            .map(|value| service::discovered_models(&value))
                            .map_err(|error| error.message)
                    }
                },
                Message::ModelsLoaded,
            ),
            Task::perform(
                {
                    let cli = cli.clone();
                    let options = options.clone();
                    async move {
                        cli.engines(&options)
                            .await
                            .map(|value| service::engine_families(&value))
                            .map_err(|error| error.message)
                    }
                },
                Message::EnginesLoaded,
            ),
            Task::perform(
                {
                    let cli = cli.clone();
                    let mut options = options.clone();
                    options.timeout = Duration::from_secs(120);
                    async move {
                        cli.catalog(&options)
                            .await
                            .map(|value| service::catalog_families(&value))
                            .map_err(|error| error.message)
                    }
                },
                Message::CatalogLoaded,
            ),
        ])
    }

    fn begin_start(&mut self, index: usize) -> Task<Message> {
        let Some(profile) = self.profiles.get(index) else {
            return Task::none();
        };
        let (id, scope) = (profile.id, profile.scope);
        if self.block_lan_without_key(index) {
            return Task::none();
        }
        if scope == Scope::Lan && !(self.phase.is_ready() && self.service_profile == Some(id)) {
            self.dialog = Some(Dialog::ConfirmLan { profile: id });
            return Task::none();
        }
        self.start_now(index)
    }

    fn start_now(&mut self, index: usize) -> Task<Message> {
        self.pending_start = None;
        if self.phase == ServicePhase::External {
            self.toast(self.lang().service_external());
            return Task::none();
        }
        if matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping) {
            return Task::none();
        }
        // 上一次停止未被确认：旧实例可能仍在运行，不能再起第二个实例。
        if self.phase == ServicePhase::Unknown {
            self.toast(self.lang().service_unknown_hint());
            self.log(
                LogLevel::Warn,
                "start blocked · previous instance state unknown",
            );
            return Task::none();
        }
        if self.block_lan_without_key(index) {
            return Task::none();
        }
        let Some(cli) = self.cli.clone() else {
            self.toast("未找到 Strata 运行时，请放入 cli 目录或设置 STRATA_CLI");
            self.log(LogLevel::Warn, "start blocked · runtime not found");
            return Task::none();
        };
        let Some(profile) = self.profiles.get(index).cloned() else {
            return Task::none();
        };
        if profile.dirty {
            self.toast("请先保存配置，再启动服务");
            self.log(LogLevel::Warn, "start blocked · unsaved profile edits");
            return Task::none();
        }
        if index == self.selected && self.draft_download_required() {
            self.toast(self.lang().draft_required_toast());
            self.log(LogLevel::Warn, "start blocked · drafter not downloaded");
            return Task::none();
        }
        if profile.source_config.is_none() || profile.cli_profile.trim().is_empty() {
            self.toast("此配置尚未绑定模型运行配置");
            self.selected = index;
            self.page = Page::Models;
            return Task::none();
        }
        if profile.missing {
            self.toast("模型运行配置文件缺失，请先重新定位");
            self.selected = index;
            self.page = Page::Models;
            return Task::none();
        }
        let profile_id = profile.id;
        if self.phase.is_ready() {
            return if self.service_profile == Some(profile_id) {
                Task::none()
            } else {
                self.stop_now(StopAction::SwitchTo(profile_id))
            };
        }

        let title = self.lang().task_start();
        let detail = format!("{} · {}", profile.name, profile.model);
        let id = self.begin_task(title, detail);
        self.start_task = Some(id);

        self.dialog = None;
        self.service_profile = Some(profile_id);
        self.active_profile = Some(profile.clone());
        self.phase = ServicePhase::Starting;
        self.scenario = Scenario::Loading;
        self.reset_metrics();
        self.engine_version.clear();
        self.uptime_secs = 0;
        self.log(
            LogLevel::Info,
            format!(
                "start requested · {} · profile {}",
                profile.model, profile.cli_profile
            ),
        );
        self.toast(self.lang().toast_started());
        self.persist();

        let mut options = self.long_options();
        self.service_api_key = profile.api_key.trim().to_owned();
        if !self.service_api_key.is_empty() {
            options.api_key = Some(self.service_api_key.clone());
        }
        let die_pid = std::process::id();
        // 先占住对外端口，CLI 随机分配的端口就不会落在这里。
        self.gateway_failed = None;
        let gateway = self.sync_gateway();
        let start = Task::perform(
            async move {
                service::sync_profile(&cli, &profile, &options)
                    .await
                    .map_err(|error| error.message)?;
                let plan = cli
                    .runtime_start_plan(&profile.cli_profile, &options)
                    .await
                    .map_err(|error| error.message)?;
                if plan.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
                    return Err(
                        service::engine_error(&plan).unwrap_or_else(|| "启动预检失败".to_owned())
                    );
                }
                if let Ok(status) = cli.runtime_status(&profile.cli_profile, &options).await {
                    let info = service::parse_runtime(&status);
                    if info.error.is_none() && info.loaded_or_ready() {
                        return Ok(info);
                    }
                }
                let value = cli
                    .runtime_start(&profile.cli_profile, die_pid, 900, &options)
                    .await
                    .map_err(|error| error.message)?;
                let mut info = service::parse_runtime(&value);
                if let Some(error) = info.error {
                    return Err(error);
                }
                if value.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
                    return Err(format!("启动失败（{}）", info.state));
                }
                if matches!(
                    info.state.as_str(),
                    "failed" | "stopped" | "exited" | "not_running"
                ) {
                    return Err(format!("启动后实例状态为 {}", info.state));
                }
                if info.instance_id.is_empty() || info.owner_id.is_empty() {
                    if let Ok(status) = cli.runtime_status(&profile.cli_profile, &options).await {
                        let status = service::parse_runtime(&status);
                        if status.error.is_none() {
                            info = status;
                        }
                    }
                }
                Ok(info)
            },
            move |result| Message::ServiceStarted {
                profile: profile_id,
                result,
            },
        );
        Task::batch([gateway, start])
    }

    fn stop_now(&mut self, action: StopAction) -> Task<Message> {
        // Unknown：上一次停止未确认，允许按同一身份再试一次。
        if !(self.phase.is_ready() || self.phase == ServicePhase::Unknown) {
            return Task::none();
        }
        let profile = self.runtime_profile().cloned();
        let title = match action {
            StopAction::Unload => self.lang().task_unload(),
            StopAction::Pause | StopAction::SwitchTo(_) => self.lang().task_stop(),
        };
        let task = if self.demo_mode() {
            self.service_task(ServicePhase::Stopped, 600)
        } else {
            let (Some(cli), Some(profile)) = (self.cli.clone(), profile.as_ref()) else {
                return Task::none();
            };
            let cli_profile = profile.cli_profile.clone();
            let options = self.long_options();
            let owner = self.service_owner.clone();
            let instance = self.service_instance.clone();
            Task::perform(
                async move { stop_owned(&cli, &cli_profile, owner, instance, &options).await },
                Message::ServiceStopped,
            )
        };

        let detail = profile.map(|profile| profile.name).unwrap_or_default();
        self.log(LogLevel::Info, format!("{title} · {detail}"));
        self.stop_task = Some(self.begin_task(title, detail));
        self.pending_start = match action {
            StopAction::SwitchTo(index) => Some(index),
            StopAction::Pause | StopAction::Unload => None,
        };
        self.observation_generation = self.observation_generation.wrapping_add(1);
        self.phase = ServicePhase::Stopping;
        self.service_api_url = None;
        self.stop_gateway();
        task
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(page) => {
                if page == self.page {
                    return Task::none();
                }
                if self.page == Page::Models && self.discard_dirty_drafts() {
                    self.toast(self.lang().toast_draft_discarded());
                }
                self.page = page;
                if page == Page::Overview {
                    self.poll_telemetry(true)
                } else {
                    Task::none()
                }
            }
            Message::SetScenario(scenario) => {
                self.chart_revision = self.chart_revision.wrapping_add(1);
                self.scenario = scenario;
                self.phase = scenario.phase();
                self.service_profile = Some(self.selected_profile().id);
                self.active_profile = None;
                if scenario == Scenario::Ready {
                    self.last_started_profile_id = Some(self.selected_profile().id);
                    self.metrics = Metrics::default();
                    self.uptime_secs = 5056;
                } else {
                    self.reset_metrics();
                    self.uptime_secs = 0;
                }
                Task::none()
            }
            Message::SetLocale(locale) => {
                if self.locale != locale {
                    self.locale = locale;
                    self.refresh_model_options();
                    self.settings.locale = locale;
                    self.settings_dirty = true;
                    self.toast(self.lang().toast_language());
                }
                Task::none()
            }
            Message::ToggleLocale => {
                let locale = self.locale.toggled();
                self.update(Message::SetLocale(locale))
            }
            Message::Tick => self.on_tick(),
            Message::DownloadsPolled(task_id, result) => {
                self.downloads_in_flight = false;
                if let Ok(value) = result {
                    self.apply_download_progress(task_id, &value);
                }
                Task::none()
            }
            Message::LocalHardwareLoaded(hardware) => {
                self.local_hardware = hardware;
                if !self.phase.is_ready() {
                    self.apply_local_hardware();
                }
                Task::none()
            }

            Message::CliReady(result) => match result {
                Some(cli) => {
                    self.cli_state = CliState::Ready;
                    self.cli_version = cli.version.clone();
                    self.log(
                        LogLevel::Ok,
                        format!(
                            "Runtime ready · {} · {}",
                            cli.version,
                            cli.launcher.display()
                        ),
                    );
                    self.cli = Some(cli);
                    if self.service_api_url.is_none() || self.phase == ServicePhase::External {
                        self.phase = ServicePhase::Stopped;
                        self.scenario = Scenario::Stopped;
                        self.service_api_url = None;
                        self.external_model.clear();
                    }
                    let mut tasks = vec![self.load_remote(), self.probe_external()];
                    tasks.push(self.start_draft_check());
                    if self.settings.auto_update && !self.checking_updates {
                        self.log(LogLevel::Info, "auto update check enabled");
                        self.auto_check = true;
                        tasks.push(self.update(Message::CheckUpdates));
                    }
                    Task::batch(tasks)
                }
                None => {
                    self.cli_state = CliState::Missing;
                    self.log(
                        LogLevel::Warn,
                        "Runtime not found · use the package cli directory or set STRATA_CLI",
                    );
                    self.toast(self.lang().cli_missing());
                    Task::none()
                }
            },
            Message::ModelsLoaded(result) => {
                match result {
                    Ok(models) => {
                        let count = models.len();
                        self.apply_models(models);
                        if !self.catalog.is_empty() {
                            let catalog = std::mem::take(&mut self.catalog);
                            self.apply_catalog(catalog);
                        } else {
                            self.refresh_model_options();
                        }
                        self.log(LogLevel::Info, format!("models loaded · {count}"));
                    }
                    Err(error) => {
                        self.log(LogLevel::Warn, format!("models load failed · {error}"));
                        if self.profiles.is_empty() {
                            self.profiles.push(service::blank_profile(1));
                        }
                    }
                }
                if self.state_dirty || self.settings_dirty {
                    self.persist();
                }
                let draft = self.start_draft_check();
                if dev_env("STRATA_AUTOSAVE").is_some() && self.cli.is_some() {
                    return Task::batch([self.update(Message::SaveProfile), draft]);
                }
                draft
            }
            Message::CatalogLoaded(result) => {
                match result {
                    Ok(families) => {
                        let count = families.len();
                        self.apply_catalog(families);
                        self.log(LogLevel::Info, format!("catalog loaded · {count} families"));
                    }
                    Err(error) => {
                        self.log(LogLevel::Warn, format!("catalog load failed · {error}"));
                    }
                }
                if self.state_dirty {
                    self.persist();
                }
                self.start_draft_check()
            }
            Message::EnginesLoaded(result) => {
                match result {
                    Ok(engines) => {
                        self.log(
                            LogLevel::Info,
                            format!("engines loaded · {} families", engines.len()),
                        );
                        self.engines = engines;
                        if let Some(info) = self.last_update_info.clone() {
                            self.apply_update_info(&info);
                        } else {
                            self.refresh_engine_usage();
                        }
                        self.engine_busy = false;
                    }
                    Err(error) => {
                        self.log(LogLevel::Warn, format!("engines load failed · {error}"));
                        self.engine_busy = false;
                    }
                }
                Task::none()
            }
            Message::ProfileSynced(result) => {
                match result {
                    Ok(()) => self.log(LogLevel::Info, "profile synced to CLI"),
                    Err(error) => {
                        self.log(LogLevel::Warn, format!("profile sync failed · {error}"))
                    }
                }
                self.start_draft_check()
            }

            Message::ServiceAction => match self.phase {
                ServicePhase::Ready | ServicePhase::Unready | ServicePhase::Unknown => {
                    self.stop_now(StopAction::Pause)
                }
                ServicePhase::Stopped | ServicePhase::NotConfigured => {
                    if let Some((index, _)) = self.quick_start_profile() {
                        self.begin_start(index)
                    } else {
                        self.update(Message::Navigate(Page::Models))
                    }
                }
                _ => Task::none(),
            },
            Message::ToggleSelected => {
                if self.is_running_index(self.selected) {
                    return self.stop_now(StopAction::Pause);
                }
                if matches!(
                    self.phase,
                    ServicePhase::External
                        | ServicePhase::Starting
                        | ServicePhase::Stopping
                        | ServicePhase::Unknown
                ) {
                    return Task::none();
                }
                self.bind_selected_if_needed();
                self.begin_start(self.selected)
            }
            Message::StartConfirmed(profile_id) => {
                self.dialog = None;
                // 运行中确认另一个配置 = 切换：start_now 会先暂停当前实例再启动它。
                match self.profile_index(profile_id) {
                    Some(index) => self.start_now(index),
                    None => Task::none(),
                }
            }
            Message::RestartService => {
                if !self.phase.is_ready() {
                    return Task::none();
                }
                let Some(profile_id) = self.service_profile else {
                    return Task::none();
                };
                // 重启沿用本实例已生效的快照（设计 §7.3）：上游 `runtime restart` 重跑的是启动时
                // 同步给 CLI 的 profile，网关端口/Key 也必须用同一份快照，不能混入未生效的草稿。
                // 要应用新保存的配置，请暂停后重新启动。
                let Some(profile) = self.runtime_profile().cloned() else {
                    return Task::none();
                };
                let cli = self.cli.clone();
                if cli.is_none() && !self.demo_mode() {
                    return Task::none();
                }
                self.phase = ServicePhase::Starting;
                self.scenario = Scenario::Loading;
                self.reset_metrics();
                self.engine_version.clear();
                self.uptime_secs = 0;
                self.gateway_failed = None;
                self.log(LogLevel::Info, "restart requested · owned instance");
                let Some(cli) = cli else {
                    let title = self.lang().task_restart();
                    let id = self.begin_task(title, profile.name.clone());
                    self.start_task = Some(id);
                    return self.service_task(ServicePhase::Ready, 900);
                };
                let title = self.lang().task_restart();
                let id = self.begin_task(title, format!("{} · {}", profile.name, profile.model));
                self.start_task = Some(id);
                self.service_api_key = profile.api_key.trim().to_owned();
                let mut options = self.long_options();
                if !self.service_api_key.is_empty() {
                    options.api_key = Some(self.service_api_key.clone());
                }
                let owner = self.service_owner.clone();
                let instance = self.service_instance.clone();
                Task::perform(
                    async move {
                        let (owner, instance) = match resolve_identity(
                            &cli,
                            &profile.cli_profile,
                            owner,
                            instance,
                            &options,
                        )
                        .await?
                        {
                            Identity::Owned { owner, instance } => (owner, instance),
                            Identity::NotRunning(_) => {
                                return Err("实例已不在运行，未执行重启".to_owned());
                            }
                        };
                        let value = cli
                            .runtime_restart(
                                &profile.cli_profile,
                                Some(owner.as_str()),
                                Some(instance.as_str()),
                                &options,
                            )
                            .await
                            .map_err(|error| error.message)?;
                        let mut info = service::parse_runtime(&value);
                        if let Some(error) = info.error {
                            return Err(error);
                        }
                        if value.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
                            return Err(format!("重启失败（{}）", info.state));
                        }
                        if matches!(
                            info.state.as_str(),
                            "failed" | "stopped" | "exited" | "not_running"
                        ) {
                            return Err(format!("重启后实例状态为 {}", info.state));
                        }
                        if info.instance_id.is_empty() || info.owner_id.is_empty() {
                            if let Ok(status) =
                                cli.runtime_status(&profile.cli_profile, &options).await
                            {
                                let status = service::parse_runtime(&status);
                                if status.error.is_none() {
                                    info = status;
                                }
                            }
                        }
                        Ok(info)
                    },
                    move |result| Message::ServiceRestarted {
                        profile: profile_id,
                        result,
                    },
                )
            }
            Message::ServiceRestarted { profile, result } => match result {
                Ok(info) => self.update(Message::ServiceStarted {
                    profile,
                    result: Ok(info),
                }),
                Err(error) => {
                    // 重启失败时旧实例可能仍在运行（身份校验未过即未动它）：保留身份并转为
                    // Unknown，立即重新查询状态，不把它当成已停止，也不允许再起第二个实例。
                    let id = self.start_task.take();
                    self.finish_task(id);
                    self.phase = ServicePhase::Unknown;
                    self.scenario = Scenario::Stopped;
                    self.stop_gateway();
                    self.toast(error.clone());
                    self.log(LogLevel::Error, format!("restart failed · {error}"));
                    self.poll_service_status(true)
                }
            },
            Message::UnloadModel => self.stop_now(StopAction::Unload),
            Message::ServiceStarted { profile, result } => {
                let id = self.start_task.take();
                self.finish_task(id);
                match result {
                    Ok(info) => {
                        self.service_profile = Some(profile);
                        self.last_started_profile_id = Some(profile);
                        let model_ready = info.model_state == "ready" || info.generation_ready;
                        self.phase = if info.state == "starting" {
                            ServicePhase::Starting
                        } else if info.state == "ready" && model_ready {
                            ServicePhase::Ready
                        } else {
                            ServicePhase::Unready
                        };
                        // 受管实例的对外地址永远是配置里的端口；CLI 的随机内部端口只用于
                        // 遥测和网关转发，不能因为没有 api_url 就回退到对外端口——那会让
                        // 网关把请求转发给自己。
                        self.service_api_url = info.api_url.clone();
                        if !info.instance_id.is_empty() && !info.owner_id.is_empty() {
                            self.service_instance = info.instance_id.clone();
                            self.service_owner = info.owner_id.clone();
                        }
                        if info.child_pid > 0 {
                            self.service_child_pid = Some(info.child_pid as u32);
                        }
                        self.uptime_secs = 0;
                        self.reset_metrics();
                        self.scenario = Scenario::Ready;
                        self.telemetry_failures = 0;
                        self.toast(self.lang().service_ready());
                        self.log(
                            LogLevel::Ready,
                            format!(
                                "service ready · {} · instance {} · pid {:?}",
                                self.service_api_url.clone().unwrap_or_default(),
                                info.instance_id,
                                self.service_child_pid
                            ),
                        );
                    }
                    Err(error) => {
                        self.phase = ServicePhase::Stopped;
                        self.scenario = Scenario::Stopped;
                        self.service_api_url = None;
                        self.stop_gateway();
                        self.service_api_key.clear();
                        self.service_instance.clear();
                        self.service_owner.clear();
                        self.service_child_pid = None;
                        self.active_profile = None;
                        self.engine_version.clear();
                        self.reset_metrics();
                        self.uptime_secs = 0;
                        self.toast(error.clone());
                        self.log(LogLevel::Error, format!("start failed · {error}"));
                    }
                }
                let gateway = self.sync_gateway();
                let telemetry = self.poll_telemetry(true);
                Task::batch([gateway, telemetry])
            }
            Message::ServiceStopped(result) => {
                let id = self.stop_task.take();
                self.finish_task(id);
                match result {
                    Ok(info) => {
                        if let Some(error) = info.error {
                            self.log(LogLevel::Warn, format!("stop result · {error}"));
                        }
                        self.phase = ServicePhase::Stopped;
                        self.scenario = Scenario::Stopped;
                        self.service_api_url = None;
                        self.stop_gateway();
                        self.service_api_key.clear();
                        self.service_instance.clear();
                        self.service_owner.clear();
                        self.service_child_pid = None;
                        self.service_profile = None;
                        self.active_profile = None;
                        self.engine_version.clear();
                        self.uptime_secs = 0;
                        self.reset_metrics();
                        self.toast(self.lang().toast_stopped());
                        self.log(LogLevel::Info, "service stopped · port released");
                        match self
                            .pending_start
                            .take()
                            .and_then(|id| self.profile_index(id))
                        {
                            Some(index) => self.start_now(index),
                            None => Task::none(),
                        }
                    }
                    Err(error) => {
                        self.phase = ServicePhase::Unknown;
                        self.pending_start = None;
                        self.stop_gateway();
                        self.log(LogLevel::Warn, format!("stop failed · {error}"));
                        self.toast(format!("{}: {error}", self.lang().toast_stop_failed()));
                        self.poll_service_status(true)
                    }
                }
            }
            Message::ServiceStatus(generation, result) => {
                self.status_in_flight = false;
                if generation != self.observation_generation || self.phase == ServicePhase::Stopping
                {
                    return Task::none();
                }
                if self.phase == ServicePhase::Starting
                    && let Some(id) = self.start_task
                {
                    // 启动尚未返回时只读取阶段；旧的 ready 文件不能提前解锁按钮。
                    if let Ok(info) = result
                        && !info.phase.is_empty()
                        && let Some(task) = self.tasks.iter_mut().find(|task| task.id == id)
                    {
                        task.detail = info.phase;
                    }
                    return Task::none();
                }
                match result {
                    Ok(info) => {
                        if let Some(error) = info.error {
                            if matches!(self.phase, ServicePhase::Starting) {
                                self.log(LogLevel::Info, format!("runtime status · {error}"));
                            }
                        } else if info.state == "ready" || info.loaded_or_ready() {
                            let model_ready = info.model_state == "ready" || info.generation_ready;
                            let target = if model_ready {
                                ServicePhase::Ready
                            } else {
                                ServicePhase::Unready
                            };
                            if self.phase != target {
                                self.phase = target;
                                self.scenario = Scenario::Ready;
                            }
                            if let Some(url) = info.api_url {
                                self.service_api_url = Some(url);
                            }
                            if !info.instance_id.is_empty() && !info.owner_id.is_empty() {
                                self.service_instance = info.instance_id;
                                self.service_owner = info.owner_id;
                            }
                            if info.child_pid > 0 {
                                self.service_child_pid = Some(info.child_pid as u32);
                            }
                        } else if stopped_state(&info.state) {
                            self.phase = ServicePhase::Stopped;
                            self.scenario = Scenario::Stopped;
                            self.service_profile = None;
                            self.pending_start = None;
                            self.service_api_url = None;
                            self.service_api_key.clear();
                            self.service_instance.clear();
                            self.service_owner.clear();
                            self.service_child_pid = None;
                            self.active_profile = None;
                            self.engine_version.clear();
                            self.reset_metrics();
                            self.uptime_secs = 0;
                        } else if info.state == "starting" {
                            self.phase = ServicePhase::Starting;
                            self.scenario = Scenario::Loading;
                        }
                    }
                    Err(error) => {
                        if matches!(self.phase, ServicePhase::Starting) {
                            self.log(LogLevel::Info, format!("runtime status · {error}"));
                        }
                    }
                }
                self.sync_gateway()
            }
            Message::GatewayClosed {
                seq,
                host,
                external,
                error,
            } => {
                let was_current = self
                    .gateway
                    .as_ref()
                    .is_some_and(|handle| handle.seq == seq);
                if was_current {
                    self.gateway = None;
                }
                if let Some(error) = error.filter(|_| was_current) {
                    self.gateway_failed = Some((host, external));
                    self.log(LogLevel::Error, format!("gateway failed · {error}"));
                    self.toast(format!("{}: {error}", self.lang().gateway_failed()));
                }
                if let Some((host, external, target)) = self.gateway_pending.take() {
                    return self.start_gateway(host, external, target);
                }
                Task::none()
            }
            Message::ServiceSettled(target) => {
                if target == ServicePhase::Stopped {
                    return self.update(Message::ServiceStopped(Ok(RuntimeInfo::default())));
                }
                self.phase = target;
                if target == ServicePhase::Ready {
                    let id = self.start_task.take();
                    self.finish_task(id);
                }
                Task::none()
            }
            Message::TelemetryLoaded(generation, result) => {
                self.telemetry_in_flight = false;
                if generation != self.observation_generation {
                    return Task::none();
                }
                let usable = matches!(
                    self.phase,
                    ServicePhase::Starting | ServicePhase::Ready | ServicePhase::Unready
                ) && self.service_api_url.is_some();
                match result {
                    Ok(telemetry) if usable => {
                        if self.telemetry_failures > 0 || self.last_telemetry_sample.is_none() {
                            self.log(
                                LogLevel::Info,
                                format!(
                                    "telemetry sample · decode {:?} · ram {:.1}/{:.1} GB · requests {}",
                                    telemetry.live_throughput.decode.or_else(|| {
                                        telemetry.completed_throughput.as_ref()?.speed.decode
                                    }),
                                    telemetry.ram_used_gb,
                                    telemetry.ram_total_gb,
                                    telemetry.requests
                                ),
                            );
                        }
                        self.telemetry_failures = 0;
                        self.apply_telemetry(&telemetry);
                        self.phase = if telemetry.loaded {
                            ServicePhase::Ready
                        } else {
                            ServicePhase::Unready
                        };
                        self.scenario = if telemetry.loaded {
                            Scenario::Ready
                        } else {
                            Scenario::Loading
                        };
                    }
                    Err(error) if usable => {
                        self.telemetry_failures = self.telemetry_failures.saturating_add(1);
                        if self.telemetry_failures <= 3 {
                            self.log(LogLevel::Warn, format!("telemetry failed · {error}"));
                        }
                    }
                    Ok(_) | Err(_) => {}
                }
                Task::none()
            }
            Message::CopyBaseUrl => {
                let Some(url) = self.client_base_url() else {
                    self.toast("服务未运行");
                    return Task::none();
                };
                self.toast(self.lang().toast_copied());
                iced::clipboard::write(url)
            }
            Message::ToggleKeyVisibility => {
                self.show_key = !self.show_key;
                Task::none()
            }

            Message::OpenDialog(dialog) => {
                if matches!(dialog, Dialog::Connect) {
                    if self.phase != ServicePhase::Ready {
                        return Task::none();
                    }
                    self.show_key = false;
                    self.connect_lan_ip = None;
                    self.dialog = Some(dialog);
                    if self
                        .runtime_profile()
                        .is_some_and(|profile| profile.scope == Scope::Lan)
                    {
                        return Task::perform(
                            async {
                                tokio::task::spawn_blocking(platform::lan_ipv4)
                                    .await
                                    .ok()
                                    .flatten()
                            },
                            Message::LanAddressLoaded,
                        );
                    }
                    return Task::none();
                }
                self.dialog = Some(dialog);
                Task::none()
            }
            Message::LanAddressLoaded(address) => {
                if matches!(self.dialog, Some(Dialog::Connect)) {
                    self.connect_lan_ip = address;
                }
                Task::none()
            }
            Message::CloseDialog => {
                self.dialog = None;
                self.show_key = false;
                Task::none()
            }

            Message::SelectProfile(index) => {
                if index < self.profiles.len() && index != self.selected {
                    let target_id = self.profiles[index].id;
                    let current_dirty = self
                        .profiles
                        .get(self.selected)
                        .is_some_and(|profile| profile.dirty);
                    if current_dirty && self.discard_dirty_drafts() {
                        self.toast(self.lang().toast_draft_discarded());
                    }
                    self.selected = self
                        .profiles
                        .iter()
                        .position(|profile| profile.id == target_id)
                        .unwrap_or(0);
                }
                self.start_draft_check()
            }
            Message::NewProfile => {
                let id = self.profiles.iter().map(|p| p.id).max().unwrap_or(0) + 1;
                let name = format!("profile-{id}");
                let mut profile = self.selected_profile().clone();
                profile.id = id;
                profile.name = name.clone();
                profile.dirty = true;
                profile.port = crate::model::default_port(id);
                profile.cli_profile = self.unique_cli_profile(&profile_id_for(&name), id);
                // 复制来的 Key 要按新配置的凭据名重新写入 Credential Manager，否则重启后丢失。
                profile.key_dirty = !profile.api_key.trim().is_empty();
                self.profiles.push(profile);
                self.selected = self.profiles.len() - 1;
                self.state_dirty = true;
                self.refresh_engine_usage();
                self.toast(self.lang().toast_created());
                self.start_draft_check()
            }
            Message::SaveProfile => {
                if self.pending_start == Some(self.selected_profile().id) {
                    self.toast(self.lang().service_stopping());
                    return Task::none();
                }
                let profile = self.selected_profile();
                if profile.name.trim().is_empty() {
                    self.toast("配置名称不能为空");
                    return Task::none();
                }
                let port_ok = profile
                    .port
                    .trim()
                    .parse::<u16>()
                    .map(|value| value >= 1)
                    .unwrap_or(false);
                if !port_ok {
                    self.toast("监听端口必须是 1–65535");
                    return Task::none();
                }
                let parallel_ok = profile
                    .parallel
                    .trim()
                    .parse::<u16>()
                    .map(|value| (1..=16).contains(&value))
                    .unwrap_or(false);
                if !parallel_ok {
                    self.toast("并发请求必须是 1–16 的整数");
                    return Task::none();
                }
                if profile.scope == Scope::Lan && profile.api_key.trim().is_empty() {
                    self.toast(self.lang().lan_requires_key());
                    return Task::none();
                }
                let mut seen = HashSet::new();
                let invalid_args = profile.user_args.iter().any(|arg| {
                    let key = arg.key.trim();
                    if key.is_empty() {
                        return !arg.value.trim().is_empty();
                    }
                    !valid_extra_flag(key)
                        || service::is_reserved_arg(key)
                        || !seen.insert(key.to_ascii_lowercase())
                });
                if invalid_args {
                    self.toast(self.lang().extra_invalid());
                    return Task::none();
                }
                {
                    let profile = self.selected_profile_mut();
                    profile.name = profile.name.trim().to_owned();
                    profile
                        .user_args
                        .retain(|arg| !arg.key.trim().is_empty() || !arg.value.trim().is_empty());
                    for arg in &mut profile.user_args {
                        arg.key = arg.key.trim().to_owned();
                        arg.value = arg.value.trim().to_owned();
                    }
                }
                let name;
                {
                    let missing_id = self.selected_profile().cli_profile.trim().is_empty();
                    let owner_id = self.selected_profile().id;
                    let candidate = format!(
                        "{}-{}",
                        self.selected_profile().model,
                        self.selected_profile().id
                    );
                    let unique = if missing_id {
                        self.unique_cli_profile(&profile_id_for(&candidate), owner_id)
                    } else {
                        String::new()
                    };
                    let profile = self.selected_profile_mut();
                    if missing_id {
                        profile.cli_profile = unique;
                    }
                    profile.dirty = false;
                    name = profile.name.clone();
                }
                self.state_dirty = true;
                self.gateway_failed = None;
                self.persist();
                self.toast(self.lang().toast_saved());
                self.log(
                    LogLevel::Info,
                    format!("profile saved · {name} · draft only"),
                );
                let active = self
                    .active_profile
                    .as_ref()
                    .is_some_and(|active| active.id == self.selected_profile().id);
                if !active && let Some(cli) = self.cli.clone() {
                    let profile = self.selected_profile().clone();
                    if profile.source_config.is_none() && profile.local_path.is_none() {
                        self.toast("配置已保存为草稿；选择已安装的模型后才能启动");
                        return self.start_draft_check();
                    }
                    let options = self.run_options();
                    return Task::batch([
                        Task::perform(
                            async move {
                                service::sync_profile(&cli, &profile, &options)
                                    .await
                                    .map_err(|error| error.message)
                            },
                            Message::ProfileSynced,
                        ),
                        self.start_draft_check(),
                    ]);
                }
                self.start_draft_check()
            }
            Message::RequestRemoveProfile => {
                let running = self.is_running_index(self.selected);
                if matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping) {
                    self.toast(self.lang().delete_profile_busy());
                } else if running {
                    self.toast(self.lang().delete_profile_running());
                } else if self.profiles.len() <= 1 {
                    self.toast("至少保留一个配置");
                } else {
                    self.dialog = Some(Dialog::RemoveProfile);
                }
                Task::none()
            }
            Message::ConfirmRemoveProfile => {
                let selected_id = self.selected_profile().id;
                if matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping)
                    || self.is_running_index(self.selected)
                    || self.pending_start == Some(selected_id)
                {
                    self.dialog = None;
                    self.toast(self.lang().delete_profile_busy());
                    return Task::none();
                }
                if self.profiles.len() > 1 {
                    let removed_index = self.selected;
                    let removed = self.profiles.remove(removed_index);
                    storage::remove_cli_profile(&removed.cli_profile, removed.id);
                    if let Some(source) = removed.source_config.as_deref() {
                        dismiss_source(
                            &mut self.settings.dismissed_sources,
                            &self.profiles,
                            source,
                        );
                    }
                    if self.settings.default_profile_id == Some(removed.id) {
                        self.settings.default_profile_id = None;
                    }
                    if self.last_started_profile_id == Some(removed.id) {
                        self.last_started_profile_id = None;
                    }
                    if self.service_profile == Some(removed.id) {
                        self.service_profile = None;
                    }
                    self.selected = self.selected.min(self.profiles.len() - 1);
                    self.state_dirty = true;
                    self.persist();
                    self.toast(self.lang().toast_removed());
                }
                self.dialog = None;
                self.start_draft_check()
            }
            Message::SetDefaultProfile => {
                let profile = self.selected_profile();
                if profile.cli_profile.is_empty()
                    || self.settings.default_profile_id == Some(profile.id)
                {
                    return Task::none();
                }
                self.settings.default_profile_id = Some(profile.id);
                self.persist();
                self.toast(self.lang().default_profile_set());
                Task::none()
            }
            Message::EditorName(value) => {
                self.selected_profile_mut().name = value;
                self.touch();
                Task::none()
            }
            Message::EditorModel(choice) => {
                if let Some(family) = self
                    .catalog
                    .iter()
                    .find(|family| family.family == choice.id)
                    .cloned()
                {
                    let current_quant = self.selected_profile().quant.clone();
                    let size = family
                        .sizes
                        .iter()
                        .find(|size| size.installed && size.label == current_quant)
                        .or_else(|| family.sizes.iter().find(|size| size.installed))
                        .or_else(|| family.sizes.iter().find(|size| size.label == current_quant))
                        .or_else(|| family.sizes.first())
                        .cloned();
                    if let Some(size) = size {
                        self.select_catalog_size(&family, &size);
                    }
                } else if let Some(model) = self
                    .available_models
                    .iter()
                    .find(|model| {
                        model.id == choice.id
                            || model.name == choice.label
                            || service::model_display_name(&model.name) == choice.label
                    })
                    .cloned()
                {
                    self.bind_model(&model);
                } else {
                    self.selected_profile_mut().model = choice.label;
                }
                self.touch();
                self.refresh_engine_usage();
                self.start_draft_check()
            }
            Message::EditorQuant(choice) => {
                let family = self
                    .catalog
                    .iter()
                    .find(|family| family.sizes.iter().any(|size| size.id == choice.id))
                    .cloned();
                if let Some(family) = family {
                    let size = family
                        .sizes
                        .iter()
                        .find(|size| size.id == choice.id)
                        .cloned();
                    if let Some(size) = size {
                        self.select_catalog_size(&family, &size);
                        self.refresh_engine_usage();
                        self.touch();
                        return self.start_draft_check();
                    }
                }
                self.selected_profile_mut().quant = choice.label;
                self.touch();
                self.start_draft_check()
            }
            Message::EditorContext(value) => {
                self.selected_profile_mut().context = value;
                self.touch();
                Task::none()
            }
            Message::EditorParallel(value) => {
                self.selected_profile_mut().parallel = value;
                self.touch();
                Task::none()
            }
            Message::EditorAliases(value) => {
                self.selected_profile_mut().aliases = value;
                self.touch();
                Task::none()
            }
            Message::EditorDrafting(value) => {
                // 界面之外的消息也按 config/drafters.json 的开关回退到仍可用的草稿方式。
                let mtp = self.mtp_available();
                let dflash = self.dflash_available();
                let value = match value {
                    Drafting::Mtp if !mtp => {
                        if dflash {
                            Drafting::DFlash
                        } else {
                            Drafting::Off
                        }
                    }
                    Drafting::DFlash if !dflash => {
                        if mtp {
                            Drafting::Mtp
                        } else {
                            Drafting::Off
                        }
                    }
                    Drafting::Auto if !mtp => {
                        if dflash {
                            Drafting::DFlash
                        } else {
                            Drafting::Off
                        }
                    }
                    Drafting::Auto if !dflash => {
                        if mtp {
                            Drafting::Mtp
                        } else {
                            Drafting::Off
                        }
                    }
                    other => other,
                };
                self.selected_profile_mut().drafting = value;
                self.touch();
                self.start_draft_check()
            }
            Message::EditorImages(value) => {
                self.selected_profile_mut().images = value;
                self.touch();
                Task::none()
            }
            Message::EditorVisionGpu(value) => {
                self.selected_profile_mut().vision_gpu = value;
                self.touch();
                Task::none()
            }
            Message::EditorScope(value) => {
                self.selected_profile_mut().scope = value;
                self.touch();
                Task::none()
            }
            Message::EditorPort(value) => {
                self.selected_profile_mut().port = value;
                self.touch();
                Task::none()
            }
            Message::EditorApiKey(value) => {
                let profile = self.selected_profile_mut();
                profile.api_key = value;
                profile.key_dirty = true;
                self.touch();
                Task::none()
            }
            Message::ArgKey(index, value) => {
                if let Some(arg) = self.selected_profile_mut().user_args.get_mut(index) {
                    arg.key = value;
                }
                self.touch();
                Task::none()
            }
            Message::ArgValue(index, value) => {
                if let Some(arg) = self.selected_profile_mut().user_args.get_mut(index) {
                    arg.value = value;
                }
                self.touch();
                Task::none()
            }
            Message::AddArg => {
                self.selected_profile_mut().user_args.push(ArgPair {
                    key: String::new(),
                    value: String::new(),
                });
                self.touch();
                Task::none()
            }
            Message::RequestRemoveArg(index) => {
                self.dialog = Some(Dialog::RemoveArg { index });
                Task::none()
            }
            Message::ConfirmRemoveArg => {
                if let Some(Dialog::RemoveArg { index }) = self.dialog {
                    let args = &mut self.selected_profile_mut().user_args;
                    if index < args.len() {
                        args.remove(index);
                    }
                    self.touch();
                    self.toast(self.lang().toast_arg_removed());
                }
                self.dialog = None;
                Task::none()
            }
            Message::RelocateModel => {
                self.dialog = None;
                let profile = self.selected_profile();
                let start = profile
                    .local_path
                    .clone()
                    .or_else(|| profile.source_config.clone())
                    .unwrap_or_default();
                Task::perform(platform::pick_gguf(start), |path| {
                    Message::PathPicked(PathTarget::RelocateModel, path)
                })
            }

            Message::PickPath(target) => {
                if matches!(target, PathTarget::RelocateModel) {
                    Task::perform(platform::pick_gguf(String::new()), move |path| {
                        Message::PathPicked(target, path)
                    })
                } else {
                    let current = match target {
                        PathTarget::ModelDir => {
                            self.settings.models_dir().to_string_lossy().into_owned()
                        }
                        PathTarget::EngineDir => self
                            .settings
                            .components_dir()
                            .to_string_lossy()
                            .into_owned(),
                        _ => String::new(),
                    };
                    Task::perform(platform::pick_folder(current), move |path| {
                        Message::PathPicked(target, path)
                    })
                }
            }
            Message::PathPicked(target, path) => {
                let Some(path) = path else {
                    return Task::none();
                };
                match target {
                    PathTarget::ModelDir => {
                        self.settings.model_dir = path;
                        self.settings_dirty = true;
                    }
                    PathTarget::EngineDir => {
                        self.settings.engine_dir = path;
                        self.settings_dirty = true;
                    }
                    PathTarget::RelocateModel => {
                        let unbound = {
                            let profile = self.selected_profile_mut();
                            if profile.source_config.is_none() {
                                profile.local_path = Some(path.clone());
                                profile.missing = !std::path::Path::new(&path).is_file();
                                true
                            } else {
                                false
                            }
                        };
                        if unbound {
                            self.touch();
                            self.log(LogLevel::Info, "local gguf path updated in app registry");
                            self.toast("已更新本地 GGUF 位置，仍需绑定运行配置");
                        } else {
                            self.log(
                                LogLevel::Info,
                                "model relocate selected · binding requires upstream import workflow",
                            );
                            self.toast(self.lang().import_pending());
                        }
                    }
                }
                Task::none()
            }
            Message::ModelDir(value) => {
                self.settings.model_dir = value;
                self.settings_dirty = true;
                Task::none()
            }
            Message::EngineDir(value) => {
                self.settings.engine_dir = value;
                self.settings_dirty = true;
                Task::none()
            }
            Message::RestoreModelDir => {
                // 显式写回便携默认目录；留空会在下次启动时又被旧 CLI 目录自动接管。
                self.settings.model_dir = crate::model::default_models_root()
                    .to_string_lossy()
                    .into_owned();
                self.settings_dirty = true;
                self.toast(self.lang().action_restore_default());
                Task::none()
            }
            Message::RestoreEngineDir => {
                self.settings.engine_dir = Settings::defaults().engine_dir;
                self.settings_dirty = true;
                Task::none()
            }
            Message::CheckSpace => {
                let mut errors = Vec::new();
                let components = self.settings.components_dir();
                for dir in [
                    self.settings.models_dir().to_string_lossy().into_owned(),
                    components.to_string_lossy().to_string(),
                ] {
                    if let Err(error) = platform::check_writable(&dir) {
                        errors.push(error);
                    }
                }
                if errors.is_empty() {
                    self.toast(self.lang().toast_space_ok());
                    self.log(LogLevel::Ok, "directories writable");
                } else {
                    self.toast(errors.join("；"));
                    self.log(LogLevel::Error, errors.join("；"));
                }
                Task::none()
            }
            Message::RefreshEngines => {
                if self.engine_busy {
                    return Task::none();
                }
                self.engine_busy = true;
                self.log(
                    LogLevel::Info,
                    "refreshing runtime, models, engines and status",
                );
                Task::batch([self.load_remote(), self.poll_service_status(true)])
            }
            Message::BeginDownload => self.start_download(),
            Message::CancelDownload => self.cancel_download(),
            Message::DownloadProgress(seq, event) => self.apply_download_event(seq, event),
            Message::DraftPlanLoaded(seq, result) => {
                if let Some(check) = self.draft_check.as_mut()
                    && check.seq == seq
                {
                    check.loading = false;
                    match result {
                        Ok(value) => {
                            check.plan = Some(service::draft_plan(&value));
                            check.error = None;
                        }
                        Err(error) => {
                            check.plan = None;
                            check.error = Some(error);
                        }
                    }
                }
                Task::none()
            }
            Message::EngineUpdateChecked(component, result) => {
                self.checking_updates = false;
                match result {
                    Ok(info) => {
                        let entry = if component == "strata-engine" {
                            info.get("engine")
                        } else {
                            info["shape_engines"].as_array().and_then(|items| {
                                items.iter().find(|item| {
                                    item["component"].as_str() == Some(component.as_str())
                                })
                            })
                        };
                        let message = match entry {
                            Some(item) if item["status"] == "current" => {
                                format!("{component}：已是最新")
                            }
                            Some(item) => {
                                let version = item
                                    .pointer("/offered/version")
                                    .or_else(|| item.get("offered"))
                                    .and_then(serde_json::Value::as_str);
                                match version {
                                    Some(version) => format!("{component}：更新源提供 v{version}"),
                                    None => format!("{component}：未找到可用版本"),
                                }
                            }
                            None => format!("{component}：更新源未返回此引擎"),
                        };
                        self.apply_update_info(&info);
                        self.toast(message);
                    }
                    Err(error) => self.toast(format!("{component} 检查更新失败：{error}")),
                }
                Task::none()
            }
            Message::RuntimeUpdateChecked(result) => {
                self.checking_updates = false;
                match result {
                    Ok(info) => {
                        self.runtime_update_info = info.get("control").cloned();
                    }
                    Err(error) => self.toast(error),
                }
                Task::none()
            }
            Message::CheckUpdates | Message::CheckRuntimeUpdate | Message::CheckEngineUpdate(_) => {
                let runtime = matches!(message, Message::CheckRuntimeUpdate);
                let component = match message {
                    Message::CheckEngineUpdate(component) => Some(component),
                    _ => None,
                };
                if self.checking_updates {
                    return Task::none();
                }
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到 Strata 运行时");
                    return Task::none();
                };
                let mut options = self.long_options();
                if runtime {
                    self.dialog = Some(Dialog::History);
                    self.runtime_update_info = None;
                    options.components_dir = Some(
                        crate::model::default_components_root()
                            .display()
                            .to_string(),
                    );
                }
                self.checking_updates = true;
                self.log(LogLevel::Info, "update check requested");
                Task::perform(
                    async move {
                        cli.update_check(&options)
                            .await
                            .map_err(|error| error.message)
                    },
                    move |result| match &component {
                        Some(component) => Message::EngineUpdateChecked(component.clone(), result),
                        None if runtime => Message::RuntimeUpdateChecked(result),
                        None => Message::UpdateChecked(result),
                    },
                )
            }
            Message::InstallUpdate | Message::InstallRuntimeUpdate => {
                let runtime = matches!(message, Message::InstallRuntimeUpdate);
                if self.engine_busy {
                    self.toast("已有引擎操作正在进行");
                    return Task::none();
                }
                if self.phase == ServicePhase::External {
                    self.toast("外部实例运行中，暂不更新组件");
                    return Task::none();
                }
                if matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping) {
                    self.toast("等待服务状态稳定后再更新");
                    return Task::none();
                }
                if self.phase.is_ready() {
                    self.toast("请先暂停服务，再更新引擎与运行时");
                    return Task::none();
                }
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到 Strata 运行时");
                    return Task::none();
                };
                let mut options = self.long_options();
                // 更新/下载的 Strata 运行时统一装到程序目录下的 components。
                let dir = crate::model::default_components_root()
                    .to_string_lossy()
                    .into_owned();
                options.components_dir = Some(dir.clone());
                self.pending_portable_engine = (!runtime).then_some(dir);
                self.engine_busy = true;
                self.dialog = None;
                let detail = if runtime {
                    "Strata Control".to_owned()
                } else {
                    self.engine_update.clone().unwrap_or_default()
                };
                let title = self.lang().task_download_runtime();
                self.engine_task = Some(self.begin_task(title, detail));
                self.log(LogLevel::Info, "update install requested");
                Task::perform(
                    async move {
                        cli.update_install(&options, runtime)
                            .await
                            .map_err(|error| error.message)
                    },
                    move |result| {
                        Message::OperationDone(
                            if runtime {
                                "更新 Control（重启后生效）"
                            } else {
                                "更新引擎与运行时"
                            }
                            .to_owned(),
                            result,
                        )
                    },
                )
            }
            Message::UpdateChecked(result) => {
                self.checking_updates = false;
                match result {
                    Ok(value) => {
                        self.apply_update_info(&value);
                        let update = self.engine_update.is_some();
                        let summary = self
                            .engine_update
                            .clone()
                            .unwrap_or_else(|| "已是最新".to_owned());
                        self.last_update_check = Some(summary.clone());
                        self.log(LogLevel::Ok, format!("update check · {summary}"));
                        let auto = std::mem::take(&mut self.auto_check);
                        if update && auto && self.settings.auto_update && !self.phase.is_ready() {
                            self.log(LogLevel::Info, "auto update · installing");
                            self.toast(format!("发现更新，正在后台安装：{summary}"));
                            return self.update(Message::InstallUpdate);
                        }
                        if update && auto && self.phase.is_ready() {
                            self.log(LogLevel::Info, "update available · service is running");
                            self.toast("发现更新；暂停服务后可在引擎页安装".to_owned());
                        }
                        if !auto {
                            self.toast(summary);
                        }
                        self.load_remote()
                    }
                    Err(error) => {
                        let auto = std::mem::take(&mut self.auto_check);
                        self.log(LogLevel::Warn, format!("update check failed · {error}"));
                        if !auto {
                            let short = if error.chars().count() > 120 {
                                format!("{}…", error.chars().take(120).collect::<String>())
                            } else {
                                error
                            };
                            self.toast(format!("检查更新失败：{short}"));
                        }
                        Task::none()
                    }
                }
            }
            Message::VerifyEngine(version) => {
                if self.engine_busy {
                    return Task::none();
                }
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到 Strata 运行时");
                    return Task::none();
                };
                let profile = self.selected_profile().cli_profile.clone();
                if profile.is_empty() {
                    self.toast("先选择一个已绑定模型运行配置的配置");
                    return Task::none();
                }
                let options = self.long_options();
                self.engine_busy = true;
                let title = self.lang().task_verify();
                self.engine_task = Some(self.begin_task(title, version.clone()));
                self.log(LogLevel::Info, format!("verify engine · {version}"));
                Task::perform(
                    async move {
                        cli.components_verify(&profile, &options)
                            .await
                            .map_err(|error| error.message)
                    },
                    move |result| Message::OperationDone(format!("校验 {version}"), result),
                )
            }
            Message::OperationDone(label, result) => {
                let id = self.engine_task.take();
                self.finish_task(id);
                match result {
                    Ok(value) => {
                        self.log(
                            LogLevel::Ok,
                            format!("{label} · {}", summarize_json(&value)),
                        );
                        self.toast(format!("{label} 完成"));
                        if label.contains("更新") {
                            if let Some(dir) = self.pending_portable_engine.take() {
                                self.settings.engine_dir.clear();
                                self.settings_dirty = true;
                                self.log(
                                    LogLevel::Info,
                                    format!("runtime installed to portable dir · {dir}"),
                                );
                                self.toast("运行时已安装到程序目录；重启后生效");
                            }
                        }
                    }
                    Err(error) => {
                        self.pending_portable_engine = None;
                        self.log(LogLevel::Warn, format!("{label} 失败 · {error}"));
                        self.toast(format!("{label} 失败：{error}"));
                    }
                }
                self.engine_busy = false;
                if label.contains("更新") {
                    self.runtime_update_info = None;
                    self.last_update_info = None;
                    self.engine_update = None;
                }
                if label.contains("引擎") {
                    return self.load_remote();
                }
                Task::none()
            }
            Message::RollbackEngine(engine) => {
                if self.engine_busy {
                    return Task::none();
                }
                self.dialog = None;
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到 Strata 运行时");
                    return Task::none();
                };
                let options = self.long_options();
                self.engine_busy = true;
                let label = engine.clone();
                let title = self.lang().task_rollback_engine();
                self.engine_task = Some(self.begin_task(title, label.clone()));
                self.log(LogLevel::Info, format!("rollback engine · {engine}"));
                Task::perform(
                    async move {
                        cli.components_use(&engine, &options)
                            .await
                            .map_err(|error| error.message)
                    },
                    move |result| Message::OperationDone(format!("回滚引擎 {label}"), result),
                )
            }
            Message::DeleteEngine(engine) => {
                if self.engine_busy {
                    return Task::none();
                }
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到 Strata 运行时");
                    return Task::none();
                };
                let options = self.long_options();
                self.engine_busy = true;
                let label = engine.clone();
                let title = self.lang().task_delete_engine();
                self.engine_task = Some(self.begin_task(title, label.clone()));
                self.log(LogLevel::Info, format!("delete engine · {engine}"));
                self.dialog = None;
                Task::perform(
                    async move {
                        cli.components_remove(&engine, &options)
                            .await
                            .map_err(|error| error.message)
                    },
                    move |result| Message::OperationDone(format!("删除引擎 {label}"), result),
                )
            }
            Message::RequestRemoveEngine(engine) => {
                self.dialog = Some(Dialog::RemoveEngine { engine });
                Task::none()
            }
            Message::ConfirmRemoveEngine => {
                if let Some(Dialog::RemoveEngine { engine }) = self.dialog.clone() {
                    return self.update(Message::DeleteEngine(engine));
                }
                self.dialog = None;
                Task::none()
            }

            Message::Proxy(value) => {
                self.settings.proxy = value;
                self.settings_dirty = true;
                Task::none()
            }
            Message::UpdateSource(value) => {
                self.settings.update_source = value;
                self.settings_dirty = true;
                Task::none()
            }
            Message::SetDownloadSource(value) => {
                self.settings.download_source = Some(value.clone());
                storage::save_download_source(&value);
                self.settings_dirty = true;
                Task::none()
            }
            Message::ToggleAutostart(value) => {
                match platform::set_autostart(value) {
                    Ok(()) => {
                        self.settings.autostart = value;
                        self.settings_dirty = true;
                        self.log(
                            LogLevel::Info,
                            format!(
                                "autostart {} · HKCU Run readback follows",
                                if value { "enabled" } else { "disabled" }
                            ),
                        );
                        self.settings.autostart = platform::autostart_enabled();
                        self.toast(if self.settings.autostart {
                            "已启用登录自启"
                        } else {
                            "已关闭登录自启"
                        });
                    }
                    Err(error) => {
                        self.settings.autostart = platform::autostart_enabled();
                        self.toast(format!("登录自启失败：{error}"));
                        self.log(LogLevel::Warn, format!("autostart failed · {error}"));
                    }
                }
                Task::none()
            }
            Message::SetAutoUpdate(value) => {
                self.settings.auto_update = value;
                self.settings_dirty = true;
                Task::none()
            }
            Message::SetAutoDeleteOld(value) => {
                self.settings.auto_delete_old = value;
                self.settings_dirty = true;
                Task::none()
            }
            Message::RestoreDefaults => {
                let locale = self.locale;
                let actual_autostart = platform::autostart_enabled();
                let size = (self.settings.window_width, self.settings.window_height);
                let dismissed = std::mem::take(&mut self.settings.dismissed_sources);
                self.settings = Settings::defaults();
                self.settings.dismissed_sources = dismissed;
                (self.settings.window_width, self.settings.window_height) = size;
                self.settings.locale = locale;
                self.settings.autostart = actual_autostart;
                self.settings_dirty = true;
                self.persist();
                storage::save_download_source(self.settings.download_source_choice());
                self.toast(self.lang().toast_restored());
                Task::none()
            }
            Message::HistoryAction(channel) => {
                self.log(LogLevel::Info, format!("history action · {channel}"));
                if channel == "app-update" {
                    self.update(Message::OpenReleases)
                } else if channel.contains("update") {
                    self.update(Message::CheckUpdates)
                } else if channel.contains("history") {
                    self.dialog = Some(Dialog::History);
                    Task::none()
                } else {
                    Task::none()
                }
            }
            Message::OpenReleases => {
                platform::open_url(&self.settings.update_source);
                self.toast("已打开 Releases 页面");
                Task::none()
            }

            Message::ClearLogs => {
                self.logs.clear();
                Task::none()
            }
            Message::CopyLogs => {
                let text = self
                    .logs
                    .iter()
                    .map(|line| {
                        if line.time.is_empty() {
                            format!("{} {}", level_label(line.level), line.text)
                        } else {
                            format!("{} {} {}", line.time, level_label(line.level), line.text)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.toast(self.lang().toast_copied());
                iced::clipboard::write(text)
            }
            Message::CopyText(text) => {
                self.toast(self.lang().toast_copied());
                iced::clipboard::write(text)
            }
            Message::WindowOpened(id) => {
                self.window_id = Some(id);
                let set_icon = window::run(id, platform::set_taskbar_icon).discard();
                if self.window_visible {
                    set_icon.chain(window::set_mode(id, window::Mode::Windowed))
                } else {
                    set_icon
                }
            }
            Message::WindowResized(size) => {
                if size.width >= 980.0 && size.height >= 620.0 {
                    // 只在内存里更新，关闭/退出时统一落盘，避免拖动窗口期间反复写磁盘。
                    self.settings.window_width = size.width;
                    self.settings.window_height = size.height;
                }
                Task::none()
            }
            Message::WindowFocused => {
                let was_visible = std::mem::replace(&mut self.window_visible, true);
                if !was_visible && self.page == Page::Overview {
                    self.poll_telemetry(true)
                } else {
                    Task::none()
                }
            }
            Message::WindowClose(id) => {
                // 记下主窗口句柄，由弹窗决定是缩到托盘还是退出。后台下载在这里不停：
                // 缩到托盘或取消关闭时继续下载（设计 §8），真正退出时由 RequestQuit 结束下载进程树。
                self.window_id = Some(id);
                if self.quitting {
                    // 已经在停止服务退出，别再弹一次确认框。
                    return Task::none();
                }
                // 关闭一定先询问，绝不静默退出。托盘之前没起来时再补启动一次，
                // 成功后弹窗里才会出现“最小化到托盘”。
                self.dialog = Some(Dialog::CloseConfirm);
                if self.tray_active || self.tray_retry_pending {
                    Task::none()
                } else {
                    self.tray_retry_pending = true;
                    Task::perform(
                        async {
                            tokio::task::spawn_blocking(tray::start)
                                .await
                                .unwrap_or(false)
                        },
                        Message::TrayStarted,
                    )
                }
            }
            Message::TrayStarted(active) => {
                self.tray_retry_pending = false;
                self.tray_active = active;
                if active {
                    self.log(LogLevel::Ok, "system tray ready");
                } else {
                    self.log(LogLevel::Warn, "system tray unavailable");
                }
                Task::none()
            }
            Message::MinimizeToTray => {
                if self.quitting {
                    return Task::none();
                }
                if !self.tray_active {
                    // 没有托盘图标就隐藏窗口会变成“找不回来”的假退出，保持窗口不动。
                    self.toast(self.lang().toast_tray_unavailable());
                    return Task::none();
                }
                let Some(id) = self.window_id else {
                    return Task::none();
                };
                self.dialog = None;
                self.persist();
                self.window_visible = false;
                self.log(LogLevel::Info, "window hidden to tray");
                window::set_mode(id, window::Mode::Hidden)
            }
            Message::RequestQuit => {
                if self.quitting {
                    return Task::none();
                }
                self.quitting = true;
                self.dialog = None;
                self.persist();
                self.stop_gateway();
                self.toast(self.lang().toast_quitting());
                // 退出应用时一并结束下载进程树，避免界面关闭后安装器继续在后台下载。
                if let Some(control) = &self.download_control {
                    control.stop();
                }
                if self.cli.is_some()
                    && (self.phase.is_ready() || self.phase == ServicePhase::Unknown)
                {
                    self.log(LogLevel::Info, "quit requested · stopping owned instance");
                    self.phase = ServicePhase::Stopping;
                    if let Some(cli) = self.cli.clone() {
                        if let Some(profile) = self.runtime_profile().cloned() {
                            let options = self.run_options();
                            let owner = self.service_owner.clone();
                            let instance = self.service_instance.clone();
                            return Task::perform(
                                async move {
                                    // 退出不能被 CLI 卡住：最多等 6 秒，然后无论如何关掉界面
                                    // （实例以 --die-with-pid 启动，会随本进程结束而回收）。
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(6),
                                        stop_owned(
                                            &cli,
                                            &profile.cli_profile,
                                            owner,
                                            instance,
                                            &options,
                                        ),
                                    )
                                    .await;
                                },
                                |()| Message::QuitAfterStop,
                            );
                        }
                    }
                }
                iced::exit()
            }
            Message::QuitAfterStop => {
                if let Some(control) = &self.download_control {
                    control.stop();
                }
                iced::exit()
            }
            Message::TrayAction(action) => match action {
                tray::Action::Show => match self.window_id {
                    Some(id) => window::set_mode(id, window::Mode::Windowed)
                        .chain(window::minimize(id, false))
                        .chain(window::gain_focus(id)),
                    None => Task::none(),
                },
                tray::Action::ToggleService => {
                    // 局域网启动要确认暴露范围；窗口隐藏时先把界面带回前台。
                    let show =
                        if self.selected_profile().scope == Scope::Lan && !self.phase.is_ready() {
                            self.update(Message::TrayAction(tray::Action::Show))
                        } else {
                            Task::none()
                        };
                    show.chain(self.update(Message::ServiceAction))
                }
                tray::Action::CopyUrl => self.update(Message::CopyBaseUrl),
                tray::Action::Quit => self.update(Message::RequestQuit),
            },
            Message::ExternalProbed(result) => {
                self.external_probe_in_flight = false;
                let idle = matches!(
                    self.phase,
                    ServicePhase::Stopped | ServicePhase::NotConfigured | ServicePhase::External
                );
                match result {
                    Some((url, model)) if idle => {
                        if self.phase != ServicePhase::External {
                            self.log(
                                LogLevel::Warn,
                                format!("detected external instance · {url} · {model} · read-only"),
                            );
                            self.phase = ServicePhase::External;
                            self.scenario = Scenario::External;
                            self.stop_gateway();
                        }
                        self.service_api_url = Some(url);
                        self.external_model = model;
                    }
                    None if self.phase == ServicePhase::External => {
                        self.log(LogLevel::Info, "external instance disappeared");
                        self.phase = ServicePhase::Stopped;
                        self.scenario = Scenario::Stopped;
                        self.service_api_url = None;
                        self.external_model.clear();
                    }
                    _ => {}
                }
                Task::none()
            }
        }
    }

    fn reset_metrics(&mut self) {
        self.chart_revision = self.chart_revision.wrapping_add(1);
        self.observation_generation = self.observation_generation.wrapping_add(1);
        self.last_telemetry_sample = None;
        self.last_telemetry_poll = None;
        self.last_status_poll = None;
        self.metrics = Metrics::blank();
        self.apply_local_hardware();
    }

    fn apply_local_hardware(&mut self) {
        let local = &self.local_hardware;
        self.metrics.ram_used = local.ram_used_gb;
        self.metrics.ram_total = local.ram_total_gb;
        self.metrics.vram_total = local.vram_total_gb;
        self.metrics.gpu.clone_from(&local.gpu);
    }

    fn on_tick(&mut self) -> Task<Message> {
        let overview_visible = self.window_visible && self.page == Page::Overview;
        // 下载时 tick 为 40 ms；系统内存读数每秒刷新一次就够。
        if overview_visible
            && !self.phase.is_ready()
            && poll_due(self.last_ram_sample, 1)
            && let Some((used, total)) = {
                self.last_ram_sample = Some(Instant::now());
                hardware::ram_usage()
            }
        {
            self.metrics.ram_used = used;
            self.metrics.ram_total = total;
        }
        if overview_visible && self.phase.is_ready() && self.demo_mode() {
            self.uptime_secs = self.uptime_secs.saturating_add(1);
            self.demo_tick = self.demo_tick.wrapping_add(1);
            self.metrics.tick(self.demo_tick);
            self.chart_revision = self.chart_revision.wrapping_add(1);
        }
        if let Some((_, created)) = &self.toast
            && created.elapsed() >= Duration::from_secs(3)
        {
            self.toast = None;
        }
        let mut tasks = Vec::new();
        // 设置项只写一个小 JSON，但也不在界面线程上做文件 IO：交给阻塞线程池，按序号丢弃旧快照。
        // 配置草稿与凭据留到显式保存/退出时再写，避免输入时反复阻塞。
        if self.settings_dirty {
            self.settings_dirty = false;
            let settings = self.settings.clone();
            let generation = storage::settings_generation();
            tasks.push(
                Task::perform(
                    async move {
                        let _ = tokio::task::spawn_blocking(move || {
                            storage::save_settings_at(&settings, generation)
                        })
                        .await;
                    },
                    |()| (),
                )
                .discard(),
            );
        }

        // 有下载类任务时低频查询 Strata 的下载队列，拿到真实字节数、速度与剩余时间。
        let download_task = self
            .start_task
            .or_else(|| self.pending_portable_engine.as_ref().and(self.engine_task));
        if !self.downloads_in_flight
            && poll_due(self.last_download_poll, 3)
            && let Some(task_id) = download_task
            && let Some(cli) = self.cli.clone()
        {
            self.downloads_in_flight = true;
            self.last_download_poll = Some(Instant::now());
            let options = self.run_options();
            tasks.push(Task::perform(
                async move { cli.downloads(&options).await.map_err(|error| error.message) },
                move |result| Message::DownloadsPolled(task_id, result),
            ));
        }
        if self.cli.is_some()
            && matches!(
                self.phase,
                ServicePhase::Stopped | ServicePhase::NotConfigured | ServicePhase::External
            )
            && self.last_external_probe.elapsed() >= Duration::from_secs(10)
        {
            tasks.push(self.probe_external());
        }
        tasks.push(self.poll_telemetry(false));
        tasks.push(self.poll_service_status(false));
        Task::batch(tasks)
    }

    fn poll_telemetry(&mut self, immediate: bool) -> Task<Message> {
        let overview_visible = self.window_visible && self.page == Page::Overview;
        let period = if overview_visible { 1 } else { 10 };
        if self.demo_mode()
            || !self.phase.is_ready()
            || self.telemetry_in_flight
            || !(immediate || poll_due(self.last_telemetry_poll, period))
        {
            return Task::none();
        }
        let Some(url) = self.service_api_url.clone() else {
            return Task::none();
        };
        let key = self.service_api_key.clone();
        let generation = self.observation_generation;
        self.telemetry_in_flight = true;
        self.last_telemetry_poll = Some(Instant::now());
        Task::perform(
            async move { telemetry::fetch(&url, &key).await },
            move |result| Message::TelemetryLoaded(generation, result),
        )
    }

    fn poll_service_status(&mut self, immediate: bool) -> Task<Message> {
        let starting = self.phase == ServicePhase::Starting;
        let unknown = self.phase == ServicePhase::Unknown;
        let period = if starting {
            2
        } else if unknown {
            5
        } else {
            10
        };
        if self.status_in_flight
            || !(starting || unknown || self.phase.is_ready())
            || !(immediate || poll_due(self.last_status_poll, period))
        {
            return Task::none();
        }
        let (Some(cli), Some(profile)) = (
            self.cli.clone(),
            self.runtime_profile()
                .map(|profile| &profile.cli_profile)
                .filter(|name| !name.is_empty())
                .cloned(),
        ) else {
            return Task::none();
        };
        let options = self.run_options();
        let generation = self.observation_generation;
        self.status_in_flight = true;
        self.last_status_poll = Some(Instant::now());
        Task::perform(
            async move {
                cli.runtime_status(&profile, &options)
                    .await
                    .map(|value| service::parse_runtime(&value))
                    .map_err(|error| error.message)
            },
            move |result| Message::ServiceStatus(generation, result),
        )
    }

    fn apply_telemetry(&mut self, telemetry: &Telemetry) {
        self.chart_revision = self.chart_revision.wrapping_add(1);
        let overview_visible = self.window_visible && self.page == Page::Overview;
        if !overview_visible || !self.telemetry_fresh() || !telemetry.loaded {
            self.metrics.pcie_history.clear();
        }
        if telemetry.loaded {
            self.metrics.throughput.observe(
                telemetry.live_throughput,
                telemetry.completed_throughput.as_ref(),
            );
        } else {
            self.metrics.throughput = ThroughputHistory::default();
        }
        self.last_telemetry_sample = Some(Instant::now());
        self.uptime_secs = telemetry.uptime_s;
        if !telemetry.engine_version.is_empty() {
            self.engine_version = telemetry.engine_version.clone();
        }
        self.metrics.ram_used = telemetry.ram_used_gb;
        self.metrics.ram_total = telemetry.ram_total_gb;
        self.metrics.vram_used = telemetry.vram_used_gb;
        self.metrics.vram_total = telemetry.vram_total_gb;
        if !telemetry.gpu.is_empty() {
            self.metrics.gpu = telemetry.gpu.clone();
        }
        self.metrics.pcie_gen = telemetry.pcie_gen;
        self.metrics.pcie_lanes = telemetry.pcie_lanes;
        self.metrics.pcie_max_gen = telemetry.pcie_max_gen;
        self.metrics.pcie_mbps = telemetry.pcie_mbps;
        self.metrics.requests = telemetry.requests;
        self.metrics.input_tokens = telemetry.input_tokens;
        self.metrics.output_tokens = telemetry.output_tokens;
        self.metrics.cached_tokens = telemetry.cached_tokens;
        self.metrics.has_session_stats = telemetry.has_session_stats;
        if overview_visible && telemetry.loaded && telemetry.pcie_lanes > 0 {
            push_capped(&mut self.metrics.pcie_history, telemetry.pcie_mbps);
        }
    }

    pub fn subscription(&self) -> iced::Subscription<Message> {
        let downloading = self
            .download
            .as_ref()
            .is_some_and(|job| job.state == DownloadState::Running);
        let live = (self.window_visible && self.page == Page::Overview && self.phase.is_ready())
            || self.settings_dirty
            || self.toast.is_some()
            || !self.tasks.is_empty()
            || downloading
            || matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping);
        let tick = if downloading {
            // 不定进度跑马灯需要较高的刷新率才顺滑。
            Duration::from_millis(40)
        } else if live {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(10)
        };

        iced::Subscription::batch([
            iced::time::every(tick).map(|_| Message::Tick),
            window::open_events().map(Message::WindowOpened),
            window::close_requests().map(Message::WindowClose),
            window::resize_events().map(|(_, size)| Message::WindowResized(size)),
            iced::event::listen_with(|event, status, _| match event {
                iced::Event::Window(window::Event::Focused) => Some(Message::WindowFocused),
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                }) if status == iced::event::Status::Ignored => Some(Message::CloseDialog),
                _ => None,
            }),
            // 托盘事件由独立线程推送，只有真的点击菜单时才唤醒界面。
            tray::subscription().map(Message::TrayAction),
        ])
    }

    pub fn theme(&self) -> iced::Theme {
        iced::Theme::Dark
    }

    pub fn view(&self) -> iced::Element<'_, Message> {
        crate::ui::view(self)
    }
}

/// 删除配置后记住它引用的模型来源，避免下次刷新模型列表时又自动生成同一个配置。
/// 仍有其他配置引用同一来源时不记（那些配置本身就占着这个来源）。
fn dismiss_source(dismissed: &mut Vec<String>, remaining: &[Profile], source: &str) {
    let key = service::source_key(source);
    let referenced = remaining
        .iter()
        .filter_map(|profile| profile.source_config.as_deref())
        .any(|other| service::source_key(other) == key);
    if !referenced && !dismissed.contains(&key) {
        dismissed.push(key);
    }
}

/// 变更命令前确认到的实例身份。
enum Identity {
    Owned {
        owner: String,
        instance: String,
    },
    /// 运行时报告实例已不在运行，无需（也不能）再发停止/重启。
    NotRunning(RuntimeInfo),
}

fn stopped_state(state: &str) -> bool {
    matches!(state, "stopped" | "exited" | "not_running")
}

/// 停止/重启必须带服务端原子身份前置条件（设计 §7.3）。缺少 owner/instance 时先从运行时
/// 状态读回；仍然缺失就拒绝，绝不发出不带 `--if-owner-id/--if-instance-id` 的变更命令。
async fn resolve_identity(
    cli: &Cli,
    profile: &str,
    owner: String,
    instance: String,
    options: &RunOptions,
) -> Result<Identity, String> {
    if !owner.trim().is_empty() && !instance.trim().is_empty() {
        return Ok(Identity::Owned { owner, instance });
    }
    let status = cli
        .runtime_status(profile, options)
        .await
        .map_err(|error| error.message)?;
    let info = service::parse_runtime(&status);
    if info.error.is_none() && stopped_state(&info.state) {
        return Ok(Identity::NotRunning(info));
    }
    if !info.owner_id.is_empty() && !info.instance_id.is_empty() {
        return Ok(Identity::Owned {
            owner: info.owner_id,
            instance: info.instance_id,
        });
    }
    Err("无法确认实例身份（缺少 owner/instance id），为避免误停其他实例未执行操作".to_owned())
}

/// 按已确认身份停止自有实例；实例已经不在运行也视为停止成功。
async fn stop_owned(
    cli: &Cli,
    profile: &str,
    owner: String,
    instance: String,
    options: &RunOptions,
) -> Result<RuntimeInfo, String> {
    let (owner, instance) = match resolve_identity(cli, profile, owner, instance, options).await? {
        Identity::Owned { owner, instance } => (owner, instance),
        Identity::NotRunning(info) => return Ok(info),
    };
    let value = cli
        .runtime_stop(
            profile,
            Some(owner.as_str()),
            Some(instance.as_str()),
            options,
        )
        .await
        .map_err(|error| error.message)?;
    let info = service::parse_runtime(&value);
    if value.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
        && stopped_state(&info.state)
    {
        Ok(info)
    } else {
        Err(info.error.unwrap_or(info.state))
    }
}

/// 下载流：先跑安装器（模型 / 预测草稿 / 引擎状态），再按需补 DFlash2 草稿，逐行解析 jsonl 进度。
fn download_stream(
    cli: Cli,
    options: RunOptions,
    target: DownloadTarget,
    drafting: Drafting,
    images: bool,
    draft_stage: String,
    control: Arc<DownloadControl>,
) -> impl iced::futures::Stream<Item = DownloadEvent> + Send + 'static {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DownloadEvent>();
    // 安装器的引擎步骤经 `strata_control.updater` 下载，事件里没有字节数；该下载器把
    // 半截文件写在 `<components>\.updates\partial\*.part`，这里交给 stderr/轮询补充进度。
    let parts_dir = options
        .components_dir
        .as_ref()
        .filter(|dir| !dir.trim().is_empty())
        .map(|dir| std::path::Path::new(dir).join(".updates").join("partial"));
    tokio::spawn(async move {
        let (ok, mut message) = run_installer_jsonl(
            cli.install(&target.family, &target.model, images, &options),
            &tx,
            &control,
            parts_dir.clone(),
        )
        .await;
        // 用户点了停止：不再继续下载预测草稿，也不再改写弹窗状态。
        if ok && !control.is_cancelled() && drafting != Drafting::Off {
            let _ = tx.send(DownloadEvent::Step(draft_stage));
            // 草稿下载来源可在 config/drafters.json 里单独指定。
            let mut draft_options = options.clone();
            if let Some(source) = crate::drafters::source_for(drafting.cli_mode()) {
                draft_options.download_source = Some(source.to_owned());
            }
            let (draft_ok, draft_message) = run_installer_jsonl(
                cli.drafting_fetch(
                    &target.family,
                    &target.model,
                    drafting.cli_mode(),
                    None,
                    &draft_options,
                ),
                &tx,
                &control,
                parts_dir,
            )
            .await;
            if !draft_ok {
                // 预测草稿失败不影响已下载的模型本体，只作为提示保留在完成弹窗里。
                let _ = tx.send(DownloadEvent::Detail(draft_message.clone()));
                if !draft_message.trim().is_empty() {
                    message = draft_message;
                }
            }
        }
        let message = if !ok && message.is_empty() {
            "installer failed".to_owned()
        } else {
            message
        };
        let _ = tx.send(DownloadEvent::Finished { ok, message });
    });
    iced::futures::stream::poll_fn(move |cx| rx.poll_recv(cx))
}

/// 第三方模型：先由 App 下载 GGUF（断点续传），再交给上游登记成自有构建。
fn third_party_download_stream(
    cli: Cli,
    options: RunOptions,
    family: &'static crate::third_party::Family,
    build: &'static crate::third_party::Build,
    models_root: PathBuf,
    steps: [String; 3],
    proxy: Option<String>,
    control: Arc<DownloadControl>,
) -> impl iced::futures::Stream<Item = DownloadEvent> + Send + 'static {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DownloadEvent>();
    tokio::spawn(async move {
        // 家族配置了独立 data_dir 时，GGUF 也进那个目录，官方的模型目录不受影响。
        let dir = family.model_folder(&models_root);
        let stop = |tx: &tokio::sync::mpsc::UnboundedSender<DownloadEvent>, message: String| {
            let _ = tx.send(DownloadEvent::Finished { ok: false, message });
        };
        if let Err(error) = tokio::fs::create_dir_all(&dir).await {
            stop(&tx, format!("无法创建模型目录 {}：{error}", dir.display()));
            return;
        }

        let mut builder = reqwest::Client::builder().connect_timeout(Duration::from_secs(30));
        if let Some(proxy) = proxy.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            match reqwest::Proxy::all(proxy) {
                Ok(value) => builder = builder.proxy(value),
                Err(error) => {
                    stop(&tx, format!("下载代理不可用（{proxy}）：{error}"));
                    return;
                }
            }
        }
        let client = match builder.build() {
            Ok(client) => client,
            Err(error) => {
                stop(&tx, format!("无法创建下载连接：{error}"));
                return;
            }
        };

        let _ = tx.send(DownloadEvent::Step(steps[0].clone()));
        if let Err(error) =
            download_third_party_file(&client, family, &build.main, &dir, &tx, &control).await
        {
            stop(&tx, error);
            return;
        }

        let _ = tx.send(DownloadEvent::Step(steps[1].clone()));
        if let Err(error) =
            download_third_party_file(&client, family, &family.mmproj, &dir, &tx, &control).await
        {
            stop(&tx, error);
            return;
        }

        // tokenizer 交给安装器：先用本机 HF tokenizer，没有就从官方源按 SHA-256 下载。
        let _ = tx.send(DownloadEvent::Step(steps[2].clone()));
        // MTP 在安装器里构建：本家族的来源优先，其次是全局“模型下载来源”。
        let mut install_options = options.clone();
        if let Some(root) = family.data_root() {
            // 安装器按这个模型目录定位文件；打包与预处理仍由 data_dir 的独立设置决定。
            install_options.models_dir = Some(root.join("models").to_string_lossy().into_owned());
        }
        if let Some(source) = family.drafter_source("mtp") {
            install_options.download_source = Some(source);
        }
        let (ok, message) = run_installer_jsonl(
            cli.install_custom(family, build, &dir, &install_options),
            &tx,
            &control,
            None,
        )
        .await;
        let _ = tx.send(DownloadEvent::Finished { ok, message });
    });
    iced::futures::stream::poll_fn(move |cx| rx.poll_recv(cx))
}

/// 下载一个文件：已有完整文件就跳过，半截文件按 Range 续传；失败时保留半截留给下一次。
async fn download_third_party_file(
    client: &reqwest::Client,
    family: &crate::third_party::Family,
    file: &crate::third_party::RemoteFile,
    dir: &Path,
    tx: &tokio::sync::mpsc::UnboundedSender<DownloadEvent>,
    control: &Arc<DownloadControl>,
) -> Result<(), String> {
    use iced::futures::StreamExt;
    use tokio::io::AsyncWriteExt;

    let dest = dir.join(&file.name);
    let mut have = tokio::fs::metadata(&dest)
        .await
        .map(|meta| meta.len())
        .unwrap_or(0);
    if have == file.bytes {
        return Ok(());
    }
    if have > file.bytes {
        let _ = tokio::fs::remove_file(&dest).await;
        have = 0;
    }

    let mut last = String::new();
    for url in crate::third_party::urls(family, file) {
        if control.is_cancelled() {
            return Err("已停止".to_owned());
        }
        let mut request = client.get(&url);
        if have > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                last = format!("{url}：{error}");
                continue;
            }
        };
        let status = response.status();
        if !status.is_success() {
            last = format!("{url}：HTTP {status}");
            continue;
        }
        if have > 0 && status != reqwest::StatusCode::PARTIAL_CONTENT {
            have = 0;
        }
        let mut out = if have > 0 {
            tokio::fs::OpenOptions::new().append(true).open(&dest).await
        } else {
            tokio::fs::File::create(&dest).await
        }
        .map_err(|error| format!("无法写入 {}：{error}", dest.display()))?;

        let mut stream = Box::pin(response.bytes_stream());
        let mut done = have;
        let mut emitted = Instant::now() - Duration::from_secs(5);
        let mut broken: Option<String> = None;
        while let Some(chunk) = stream.next().await {
            if control.is_cancelled() {
                return Err("已停止".to_owned());
            }
            match chunk {
                Ok(bytes) => {
                    out.write_all(&bytes)
                        .await
                        .map_err(|error| format!("写入 {} 失败：{error}", dest.display()))?;
                    done += bytes.len() as u64;
                    if emitted.elapsed() >= Duration::from_millis(250) {
                        let _ = tx.send(DownloadEvent::Progress {
                            label: String::new(),
                            done,
                            total: file.bytes,
                        });
                        emitted = Instant::now();
                    }
                }
                Err(error) => {
                    broken = Some(format!("{url}：{error}"));
                    break;
                }
            }
        }
        let _ = out.flush().await;
        drop(out);
        if done == file.bytes {
            let _ = tx.send(DownloadEvent::Progress {
                label: String::new(),
                done,
                total: file.bytes,
            });
            return Ok(());
        }
        have = done;
        last = broken.unwrap_or_else(|| format!("{url}：只收到 {done} / {} 字节", file.bytes));
    }
    Err(if last.is_empty() {
        "没有可用的下载源".to_owned()
    } else {
        last
    })
}

/// 只补预测草稿的下载流：用运行配置定位数据目录；没有配置时退回家族/模型名。
fn draft_download_stream(
    cli: Cli,
    options: RunOptions,
    config: Option<String>,
    family: String,
    model: String,
    mode: &'static str,
    source: Option<String>,
    data_dir: Option<String>,
    stage: String,
    control: Arc<DownloadControl>,
) -> impl iced::futures::Stream<Item = DownloadEvent> + Send + 'static {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DownloadEvent>();
    tokio::spawn(async move {
        let _ = tx.send(DownloadEvent::Step(stage));
        let mut options = options;
        if let Some(source) = source {
            options.download_source = Some(source);
        }
        let command = match config.filter(|path| std::path::Path::new(path).is_file()) {
            Some(path) => cli.drafting_fetch_config(&path, mode, data_dir.as_deref(), &options),
            None => cli.drafting_fetch(&family, &model, mode, data_dir.as_deref(), &options),
        };
        let (ok, message) = run_installer_jsonl(command, &tx, &control, None).await;
        let message = if !ok && message.is_empty() {
            "drafting download failed".to_owned()
        } else {
            message
        };
        let _ = tx.send(DownloadEvent::Finished { ok, message });
    });
    iced::futures::stream::poll_fn(move |cx| rx.poll_recv(cx))
}

/// 运行一条 `--output jsonl` 的安装命令，把事件转成 `DownloadEvent`；返回 (成功, 错误信息)。
async fn run_installer_jsonl(
    mut command: tokio::process::Command,
    tx: &tokio::sync::mpsc::UnboundedSender<DownloadEvent>,
    control: &Arc<DownloadControl>,
    parts_dir: Option<std::path::PathBuf>,
) -> (bool, String) {
    use tokio::io::{AsyncBufReadExt, BufReader};

    command.stdin(std::process::Stdio::null());
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return (false, format!("无法启动安装器：{error}"));
        }
    };

    // 把安装器及其后续派生的下载进程放进 App 的 Job；这样点停止或退出应用都能整树结束。
    let job = platform::ProcessJob::new().map(Arc::new);
    if let Some(job) = &job {
        if job.assign(&child) {
            control.bind_job(job.clone());
        }
    }
    control.set_pid(child.id());
    if control.is_cancelled() {
        if let Some(job) = &job {
            job.terminate();
        } else if let Some(pid) = child.id() {
            platform::kill_process_tree(pid);
        }
    }

    // 安装器把人类可读的行写到 stderr（JSONL 在 stdout）。引擎组件准备等步骤没有
    // 字节进度事件，转发其中的下载说明，让弹窗至少显示当前在做什么。
    // 引擎下载只打印 "Downloading ... (N MB)" 这一句，没有字节事件；记下总大小，
    // 交给下面的轮询按 `.part` 文件大小补出真实进度。
    let engine_total: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
    let stderr_total = engine_total.clone();
    // 安装器失败时 JSONL 只给一句“command failed (exit 1)”，真正的原因（Python
    // traceback、打不开文件、磁盘不足）在 stderr 里。保留末尾若干行，失败时带给界面。
    let stderr_tail: Arc<Mutex<std::collections::VecDeque<String>>> =
        Arc::new(Mutex::new(std::collections::VecDeque::new()));
    let stderr_sink = stderr_tail.clone();
    let stderr_task = child.stderr.take().map(|stderr| {
        let tx = tx.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                for part in line.split('\r') {
                    let text = part.trim();
                    if text.is_empty() {
                        continue;
                    }
                    if let Ok(mut tail) = stderr_sink.lock() {
                        if tail.len() >= 200 {
                            tail.pop_front();
                        }
                        tail.push_back(text.to_owned());
                    }
                    if let Some(total) = engine_download_total(text) {
                        if let Ok(mut slot) = stderr_total.lock() {
                            *slot = Some(total);
                        }
                    }
                    let lower = text.to_ascii_lowercase();
                    // 准备模型（拆分 trunk、打包、取 MTP 张量）没有字节事件，但工具会打印
                    // 进度行；转发给弹窗，免得看起来像卡死而被中途取消。
                    let tensor_progress = text.chars().next().is_some_and(|c| c.is_ascii_digit())
                        && lower.ends_with("tensors");
                    if lower.starts_with("downloading ")
                        || lower.contains("modelscope")
                        || lower.contains("hugging face")
                        || lower.contains("engine component")
                        || lower.starts_with("preparing the trunk")
                        || lower.starts_with("wrote ")
                        || lower.starts_with("mtp draft layer:")
                        || tensor_progress
                        || lower.contains("traceback")
                    {
                        let _ = tx.send(DownloadEvent::Detail(text.to_owned()));
                    }
                }
            }
        })
    });

    // 引擎包由 `strata_control.updater` 下载到 `<components>\.updates\partial`；它把进度事件
    // 丢给了上层没用到的回调，所以这里按半截文件大小补进度。只取最近修改的 `.part`，
    // 避免把以前中断留下的其他半截文件算进来。
    let parts_task = parts_dir.map(|dir| {
        let tx = tx.clone();
        let total = engine_total.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(500));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // 只看本次安装开始后写过的半截文件：以前中断留下的 .part 不会冒充进度。
            let since = std::time::SystemTime::now();
            loop {
                tick.tick().await;
                let Some(total) = total.lock().ok().and_then(|slot| *slot) else {
                    continue;
                };
                let Some(done) = newest_part_bytes(&dir, since) else {
                    continue;
                };
                let done = done.min(total);
                let _ = tx.send(DownloadEvent::Progress {
                    // 保持步骤标题作为当前行，数值由 total 决定是否显示进度条。
                    label: String::new(),
                    done,
                    total,
                });
            }
        })
    });

    let mut ok = true;
    let mut message = String::new();

    if let Some(stdout) = child.stdout.take() {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            if value.get("ok").and_then(serde_json::Value::as_bool) == Some(false) {
                ok = false;
                message = value
                    .pointer("/error/message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("下载失败")
                    .to_owned();
                let _ = tx.send(DownloadEvent::Detail(message.clone()));
                continue;
            }
            match value.get("event").and_then(serde_json::Value::as_str) {
                Some("step") => {
                    let title = value
                        .get("title")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let label = match value.get("n").and_then(serde_json::Value::as_u64) {
                        Some(n) => format!("{n}. {title}"),
                        None => title,
                    };
                    let _ = tx.send(DownloadEvent::Step(label));
                }
                Some("progress") => {
                    // 两种进度事件：安装器用 label / done_bytes / total_bytes，
                    // 预测草稿与图片组件用 step / done / total。
                    let label = value
                        .get("label")
                        .or_else(|| value.get("step"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let number = |keys: [&str; 2]| {
                        keys.iter()
                            .find_map(|key| value.get(*key))
                            .and_then(|field| {
                                field
                                    .as_u64()
                                    .or_else(|| field.as_f64().map(|value| value.max(0.0) as u64))
                            })
                            .unwrap_or(0)
                    };
                    let _ = tx.send(DownloadEvent::Progress {
                        label,
                        done: number(["done_bytes", "done"]),
                        total: number(["total_bytes", "total"]),
                    });
                }
                Some("ok") => {
                    let text = value
                        .get("message")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default();
                    if text.to_ascii_lowercase().starts_with("vision encoder") {
                        let _ = tx.send(DownloadEvent::VisionEncoder);
                    }
                }
                Some("warning") => {
                    let text = value
                        .get("message")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    let _ = tx.send(DownloadEvent::Detail(text));
                }
                Some("error") => {
                    ok = false;
                    message = value
                        .get("message")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("下载失败")
                        .to_owned();
                    let _ = tx.send(DownloadEvent::Detail(message.clone()));
                }
                _ => {}
            }
        }
    }

    let success = child
        .wait()
        .await
        .map(|status| status.success())
        .unwrap_or(false);

    if let Some(mut task) = stderr_task {
        // 子进程已退出；再限时收尾 stderr，避免孙进程占着管道时一直卡住。
        if tokio::time::timeout(Duration::from_secs(2), &mut task)
            .await
            .is_err()
        {
            task.abort();
        }
    }
    if let Some(task) = parts_task {
        task.abort();
    }

    // 安装器已退出（正常或停止）；清掉句柄，Job 关闭时顺手收掉任何残留的派生下载进程。
    control.clear();

    if !success {
        ok = false;
        if message.is_empty() {
            message = "安装器未正常完成".to_owned();
        }
        if let Ok(tail) = stderr_tail.lock() {
            let detail = stderr_tail_text(&tail);
            if !detail.is_empty() && !message.contains(&detail) {
                message.push('\n');
                message.push_str(&detail);
                let _ = tx.send(DownloadEvent::Detail(detail));
            }
        }
    }
    (ok, message)
}

/// 安装器 stderr 末尾里对排查有用的一段：去掉逐张量进度，保留最后 12 行，
/// 过长时截断，避免弹窗被整段 traceback 撑满。
fn stderr_tail_text(tail: &std::collections::VecDeque<String>) -> String {
    let noise = |line: &str| {
        let lower = line.trim().to_ascii_lowercase();
        let tensor_progress = line
            .trim()
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
            && lower.ends_with("tensors");
        lower.starts_with("mtp draft layer:")
            || lower.starts_with("downloading ")
            || lower.ends_with(" done")
            || lower.starts_with("[ok]")
            || lower.starts_with("[!]")
            || tensor_progress
    };
    let lines: Vec<&str> = tail
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty() && !noise(line))
        .collect();
    let start = lines.len().saturating_sub(12);
    let mut text = lines[start..].join("\n");
    const LIMIT: usize = 1600;
    if text.chars().count() > LIMIT {
        let skip = text.chars().count() - LIMIT;
        text = text.chars().skip(skip).collect();
    }
    text
}

fn poll_due(last_poll: Option<Instant>, seconds: u64) -> bool {
    let period = Duration::from_secs(seconds) - Duration::from_millis(50);
    last_poll.is_none_or(|last| last.elapsed() >= period)
}

/// 引擎组件的下载行：`Downloading the engine for X 0.1.2 (237 MB)`；返回总字节数。
/// 引擎下载没有 jsonl 字节事件，只靠这一句拿到总大小。
fn engine_download_total(line: &str) -> Option<u64> {
    let rest = line.strip_prefix("Downloading ")?;
    let (_, size) = rest.rsplit_once(" (")?;
    let mb: u64 = size.strip_suffix(" MB)")?.trim().parse().ok()?;
    (mb > 0).then(|| mb.saturating_mul(1_000_000))
}

/// `<components>\.updates\partial` 里最近写入的半截文件大小；没有正在写的文件返回 None。
/// `since` 之前的文件视为以前中断留下的，不参与本次进度。
fn newest_part_bytes(dir: &std::path::Path, since: std::time::SystemTime) -> Option<u64> {
    let floor = since
        .checked_sub(Duration::from_secs(2))
        .unwrap_or(std::time::UNIX_EPOCH);
    let mut best: Option<(std::time::SystemTime, u64)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("part") {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 {
            continue;
        }
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if modified < floor {
            continue;
        }
        if best.is_none_or(|(when, _)| modified >= when) {
            best = Some((modified, meta.len()));
        }
    }
    best.map(|(_, len)| len)
}

fn format_bytes(bytes: u64) -> String {
    let gb = bytes as f64 / 1024.0 / 1024.0 / 1024.0;
    if gb >= 0.1 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

fn valid_extra_flag(flag: &str) -> bool {
    let Some(rest) = flag.strip_prefix("--") else {
        return false;
    };
    let mut chars = rest.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

fn summarize_json(value: &serde_json::Value) -> String {
    if let Some(message) = value
        .pointer("/summary")
        .and_then(serde_json::Value::as_str)
    {
        return message.to_owned();
    }
    if let Some(message) = value
        .pointer("/message")
        .and_then(serde_json::Value::as_str)
    {
        return message.to_owned();
    }
    if let Some(items) = value.get("changes").and_then(serde_json::Value::as_array) {
        return if items.is_empty() {
            "无变更".to_owned()
        } else {
            format!("{} 项变更", items.len())
        };
    }
    let text = value.to_string();
    if text.chars().count() > 160 {
        let mut out = text.chars().take(160).collect::<String>();
        out.push('…');
        out
    } else {
        text
    }
}

fn level_label(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Info => "INFO",
        LogLevel::Warn => "WARN",
        LogLevel::Ok => "OK",
        LogLevel::Error => "ERR",
        LogLevel::Ready => "READY",
        LogLevel::Command => "$",
    }
}

fn clock_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let local = secs % 86_400;
    // UTC+8 display offset for the demo console; real adapter logs carry their own timestamps.
    let local = (local + 8 * 3600) % 86_400;
    format!(
        "{:02}:{:02}:{:02}",
        local / 3600,
        (local % 3600) / 60,
        local % 60
    )
}

#[cfg(debug_assertions)]
fn dev_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

#[cfg(not(debug_assertions))]
fn dev_env(_key: &str) -> Option<String> {
    None
}

fn summarize_update(value: &serde_json::Value) -> (String, bool) {
    let mut parts = Vec::new();
    let mut update = false;

    if let Some(control) = value.get("control") {
        let installed = control
            .get("installed")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("—");
        let offered = control
            .get("offered")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("—");
        if installed != offered {
            update = true;
            parts.push(format!("Runtime {installed} → {offered}"));
        }
    }

    if let Some(engine) = value.get("engine") {
        let installed = engine
            .pointer("/installed/version")
            .and_then(serde_json::Value::as_str);
        let offered = engine
            .pointer("/offered/version")
            .and_then(serde_json::Value::as_str);
        if let (Some(installed), Some(offered)) = (installed, offered) {
            if installed != offered {
                update = true;
                parts.push(format!("引擎 {installed} → {offered}"));
            }
        }
    }

    if let Some(shapes) = value
        .get("shape_engines")
        .and_then(serde_json::Value::as_array)
    {
        for shape in shapes {
            let installed = shape
                .get("installed")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("—");
            let offered = shape
                .get("offered")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("—");
            if installed != offered {
                update = true;
                let name = shape
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("shape");
                parts.push(format!("{name} {installed} → {offered}"));
            }
        }
    }

    if parts.is_empty() {
        ("已是最新".to_owned(), false)
    } else {
        (parts.join(" · "), update)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshing_models_keeps_saved_image_settings() {
        let mut profile = service::blank_profile(1);
        profile.source_config = Some("run.json".to_owned());
        profile.images = false;
        profile.vision_gpu = false;
        let model = DiscoveredModel {
            id: "qwen4-35b-a3b-ud-q4_k_xl".to_owned(),
            name: "qwen4-35b-a3b-ud-q4_k_xl".to_owned(),
            source_config: "run.json".to_owned(),
            context_tokens: Some(524_288),
            aliases: "qwen4-35b".to_owned(),
            drafting: Drafting::DFlash,
            images: true,
            vision_gpu: true,
            model_id: "qwen4-35b-a3b-ud-q4_k_xl".to_owned(),
            engine_component: "strata-q4-lite".to_owned(),
            custom: false,
            base_family: String::new(),
            base_model: String::new(),
            custom_bytes: None,
        };

        refresh_discovered_metadata(&mut profile, &model);

        // 图片开关与设备是用户设置，模型刷新不能把它们改回安装记录的默认值。
        assert!(!profile.images);
        assert!(!profile.vision_gpu);
        assert_eq!(profile.quant, "UD-Q4_K_XL");
        assert_eq!(profile.engine_component, "strata-q4-lite");
    }

    #[test]
    fn disk_write_keeps_saved_value_for_unsaved_draft() {
        let mut saved = service::blank_profile(1);
        saved.context = 512;

        let mut draft = saved.clone();
        draft.context = 128;
        draft.dirty = true;

        let mut fresh = service::blank_profile(2);
        fresh.context = 64;

        let mut unsaved_new = service::blank_profile(3);
        unsaved_new.dirty = true;

        let disk = profiles_for_disk(&[draft, fresh.clone(), unsaved_new], &[saved]);

        // 编辑中的草稿写盘时回退到上次保存值；从未保存的新配置不进 profiles.json。
        assert_eq!(disk.len(), 2);
        assert_eq!(disk[0].id, 1);
        assert_eq!(disk[0].context, 512);
        assert!(!disk[0].dirty);
        assert_eq!(disk[1].id, 2);
        assert_eq!(disk[1].context, 64);
    }

    #[test]
    fn parses_engine_download_total() {
        assert_eq!(
            engine_download_total("Downloading the engine for Qwen4-35B-A3B 0.1.9 (237 MB)"),
            Some(237_000_000)
        );
        assert_eq!(
            engine_download_total("Downloading from ModelScope (https://example.invalid)"),
            None
        );
        assert_eq!(
            engine_download_total("Downloading the ready-made Strata engine ..."),
            None
        );
    }

    #[test]
    fn newest_part_bytes_ignores_other_files() {
        let dir = std::env::temp_dir().join(format!("strata-parts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let since = std::time::SystemTime::now();
        std::fs::write(dir.join("engine.part"), b"12345").unwrap();
        std::fs::write(dir.join("engine.archive"), b"ignored").unwrap();

        assert_eq!(newest_part_bytes(&dir, since), Some(5));
        // 本次安装开始之前留下的半截文件不算进度。
        let later = since + Duration::from_secs(10);
        assert_eq!(newest_part_bytes(&dir, later), None);
        assert_eq!(newest_part_bytes(&dir.join("missing"), since), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stderr_tail_keeps_the_error_and_drops_progress() {
        let mut tail = std::collections::VecDeque::new();
        for line in [
            "  [ok] engine ready",
            "  MTP draft layer:   0.02 / 1.72 GB (1%)",
            "64 tensors",
            "  > python.exe tools/qwen4_split_gguf.py --gguf model.gguf",
            "Traceback (most recent call last):",
            "OSError: [Errno 28] No space left on device",
        ] {
            tail.push_back(line.to_owned());
        }
        let text = stderr_tail_text(&tail);
        assert!(text.contains("Traceback"));
        assert!(text.contains("No space left on device"));
        assert!(text.contains("qwen4_split_gguf.py"));
        // 进度行不该占据失败说明。
        assert!(!text.contains("MTP draft layer"));
        assert!(!text.contains("64 tensors"));
        assert!(!text.contains("[ok]"));
    }

    fn bound(id: u64, scope: Scope, port: &str) -> Profile {
        let mut profile = service::blank_profile(id);
        profile.name = format!("p{id}");
        profile.model = "M".to_owned();
        profile.scope = scope;
        profile.port = port.to_owned();
        profile.source_config = Some(format!("run-{id}.json"));
        profile.cli_profile = format!("cli-{id}");
        profile.drafting = Drafting::Off;
        profile.missing = false;
        profile
    }

    /// 只组装状态的测试实例：不起托盘、不读写真实配置；带一个不会被执行的假 CLI。
    fn test_app(profiles: Vec<Profile>) -> App {
        let mut app = App::assemble(
            Settings::defaults(),
            profiles,
            Page::Models,
            Locale::Zh,
            None,
            false,
            true,
            false,
        );
        app.cli = Some(Cli {
            root: PathBuf::from("."),
            program: PathBuf::from("strata-test-missing.exe"),
            script: None,
            launcher: PathBuf::from("strata-test-missing.exe"),
            version: "strata 0.0.0".to_owned(),
        });
        app.cli_state = CliState::Ready;
        app
    }

    fn running(app: &mut App, index: usize) {
        app.phase = ServicePhase::Ready;
        app.service_profile = Some(app.profiles[index].id);
        app.active_profile = Some(app.profiles[index].clone());
        app.service_owner = "0".repeat(32);
        app.service_instance = "1".repeat(32);
    }

    fn model(id: &str, source: &str) -> DiscoveredModel {
        DiscoveredModel {
            id: id.to_owned(),
            name: id.to_owned(),
            source_config: source.to_owned(),
            context_tokens: None,
            aliases: String::new(),
            drafting: Drafting::Off,
            images: false,
            vision_gpu: true,
            model_id: id.to_owned(),
            engine_component: String::new(),
            custom: false,
            base_family: String::new(),
            base_model: String::new(),
            custom_bytes: None,
        }
    }

    #[test]
    fn confirming_lan_profile_while_another_runs_switches_to_it() {
        let mut lan = bound(2, Scope::Lan, "8082");
        lan.api_key = "secret".to_owned();
        let mut app = test_app(vec![bound(1, Scope::Local, "8081"), lan]);
        running(&mut app, 0);

        let _ = app.update(Message::StartConfirmed(2));

        // 先暂停当前实例，再启动所确认的局域网配置；而不是重启原来的配置。
        assert_eq!(app.phase, ServicePhase::Stopping);
        assert_eq!(app.pending_start, Some(2));
    }

    #[test]
    fn restart_keeps_the_running_snapshot_instead_of_unsaved_edits() {
        let mut app = test_app(vec![bound(1, Scope::Local, "8081")]);
        running(&mut app, 0);
        app.profiles[0].port = "9999".to_owned();
        app.profiles[0].scope = Scope::Lan;
        app.profiles[0].dirty = true;

        let _ = app.update(Message::RestartService);

        assert_eq!(app.phase, ServicePhase::Starting);
        let snapshot = app.runtime_profile().expect("snapshot");
        assert_eq!(snapshot.port, "8081");
        assert_eq!(snapshot.scope, Scope::Local);
        assert_eq!(app.gateway_endpoint(), Some(("127.0.0.1".to_owned(), 8081)));
    }

    #[test]
    fn unknown_state_blocks_a_second_instance_but_allows_retrying_stop() {
        let mut app = test_app(vec![
            bound(1, Scope::Local, "8081"),
            bound(2, Scope::Local, "8082"),
        ]);
        running(&mut app, 0);
        app.phase = ServicePhase::Unknown;
        app.selected = 1;

        let _ = app.update(Message::ToggleSelected);
        assert_eq!(app.phase, ServicePhase::Unknown);
        let _ = app.start_now(1);
        assert_eq!(app.phase, ServicePhase::Unknown);
        assert!(!ServicePhase::Unknown.can_start());

        let _ = app.update(Message::ServiceAction);
        assert_eq!(app.phase, ServicePhase::Stopping);
    }

    #[test]
    fn lan_start_without_token_is_blocked() {
        let mut app = test_app(vec![
            bound(1, Scope::Local, "8081"),
            bound(2, Scope::Lan, "8082"),
        ]);
        app.page = Page::Overview;

        let _ = app.begin_start(1);

        assert!(app.dialog.is_none());
        assert_eq!(app.phase, ServicePhase::Stopped);
        assert_eq!(app.page, Page::Models);
        assert_eq!(app.selected, 1);
    }

    #[test]
    fn new_profile_rewrites_copied_key_under_a_unique_name() {
        let mut source = bound(1, Scope::Local, "8081");
        source.api_key = "secret".to_owned();
        let mut squatter = bound(2, Scope::Local, "8082");
        squatter.cli_profile = "profile-3".to_owned();
        let mut app = test_app(vec![source, squatter]);

        let _ = app.update(Message::NewProfile);

        let created = app.profiles.last().expect("new profile");
        assert_eq!(created.id, 3);
        assert!(
            created.key_dirty,
            "copied key must be written to Credential Manager"
        );
        assert_ne!(created.cli_profile, "profile-3");
        assert_eq!(crate::model::default_port(u64::MAX), "65535");
    }

    #[test]
    fn removed_profiles_are_not_recreated_on_model_refresh() {
        let mut app = test_app(vec![bound(1, Scope::Local, "8081")]);
        app.profiles[0].source_config = Some("a.json".to_owned());
        dismiss_source(&mut app.settings.dismissed_sources, &app.profiles, "B.JSON");
        // 仍有配置引用的来源不记为已删除。
        dismiss_source(&mut app.settings.dismissed_sources, &app.profiles, "a.json");
        assert_eq!(
            app.settings.dismissed_sources,
            vec![service::source_key("b.json")]
        );

        app.apply_models(vec![model("a", "a.json"), model("b", "b.json")]);
        assert_eq!(app.profiles.len(), 1);

        // 模型卸载后遗忘；重新安装会再次生成配置。
        app.apply_models(vec![model("a", "a.json")]);
        assert!(app.settings.dismissed_sources.is_empty());
        app.apply_models(vec![model("a", "a.json"), model("b", "b.json")]);
        assert_eq!(app.profiles.len(), 2);
    }

    #[test]
    fn removing_a_profile_keeps_the_running_profile_by_id() {
        let mut app = test_app(vec![
            bound(1, Scope::Local, "8081"),
            bound(2, Scope::Local, "8082"),
            bound(3, Scope::Local, "8083"),
        ]);
        running(&mut app, 2);
        app.profiles.remove(0);
        assert_eq!(app.running_profile().map(|profile| profile.id), Some(3));
        assert!(app.is_running_index(1));
        assert!(!app.is_running_index(0));
    }

    #[test]
    fn reserved_flags_are_shared_and_case_insensitive() {
        assert!(service::is_reserved_arg("--vision"));
        assert!(service::is_reserved_arg("--PORT"));
        assert!(!service::is_reserved_arg("--temp"));
        assert!(stopped_state("not_running"));
        assert!(!stopped_state("ready"));
    }
}
