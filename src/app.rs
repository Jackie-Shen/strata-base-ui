//! 应用状态机与消息调度。UI 只发意图、读取快照。

use std::collections::HashSet;
use std::time::{Duration, Instant};

use iced::{Task, window};

use crate::cli::{self, Cli, RunOptions};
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
    ConfirmLan { profile: usize },
    RemoveArg { index: usize },
    RemoveProfile,
    RemoveEngine { engine: String },
    History,
    UpdatePlan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathTarget {
    ModelDir,
    EngineDir,
    SetupModel,
    SetupEngine,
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
    /// 仅用于右上角任务卡片的进度条动画，不推进业务时钟。
    TaskPulse,
    DownloadsPolled(Result<serde_json::Value, String>),

    CliReady(Option<Cli>),
    ModelsLoaded(Result<Vec<DiscoveredModel>, String>),
    CatalogLoaded(Result<Vec<CatalogFamily>, String>),
    EnginesLoaded(Result<Vec<EngineFamily>, String>),
    ProfileSynced(Result<(), String>),
    ServiceAction,
    ToggleSelected,
    StartConfirmed(usize),
    RestartService,
    UnloadModel,
    Unloaded(Result<(), String>),
    ServiceStarted {
        profile: usize,
        result: Result<RuntimeInfo, String>,
    },
    ServiceStopped(Result<RuntimeInfo, String>),
    ServiceStatus(Result<RuntimeInfo, String>),
    ServiceSettled(ServicePhase),
    TelemetryLoaded(Result<Telemetry, String>),
    CopyBaseUrl,
    ToggleKeyVisibility,

    OpenDialog(Dialog),
    CloseDialog,

    SelectProfile(usize),
    NewProfile,
    SaveProfile,
    RequestRemoveProfile,
    ConfirmRemoveProfile,
    EditorName(String),
    EditorModel(ModelChoice),
    EditorQuant(ModelChoice),
    EditorContext(u32),
    EditorParallel(String),
    EditorAliases(String),
    EditorDrafting(Drafting),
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
    RestoreEngineDir,
    CheckSpace,
    RefreshEngines,
    CheckUpdates,
    InstallUpdate,
    UpdateChecked(Result<serde_json::Value, String>),
    VerifyEngine(String),
    OperationDone(String, Result<serde_json::Value, String>),
    UseEngine(String, bool),
    RollbackEngine(String),
    DeleteEngine(String),
    RequestRemoveEngine(String),
    ConfirmRemoveEngine,

    Proxy(String),
    UpdateSource(String),
    ToggleTray(bool),
    TrayStarted(bool),
    ToggleAutostart(bool),
    SetCloseToTray(bool),
    SetAutoUpdate(bool),
    SetAutoDeleteOld(bool),
    RestoreDefaults,
    HistoryAction(String),
    OpenReleases,

    SetupModelDir(String),
    SetupEngineDir(String),
    RestoreSetupModelDir,
    RestoreSetupEngineDir,
    SaveSetup,
    SkipSetup,

    ClearLogs,
    CopyLogs,
    CopyText(String),
    WindowClose(window::Id),
    WindowResized(iced::Size),
    RequestQuit,
    QuitAfterStop,
    TrayAction(tray::Action),
    ExternalProbed(Option<(String, String)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Running,
    Done,
    Failed,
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
    pub state: TaskState,
    pub started: u64,
    pub ended: Option<u64>,
    pub progress: Option<TaskProgress>,
}

pub struct App {
    pub page: Page,
    pub locale: Locale,
    pub scenario: Scenario,
    pub phase: ServicePhase,
    pub service_profile: Option<usize>,
    pub uptime_secs: u64,
    pub profiles: Vec<Profile>,
    pub selected: usize,
    pub metrics: Metrics,
    pub engines: Vec<EngineFamily>,
    pub settings: Settings,
    pub setup: Setup,
    pub logs: Vec<LogLine>,
    pub dialog: Option<Dialog>,
    pub toast: Option<(String, u64)>,
    pub tick: u64,
    pub pending_start: Option<usize>,
    pub state_dirty: bool,
    pub settings_dirty: bool,
    pub show_key: bool,
    pub last_update_info: Option<serde_json::Value>,
    pub engine_update: Option<String>,

    pub cli: Option<Cli>,
    pub cli_state: CliState,
    pub cli_version: String,
    pub available_models: Vec<DiscoveredModel>,
    /// Strata 的完整模型目录（家庭 + 量化），模型/量化下拉框的数据源。
    pub catalog: Vec<CatalogFamily>,
    pub service_api_url: Option<String>,
    pub service_api_key: String,
    pub external_model: String,
    pub service_instance: String,
    pub service_owner: String,
    pub service_child_pid: Option<u32>,
    pub engine_version: String,
    pub telemetry_in_flight: bool,
    pub telemetry_failures: u32,
    pub external_probe_in_flight: bool,
    pub last_external_probe: Instant,
    pub tray_active: bool,
    pub last_update_check: Option<String>,
    pub engine_busy: bool,
    pub auto_check: bool,
    /// 更新安装到程序目录后，成功后把引擎目录切过去。
    pub pending_portable_engine: Option<String>,
    /// 右上角任务通知（运行中/完成/失败）。
    pub tasks: Vec<TaskNotice>,
    /// 进度条动画相位，由 TaskPulse 推进。
    pub pulse: u16,
    task_seq: u64,
    start_task: Option<u64>,
    stop_task: Option<u64>,
    unload_task: Option<u64>,
    engine_task: Option<u64>,
    downloads_in_flight: bool,
}

impl App {
    pub fn new() -> (Self, Task<Message>) {
        let mut settings = storage::load_settings().unwrap_or_default();
        settings.autostart = platform::autostart_enabled();
        if settings.engine_dir.ends_with("StrataBaseUI\\components") {
            if let Ok(local) = std::env::var("LOCALAPPDATA") {
                let upstream = format!("{local}\\Strata\\components");
                if std::path::Path::new(&upstream).is_dir() {
                    settings.engine_dir = upstream;
                }
            }
        }
        let setup = Setup::from_settings(&settings);
        let mut profiles = storage::load_profiles().unwrap_or_else(default_profiles);
        for profile in &mut profiles {
            if let Some(source) = profile.source_config.as_deref() {
                profile.missing = !std::path::Path::new(source).is_file();
            } else if let Some(local) = profile.local_path.as_deref() {
                profile.missing = !std::path::Path::new(local).is_file();
            }
        }

        let page = match dev_env("STRATA_PAGE").as_deref() {
            Some("models") => Page::Models,
            Some("engines") => Page::Engines,
            Some("settings") => Page::Settings,
            Some("logs") => Page::Logs,
            Some("setup") => Page::Setup,
            Some("overview") => Page::Overview,
            _ if settings.setup_done => Page::Overview,
            _ => Page::Setup,
        };
        let locale = if dev_env("STRATA_LANG").as_deref() == Some("en") {
            Locale::En
        } else {
            settings.locale
        };
        let dialog = match dev_env("STRATA_DIALOG").as_deref() {
            Some("connect") => Some(Dialog::Connect),
            Some("lan") => Some(Dialog::ConfirmLan { profile: 0 }),
            Some("remove-profile") => Some(Dialog::RemoveProfile),
            Some("remove-arg") => Some(Dialog::RemoveArg { index: 0 }),
            Some("history") => Some(Dialog::History),
            Some("update-plan") => Some(Dialog::UpdatePlan),
            _ => None,
        };

        let tray_active = if settings.tray { tray::start() } else { false };
        if settings.tray && !tray_active {
            // 托盘没有真正创建时不要保留“关闭到托盘”，否则窗口会无处唤回。
            settings.tray = false;
        }
        let selected = 0;

        let mut app = Self {
            page,
            locale,
            scenario: Scenario::Stopped,
            phase: ServicePhase::Stopped,
            service_profile: None,
            uptime_secs: 0,
            profiles,
            selected,
            metrics: Metrics::blank(),
            engines: Vec::new(),
            setup,
            settings,
            logs: Vec::new(),
            dialog,
            toast: None,
            tick: 0,
            pending_start: None,
            state_dirty: false,
            settings_dirty: false,
            show_key: false,
            last_update_info: None,
            engine_update: None,
            cli: None,
            cli_state: CliState::Checking,
            cli_version: String::new(),
            available_models: Vec::new(),
            catalog: Vec::new(),
            service_api_url: None,
            service_api_key: String::new(),
            external_model: String::new(),
            service_instance: String::new(),
            service_owner: String::new(),
            service_child_pid: None,
            engine_version: String::new(),
            telemetry_in_flight: false,
            telemetry_failures: 0,
            external_probe_in_flight: false,
            last_external_probe: Instant::now(),
            tray_active,
            last_update_check: None,
            engine_busy: false,
            auto_check: false,
            pending_portable_engine: None,
            tasks: Vec::new(),
            pulse: 0,
            task_seq: 0,
            start_task: None,
            stop_task: None,
            unload_task: None,
            engine_task: None,
            downloads_in_flight: false,
        };

        let local = hardware::sample();
        app.metrics.ram_used = local.ram_used_gb;
        app.metrics.ram_total = local.ram_total_gb;
        app.metrics.vram_total = local.vram_total_gb;
        app.metrics.gpu = local.gpu;

        // 截图/联调辅助：STRATA_TASK=running|all 预置右上角任务卡片。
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
                let running = app.begin_task(title, "iq3_s · Qwen3.8-Flash-Next".to_owned());
                app.finish_task(Some(running), true, "iq3_s · Qwen3.8-Flash-Next".to_owned());
                let title = app.lang().task_download_runtime();
                app.begin_task(title, "Strata runtime v0.2.30".to_owned());
                let title = app.lang().task_unload();
                let failed = app.begin_task(title, "qwen4-35b-a3b-ud-q4_k_xl".to_owned());
                app.finish_task(Some(failed), false, "VRAM busy".to_owned());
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
        if !app.settings.setup_done {
            app.log(LogLevel::Info, "首次启动 · 等待选择模型与引擎目录");
        }

        let probe_root = app.settings.portable_root();
        let probe = Task::perform(
            async move {
                match cli::discover(probe_root.as_deref()) {
                    Some(candidate) => Cli::probe(candidate).await,
                    None => None,
                }
            },
            Message::CliReady,
        );
        (app, probe)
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
        self.toast = Some((text.into(), self.tick));
    }

    /// 开始一个右上角任务卡片，返回任务 id。
    pub fn begin_task(&mut self, title: impl Into<String>, detail: impl Into<String>) -> u64 {
        self.task_seq = self.task_seq.wrapping_add(1);
        let id = self.task_seq;
        self.tasks.push(TaskNotice {
            id,
            title: title.into(),
            detail: detail.into(),
            state: TaskState::Running,
            started: self.tick,
            ended: None,
            progress: None,
        });
        // 同时最多保留 4 条；优先挤掉已经结束的旧任务。
        while self.tasks.len() > 4 {
            match self
                .tasks
                .iter()
                .position(|task| task.state != TaskState::Running)
            {
                Some(index) => {
                    self.tasks.remove(index);
                }
                None => break,
            }
        }
        id
    }

    /// 结束任务卡片；id 为空或任务已被清理时安全忽略。
    pub fn finish_task(&mut self, id: Option<u64>, ok: bool, detail: impl Into<String>) {
        let Some(id) = id else {
            return;
        };
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) {
            task.state = if ok {
                TaskState::Done
            } else {
                TaskState::Failed
            };
            task.detail = detail.into();
            task.ended = Some(self.tick);
        }
    }

    pub fn tasks_active(&self) -> bool {
        self.tasks
            .iter()
            .any(|task| task.state == TaskState::Running)
    }

    /// 把 `strata downloads list` 的活动条目挂到下载类任务卡片上。
    fn apply_download_progress(&mut self, value: &serde_json::Value) {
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
            let start = self.lang().task_start();
            let runtime = self.lang().task_download_runtime();
            if let Some(task) = self.tasks.iter_mut().rev().find(|task| {
                task.state == TaskState::Running && (task.title == start || task.title == runtime)
            }) {
                task.progress = None;
            }
            return;
        };

        let progress = TaskProgress {
            percent: item
                .get("percent")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0) as f32,
            done_bytes: item
                .get("done_bytes")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            total_bytes: item
                .get("total_bytes")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            speed_bps: item
                .get("speed_bps")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            eta_s: item.get("eta_s").and_then(serde_json::Value::as_u64),
            verifying: item.get("phase").and_then(serde_json::Value::as_str) == Some("verifying")
                || state(item) == "verifying",
        };

        let start = self.lang().task_start();
        let runtime = self.lang().task_download_runtime();
        if let Some(task) = self.tasks.iter_mut().rev().find(|task| {
            task.state == TaskState::Running && (task.title == start || task.title == runtime)
        }) {
            task.progress = Some(progress);
        }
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
        self.service_profile.and_then(|i| self.profiles.get(i))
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
        profile.api_key = model.api_key.clone();
        profile.key_dirty = true;
        profile.drafting = model.drafting;
        profile.missing = false;
        profile.engine_component = model.engine_component.clone();
        if need_profile_id {
            profile.cli_profile = unique;
        }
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
        } else {
            let profile = self.selected_profile_mut();
            profile.model = family.title.clone();
            profile.quant = size.label.clone();
            profile.model_id = size.id.clone();
            profile.source_config = None;
            profile.local_path = None;
            profile.missing = false;
            profile.aliases.clear();
        }
    }

    pub fn client_base_url(&self) -> Option<String> {
        if !matches!(
            self.phase,
            ServicePhase::Ready | ServicePhase::Unready | ServicePhase::External
        ) {
            return None;
        }
        if let Some(url) = &self.service_api_url {
            let base = url.trim_end_matches('/');
            let base = base.strip_suffix("/v1").unwrap_or(base);
            return Some(format!("{base}/v1"));
        }
        self.running_profile().map(|profile| profile.client_url())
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
        storage::save_profiles(&mut self.profiles);
        self.refresh_engine_usage();
        self.state_dirty = false;
        self.settings_dirty = false;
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
            install_dir: Some(self.settings.install_root().to_string_lossy().to_string()),
            data_root: self
                .settings
                .portable_root()
                .map(|root| root.to_string_lossy().to_string()),
            proxy: Some(self.settings.proxy.clone()),
            api_key: None,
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
    }

    fn apply_models(&mut self, models: Vec<DiscoveredModel>) {
        let model_dir_exists = std::path::Path::new(&self.settings.model_dir).is_dir();
        if !self.settings.setup_done || !model_dir_exists {
            if let Some(root) = models.iter().find_map(|model| model.model_root.clone()) {
                if std::path::Path::new(&root).is_dir() {
                    self.settings.model_dir = root;
                    self.settings_dirty = true;
                }
            }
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
            if let Some(model) = models
                .iter()
                .find(|model| service::same_source(&model.source_config, source))
            {
                profile.model = service::model_display_name(&model.name);
                profile.quant = service::quant_for_name(&model.name);
                profile.model_id = if model.model_id.is_empty() {
                    model.id.clone()
                } else {
                    model.model_id.clone()
                };
                profile.engine_component = model.engine_component.clone();
            }
        }
        self.available_models = models.clone();
        self.refresh_engine_usage();
        if models.is_empty() {
            if self.profiles.is_empty() {
                self.profiles.push(service::blank_profile(1));
            }
            return;
        }

        // 迁移/换目录后，旧 source_config 会和新路径指向同一个模型，导致每次启动都追加一份。
        // 按 model_id 去重，并把旧路径修正到当前模型目录。
        {
            let current_keys: HashSet<String> = models
                .iter()
                .map(|model| service::source_key(&model.source_config))
                .collect();
            let mut seen = HashSet::new();
            let mut deduped = Vec::new();
            let mut renumber = Vec::new();
            for mut profile in self.profiles.drain(..) {
                if profile.source_config.is_some() && !profile.model_id.trim().is_empty() {
                    let key = profile.model_id.to_ascii_lowercase();
                    if !seen.insert(key) {
                        continue;
                    }
                }
                if profile.source_config.is_some() && !profile.model_id.trim().is_empty() {
                    if let Some(model) = models.iter().find(|model| {
                        !model.model_id.is_empty()
                            && model.model_id.eq_ignore_ascii_case(&profile.model_id)
                    }) {
                        let is_current =
                            current_keys.contains(&service::source_key(&model.source_config));
                        if is_current {
                            profile.source_config = Some(model.source_config.clone());
                            profile.missing = !std::path::Path::new(&model.source_config).is_file();
                        }
                    }
                }
                // 自动追加时留下的 `-<id>` 后缀在去重后没有意义，恢复干净名称。
                let suffix = format!("-{}", profile.id);
                if let Some(stripped) = profile.name.strip_suffix(&suffix) {
                    if !stripped.is_empty() {
                        profile.name = stripped.to_owned();
                        renumber.push(deduped.len());
                    }
                }
                deduped.push(profile);
            }

            // 自动追加时端口也按 id 顺延；去重后重新从 8080 分配，避免留下 8083/8084。
            let mut used: HashSet<u16> = deduped
                .iter()
                .enumerate()
                .filter(|(index, _)| !renumber.contains(index))
                .filter_map(|(_, profile)| profile.port.trim().parse::<u16>().ok())
                .collect();
            let mut next = 8080u16;
            for index in renumber {
                while used.contains(&next) {
                    next += 1;
                }
                deduped[index].port = next.to_string();
                used.insert(next);
            }
            self.profiles = deduped;
        }

        let existing: HashSet<String> = self
            .profiles
            .iter()
            .filter_map(|profile| profile.source_config.as_deref())
            .map(service::source_key)
            .collect();
        let has_real = self
            .profiles
            .iter()
            .any(|profile| profile.source_config.is_some() || profile.local_path.is_some());

        if !has_real {
            self.profiles = service::profiles_from_models(&models);
        } else {
            let next_id = self
                .profiles
                .iter()
                .map(|profile| profile.id)
                .max()
                .unwrap_or(0);
            let mut added = 0u64;
            for profile in service::profiles_from_models(&models) {
                let source = profile.source_config.clone().unwrap_or_default();
                if source.is_empty() || existing.contains(&service::source_key(&source)) {
                    continue;
                }
                added += 1;
                let mut profile = profile;
                profile.id = next_id + added;
                profile.name = format!("{}-{}", profile.name, profile.id);
                profile.cli_profile = profile_id_for(&profile.name);
                profile.port = (8080 + profile.id as u16).to_string();
                self.profiles.push(profile);
            }
        }

        if self.selected >= self.profiles.len() {
            self.selected = 0;
        }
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
        let profile = self.profiles.get(index);
        let scope = profile.map(|p| p.scope).unwrap_or(Scope::Local);
        let token_missing = profile.map(|p| p.api_key.trim().is_empty()).unwrap_or(true);
        if scope == Scope::Lan && token_missing {
            self.toast("局域网访问需要配置 API Token");
            return Task::none();
        }
        if scope == Scope::Lan {
            self.dialog = Some(Dialog::ConfirmLan { profile: index });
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
        let Some(cli) = self.cli.clone() else {
            self.toast("未找到 Strata 运行时，请先安装或设置 STRATA_CLI");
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
        if profile.scope == Scope::Lan && profile.api_key.trim().is_empty() {
            self.toast("局域网访问需要配置 API Token");
            return Task::none();
        }
        if profile.source_config.is_none() || profile.cli_profile.trim().is_empty() {
            self.toast("此配置尚未绑定模型运行配置");
            self.page = Page::Models;
            return Task::none();
        }
        if profile.missing {
            self.toast("模型运行配置文件缺失，请先重新定位");
            self.page = Page::Models;
            return Task::none();
        }

        let title = self.lang().task_start();
        let detail = format!("{} · {}", profile.name, profile.model);
        let id = self.begin_task(title, detail);
        self.start_task = Some(id);

        self.dialog = None;
        self.service_profile = Some(index);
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
        Task::perform(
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
                profile: index,
                result,
            },
        )
    }

    fn stop_now(&mut self, pending: Option<usize>) -> Task<Message> {
        if matches!(
            self.phase,
            ServicePhase::Stopped | ServicePhase::NotConfigured
        ) {
            return Task::none();
        }
        if self.demo_mode() {
            let detail = self
                .running_profile()
                .map(|profile| profile.name.clone())
                .unwrap_or_default();
            let title = self.lang().task_stop();
            self.stop_task = Some(self.begin_task(title, detail));
            self.phase = ServicePhase::Stopping;
            self.log(LogLevel::Info, "stop requested · demo mode");
            self.toast(self.lang().toast_stopped());
            self.pending_start = pending;
            return self.service_task(ServicePhase::Stopped, 600);
        }
        let Some(cli) = self.cli.clone() else {
            return Task::none();
        };
        let Some(profile) = self.running_profile().cloned() else {
            self.phase = ServicePhase::Stopped;
            return Task::none();
        };
        let title = self.lang().task_stop();
        self.stop_task = Some(self.begin_task(title, profile.name.clone()));
        self.pending_start = pending;
        self.phase = ServicePhase::Stopping;
        self.log(
            LogLevel::Info,
            format!("stop requested · {}", profile.cli_profile),
        );
        self.toast(self.lang().toast_stopped());
        self.service_api_url = None;
        let options = self.run_options();
        let owner = self.service_owner.clone();
        let instance = self.service_instance.clone();
        Task::perform(
            async move {
                let value = cli
                    .runtime_stop(
                        &profile.cli_profile,
                        (!owner.is_empty()).then_some(owner.as_str()),
                        (!instance.is_empty()).then_some(instance.as_str()),
                        &options,
                    )
                    .await
                    .map_err(|error| error.message)?;
                let info = service::parse_runtime(&value);
                if value.get("ok").and_then(serde_json::Value::as_bool) == Some(false)
                    && info.state != "stopped"
                {
                    return Err(info.error.unwrap_or_else(|| "停止失败".to_owned()));
                }
                Ok(info)
            },
            Message::ServiceStopped,
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(page) => {
                self.page = page;
                Task::none()
            }
            Message::SetScenario(scenario) => {
                self.scenario = scenario;
                self.phase = scenario.phase();
                self.service_profile = Some(self.selected);
                if scenario == Scenario::Ready {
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
            Message::TaskPulse => {
                self.pulse = self.pulse.wrapping_add(1);
                Task::none()
            }
            Message::DownloadsPolled(result) => {
                self.downloads_in_flight = false;
                if let Ok(value) = result {
                    self.apply_download_progress(&value);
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
                    if self.settings.auto_update {
                        self.log(LogLevel::Info, "auto update check enabled");
                        self.auto_check = true;
                        if let Some(cli) = self.cli.clone() {
                            let options = self.long_options();
                            tasks.push(Task::perform(
                                async move {
                                    cli.update_check(&options)
                                        .await
                                        .map_err(|error| error.message)
                                },
                                Message::UpdateChecked,
                            ));
                        }
                    }
                    Task::batch(tasks)
                }
                None => {
                    self.cli_state = CliState::Missing;
                    self.log(
                        LogLevel::Warn,
                        "Runtime not found · 可设置 STRATA_CLI 指向 strata.exe 或 strata.cmd",
                    );
                    self.toast("未找到受信 Strata CLI");
                    Task::none()
                }
            },
            Message::ModelsLoaded(result) => {
                match result {
                    Ok(models) => {
                        let count = models.len();
                        self.apply_models(models);
                        if !self.catalog.is_empty() {
                            let catalog = self.catalog.clone();
                            self.apply_catalog(catalog);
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
                if dev_env("STRATA_AUTOSAVE").is_some() && self.cli.is_some() {
                    return self.update(Message::SaveProfile);
                }
                Task::none()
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
                Task::none()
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
                Task::none()
            }

            Message::ServiceAction => match self.phase {
                ServicePhase::NotConfigured => {
                    self.page = Page::Models;
                    Task::none()
                }
                ServicePhase::Ready | ServicePhase::Unready => self.stop_now(None),
                ServicePhase::Stopped | ServicePhase::Unknown => {
                    let index = self.service_profile.unwrap_or(self.selected);
                    self.begin_start(index.min(self.profiles.len().saturating_sub(1)))
                }
                _ => Task::none(),
            },
            Message::ToggleSelected => {
                if self.phase.is_ready() && self.service_profile == Some(self.selected) {
                    return self.stop_now(None);
                }
                if matches!(
                    self.phase,
                    ServicePhase::External | ServicePhase::Starting | ServicePhase::Stopping
                ) {
                    return Task::none();
                }
                let index = self.selected;
                if self.phase.is_ready() && self.service_profile != Some(index) {
                    return self.stop_now(Some(index));
                }
                self.begin_start(index)
            }
            Message::StartConfirmed(profile) => {
                self.dialog = None;
                self.start_now(profile)
            }
            Message::RestartService => {
                if !self.phase.is_ready() {
                    return Task::none();
                }
                let Some(index) = self.service_profile else {
                    return Task::none();
                };
                self.phase = ServicePhase::Starting;
                self.scenario = Scenario::Loading;
                self.reset_metrics();
                self.engine_version.clear();
                self.uptime_secs = 0;
                self.log(LogLevel::Info, "restart requested · owned instance");
                if self.demo_mode() {
                    let detail = self
                        .profiles
                        .get(index)
                        .map(|profile| profile.name.clone())
                        .unwrap_or_default();
                    let title = self.lang().task_restart();
                    let id = self.begin_task(title, detail);
                    self.start_task = Some(id);
                    return self.service_task(ServicePhase::Ready, 900);
                }
                let Some(cli) = self.cli.clone() else {
                    return Task::none();
                };
                let Some(profile) = self.profiles.get(index).cloned() else {
                    return Task::none();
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
                        let value = cli
                            .runtime_restart(
                                &profile.cli_profile,
                                (!owner.is_empty()).then_some(owner.as_str()),
                                (!instance.is_empty()).then_some(instance.as_str()),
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
                    move |result| Message::ServiceStarted {
                        profile: index,
                        result,
                    },
                )
            }
            Message::UnloadModel => {
                let Some(url) = self
                    .service_api_url
                    .clone()
                    .filter(|_| self.phase.is_ready())
                else {
                    self.toast(self.lang().label_unknown());
                    return Task::none();
                };
                let key = self.service_api_key.clone();
                let detail = self
                    .service_profile
                    .and_then(|index| self.profiles.get(index))
                    .map(|profile| profile.name.clone())
                    .unwrap_or_default();
                let title = self.lang().task_unload();
                self.unload_task = Some(self.begin_task(title, detail));
                self.log(LogLevel::Info, "unload requested");
                Task::perform(
                    async move { telemetry::unload(&url, &key).await },
                    Message::Unloaded,
                )
            }
            Message::Unloaded(result) => {
                match result {
                    Ok(()) => {
                        let detail = self.lang().task_unloaded_detail().to_owned();
                        let id = self.unload_task.take();
                        self.finish_task(id, true, detail);
                        self.phase = ServicePhase::Unready;
                        self.scenario = Scenario::Loading;
                        self.toast(self.lang().action_unload());
                        self.log(LogLevel::Ok, "model unloaded · instance still owned");
                    }
                    Err(error) => {
                        let id = self.unload_task.take();
                        self.finish_task(id, false, error.clone());
                        self.toast(error.clone());
                        self.log(LogLevel::Warn, format!("unload failed · {error}"));
                    }
                }
                Task::none()
            }
            Message::ServiceStarted { profile, result } => {
                match result {
                    Ok(info) => {
                        let detail = self
                            .profiles
                            .get(profile)
                            .map(|item| item.name.clone())
                            .unwrap_or_default();
                        let id = self.start_task.take();
                        self.finish_task(id, true, detail);
                        self.service_profile = Some(profile);
                        let model_ready = info.model_state == "ready" || info.generation_ready;
                        self.phase = if info.state == "starting" {
                            ServicePhase::Starting
                        } else if info.state == "ready" && model_ready {
                            ServicePhase::Ready
                        } else {
                            ServicePhase::Unready
                        };
                        self.service_api_url = info.api_url.clone().or_else(|| {
                            self.profiles.get(profile).map(|item| {
                                format!(
                                    "http://127.0.0.1:{}",
                                    item.port.trim().parse::<u16>().unwrap_or(8080)
                                )
                            })
                        });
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
                        let id = self.start_task.take();
                        self.finish_task(id, false, error.clone());
                        self.phase = ServicePhase::Stopped;
                        self.scenario = Scenario::Stopped;
                        self.service_api_url = None;
                        self.service_api_key.clear();
                        self.service_instance.clear();
                        self.service_owner.clear();
                        self.service_child_pid = None;
                        self.engine_version.clear();
                        self.reset_metrics();
                        self.uptime_secs = 0;
                        self.toast(error.clone());
                        self.log(LogLevel::Error, format!("start failed · {error}"));
                    }
                }
                Task::none()
            }
            Message::ServiceStopped(result) => match result {
                Ok(info) => {
                    let detail = self.lang().task_stopped_detail().to_owned();
                    let id = self.stop_task.take();
                    self.finish_task(id, true, detail);
                    if let Some(error) = info.error {
                        self.log(LogLevel::Warn, format!("stop result · {error}"));
                    }
                    self.phase = ServicePhase::Stopped;
                    self.scenario = Scenario::Stopped;
                    self.service_api_url = None;
                    self.service_api_key.clear();
                    self.service_instance.clear();
                    self.service_owner.clear();
                    self.service_child_pid = None;
                    self.engine_version.clear();
                    self.reset_metrics();
                    self.log(LogLevel::Info, "service stopped · port released");
                    if let Some(index) = self.pending_start.take() {
                        self.begin_start(index)
                    } else {
                        Task::none()
                    }
                }
                Err(error) => {
                    let id = self.stop_task.take();
                    self.finish_task(id, false, error.clone());
                    self.phase = ServicePhase::Unknown;
                    self.pending_start = None;
                    self.log(LogLevel::Warn, format!("stop failed · {error}"));
                    self.toast(format!("停止服务失败：{error}"));
                    Task::none()
                }
            },
            Message::ServiceStatus(result) => {
                if matches!(self.phase, ServicePhase::Stopping) {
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
                        } else if matches!(
                            info.state.as_str(),
                            "stopped" | "exited" | "not_running"
                        ) {
                            self.phase = ServicePhase::Stopped;
                            self.scenario = Scenario::Stopped;
                            self.service_api_url = None;
                            self.service_api_key.clear();
                            self.service_instance.clear();
                            self.service_owner.clear();
                            self.service_child_pid = None;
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
                Task::none()
            }
            Message::ServiceSettled(target) => {
                self.phase = target;
                if target == ServicePhase::Stopped {
                    let id = self.stop_task.take();
                    self.finish_task(id, true, String::new());
                    self.scenario = Scenario::Stopped;
                    if let Some(index) = self.pending_start.take() {
                        return self.begin_start(index);
                    }
                }
                if target == ServicePhase::Ready {
                    let id = self.start_task.take();
                    self.finish_task(id, true, String::new());
                }
                Task::none()
            }
            Message::TelemetryLoaded(result) => {
                self.telemetry_in_flight = false;
                let usable = matches!(
                    self.phase,
                    ServicePhase::Starting | ServicePhase::Ready | ServicePhase::Unready
                ) && self.service_api_url.is_some();
                match result {
                    Ok(telemetry) if usable => {
                        if self.telemetry_failures > 0 || self.uptime_secs < 3 {
                            self.log(
                                LogLevel::Info,
                                format!(
                                    "telemetry sample · decode {:?} · ram {:.1}/{:.1} GB · requests {}",
                                    telemetry.decode,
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
                    self.show_key = false;
                }
                self.dialog = Some(dialog);
                Task::none()
            }
            Message::CloseDialog => {
                self.dialog = None;
                self.show_key = false;
                Task::none()
            }

            Message::SelectProfile(index) => {
                if index < self.profiles.len() {
                    self.selected = index;
                }
                Task::none()
            }
            Message::NewProfile => {
                let id = self.profiles.iter().map(|p| p.id).max().unwrap_or(0) + 1;
                let name = format!("profile-{id}");
                let mut profile = self.selected_profile().clone();
                profile.id = id;
                profile.name = name.clone();
                profile.dirty = true;
                profile.port = (8080 + id as u16).to_string();
                profile.cli_profile = profile_id_for(&name);
                self.profiles.push(profile);
                self.selected = self.profiles.len() - 1;
                self.state_dirty = true;
                self.refresh_engine_usage();
                self.toast(self.lang().toast_created());
                Task::none()
            }
            Message::SaveProfile => {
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
                let mut seen = HashSet::new();
                let invalid_args = profile.user_args.iter().any(|arg| {
                    let key = arg.key.trim();
                    if key.is_empty() {
                        return !arg.value.trim().is_empty();
                    }
                    !valid_extra_flag(key)
                        || RESERVED_EXTRA_FLAGS.contains(&key.to_ascii_lowercase().as_str())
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
                self.persist();
                self.toast(self.lang().toast_saved());
                self.log(
                    LogLevel::Info,
                    format!("profile saved · {name} · draft only"),
                );
                if let Some(cli) = self.cli.clone() {
                    let profile = self.selected_profile().clone();
                    if profile.source_config.is_none() && profile.local_path.is_none() {
                        self.toast("配置已保存为草稿；选择已安装的模型后才能启动");
                        return Task::none();
                    }
                    let options = self.run_options();
                    return Task::perform(
                        async move {
                            service::sync_profile(&cli, &profile, &options)
                                .await
                                .map_err(|error| error.message)
                        },
                        Message::ProfileSynced,
                    );
                }
                Task::none()
            }
            Message::RequestRemoveProfile => {
                let running = self.service_profile == Some(self.selected) && self.phase.is_ready();
                if matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping) {
                    self.toast("服务状态切换中，请稍后再移除配置");
                } else if running {
                    self.toast("运行中的配置不能移除，请先暂停服务");
                } else if self.profiles.len() <= 1 {
                    self.toast("至少保留一个配置");
                } else {
                    self.dialog = Some(Dialog::RemoveProfile);
                }
                Task::none()
            }
            Message::ConfirmRemoveProfile => {
                if matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping)
                    || (self.service_profile == Some(self.selected) && self.phase.is_ready())
                {
                    self.dialog = None;
                    self.toast("服务运行或切换中，暂时不能移除配置");
                    return Task::none();
                }
                if self.profiles.len() > 1 {
                    let removed_index = self.selected;
                    let removed = self.profiles.remove(removed_index);
                    storage::remove_cli_profile(&removed.cli_profile, removed.id);
                    if let Some(active) = self.service_profile {
                        if active == removed_index {
                            self.service_profile = None;
                        } else if active > removed_index {
                            self.service_profile = Some(active - 1);
                        }
                    }
                    self.pending_start = match self.pending_start {
                        Some(index) if index == removed_index => None,
                        Some(index) if index > removed_index => Some(index - 1),
                        other => other,
                    };
                    self.selected = self.selected.min(self.profiles.len() - 1);
                    self.state_dirty = true;
                    self.persist();
                    self.toast(self.lang().toast_removed());
                }
                self.dialog = None;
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
                Task::none()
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
                        return Task::none();
                    }
                }
                self.selected_profile_mut().quant = choice.label;
                self.touch();
                Task::none()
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
                self.selected_profile_mut().drafting = value;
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
                        PathTarget::ModelDir => self.settings.model_dir.clone(),
                        PathTarget::EngineDir => self.settings.engine_dir.clone(),
                        PathTarget::SetupModel => self.setup.model_dir.clone(),
                        PathTarget::SetupEngine => self.setup.engine_dir.clone(),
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
                    PathTarget::SetupModel => self.setup.model_dir = path,
                    PathTarget::SetupEngine => self.setup.engine_dir = path,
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
            Message::RestoreEngineDir => {
                self.settings.engine_dir = Settings::defaults().engine_dir;
                self.settings_dirty = true;
                Task::none()
            }
            Message::CheckSpace => {
                let mut errors = Vec::new();
                let components = self.settings.components_dir();
                for dir in [
                    self.settings.model_dir.clone(),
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
                self.engine_busy = true;
                self.log(
                    LogLevel::Info,
                    "refreshing runtime, models, engines and status",
                );
                let mut tasks = vec![self.load_remote()];
                if self.phase == ServicePhase::External {
                    return Task::batch(tasks);
                }
                if let (Some(cli), Some(profile)) = (
                    self.cli.clone(),
                    self.service_profile
                        .and_then(|index| self.profiles.get(index))
                        .filter(|profile| !profile.cli_profile.is_empty())
                        .cloned(),
                ) {
                    let options = self.run_options();
                    tasks.push(Task::perform(
                        async move {
                            cli.runtime_status(&profile.cli_profile, &options)
                                .await
                                .map(|value| service::parse_runtime(&value))
                                .map_err(|error| error.message)
                        },
                        Message::ServiceStatus,
                    ));
                }
                Task::batch(tasks)
            }
            Message::CheckUpdates => {
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到 Strata 运行时");
                    return Task::none();
                };
                let options = self.long_options();
                self.log(LogLevel::Info, "update check requested");
                Task::perform(
                    async move {
                        cli.update_check(&options)
                            .await
                            .map_err(|error| error.message)
                    },
                    Message::UpdateChecked,
                )
            }
            Message::InstallUpdate => {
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
                let options = self.long_options();
                // 更新/下载的 Strata 运行时统一装到程序目录下的 cli\components。
                let target = self
                    .settings
                    .portable_root()
                    .map(|root| root.join("components").to_string_lossy().to_string());
                let mut options = options;
                if let Some(dir) = target {
                    options.components_dir = Some(dir.clone());
                    self.pending_portable_engine = Some(dir);
                }
                self.engine_busy = true;
                self.dialog = None;
                let detail = self.engine_update.clone().unwrap_or_default();
                let title = self.lang().task_download_runtime();
                self.engine_task = Some(self.begin_task(title, detail));
                self.log(LogLevel::Info, "update install requested");
                Task::perform(
                    async move {
                        cli.update_install(&options)
                            .await
                            .map_err(|error| error.message)
                    },
                    |result| Message::OperationDone("更新引擎与运行时".to_owned(), result),
                )
            }
            Message::UpdateChecked(result) => match result {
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
                        let mut task = self.update(Message::InstallUpdate);
                        task = Task::batch(vec![task, self.load_remote()]);
                        return task;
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
            },
            Message::VerifyEngine(version) => {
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
                match result {
                    Ok(value) => {
                        let id = self.engine_task.take();
                        self.finish_task(id, true, label.clone());
                        self.log(
                            LogLevel::Ok,
                            format!("{label} · {}", summarize_json(&value)),
                        );
                        self.toast(format!("{label} 完成"));
                        if label.contains("更新") {
                            if let Some(dir) = self.pending_portable_engine.take() {
                                self.settings.engine_dir = dir.clone();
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
                        let id = self.engine_task.take();
                        self.finish_task(id, false, error.clone());
                        self.pending_portable_engine = None;
                        self.log(LogLevel::Warn, format!("{label} 失败 · {error}"));
                        self.toast(format!("{label} 失败：{error}"));
                    }
                }
                self.engine_busy = false;
                if label.contains("更新") {
                    self.last_update_info = None;
                    self.engine_update = None;
                }
                if label.contains("引擎") {
                    return self.load_remote();
                }
                Task::none()
            }
            Message::UseEngine(engine, shared) => {
                self.dialog = None;
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到 Strata 运行时");
                    return Task::none();
                };
                let options = self.long_options();
                self.engine_busy = true;
                let label = engine.clone();
                let title = self.lang().task_switch_engine();
                self.engine_task = Some(self.begin_task(title, label.clone()));
                self.log(LogLevel::Info, format!("switch engine · {engine}"));
                Task::perform(
                    async move {
                        let _ = shared;
                        cli.components_use(&engine, &options)
                            .await
                            .map_err(|error| error.message)
                    },
                    move |result| Message::OperationDone(format!("切换引擎 {label}"), result),
                )
            }
            Message::RollbackEngine(engine) => {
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
            Message::ToggleTray(value) => {
                // 先记录用户意图，让开关立即反映在界面上；实际结果由 TrayStarted 校正。
                self.settings.tray = value;
                self.settings_dirty = true;
                if value {
                    if self.tray_active {
                        return Task::none();
                    }
                    // 托盘初始化会等待独立线程回报，最多 3 秒；放到后台避免卡住界面。
                    Task::perform(
                        async {
                            tokio::task::spawn_blocking(tray::start)
                                .await
                                .unwrap_or(false)
                        },
                        Message::TrayStarted,
                    )
                } else {
                    tray::stop();
                    self.tray_active = false;
                    self.log(LogLevel::Info, "tray disabled");
                    Task::none()
                }
            }
            Message::TrayStarted(active) => {
                // 启动期间用户可能又关掉了托盘；以 settings.tray 表达的最新意图为准。
                if !self.settings.tray {
                    if active {
                        tray::stop();
                    }
                    self.tray_active = false;
                    return Task::none();
                }
                self.tray_active = active;
                if active {
                    self.log(LogLevel::Info, "tray enabled");
                } else {
                    self.settings.tray = false;
                    self.toast("托盘启动失败");
                }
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
            Message::SetCloseToTray(value) => {
                self.settings.close_to_tray = value;
                self.settings_dirty = true;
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
                self.settings = Settings::defaults();
                self.settings.locale = locale;
                self.settings.autostart = actual_autostart;
                if self.settings.tray && !self.tray_active {
                    self.tray_active = tray::start();
                    if !self.tray_active {
                        self.settings.tray = false;
                    }
                } else if !self.settings.tray && self.tray_active {
                    tray::stop();
                    self.tray_active = false;
                }
                self.setup = Setup::from_settings(&self.settings);
                self.settings_dirty = true;
                self.persist();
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

            Message::SetupModelDir(value) => {
                self.setup.model_dir = value;
                Task::none()
            }
            Message::SetupEngineDir(value) => {
                self.setup.engine_dir = value;
                Task::none()
            }
            Message::RestoreSetupModelDir => {
                self.setup.model_dir = Settings::defaults().model_dir;
                self.toast(self.lang().action_restore_default());
                Task::none()
            }
            Message::RestoreSetupEngineDir => {
                self.setup.engine_dir = Settings::defaults().engine_dir;
                self.toast(self.lang().action_restore_default());
                Task::none()
            }
            Message::SaveSetup => {
                self.settings.model_dir = self.setup.model_dir.clone();
                self.settings.engine_dir = self.setup.engine_dir.clone();
                self.settings.setup_done = true;
                self.page = Page::Models;
                self.settings_dirty = true;
                self.persist();
                self.toast(self.lang().toast_saved());
                self.log(
                    LogLevel::Info,
                    "setup saved · model and engine directories registered",
                );
                if self.cli.is_some() {
                    self.load_remote()
                } else {
                    Task::none()
                }
            }
            Message::SkipSetup => {
                self.settings.model_dir = self.setup.model_dir.clone();
                self.settings.engine_dir = self.setup.engine_dir.clone();
                self.settings.setup_done = true;
                self.page = Page::Overview;
                self.settings_dirty = true;
                self.persist();
                self.log(
                    LogLevel::Info,
                    "setup skipped · default directories registered",
                );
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
            Message::WindowResized(size) => {
                if size.width >= 980.0 && size.height >= 620.0 {
                    // 只在内存里更新，关闭/退出时统一落盘，避免拖动窗口期间反复写磁盘。
                    self.settings.window_width = size.width;
                    self.settings.window_height = size.height;
                }
                Task::none()
            }
            Message::WindowClose(id) => {
                self.persist();
                if self.settings.close_to_tray && self.tray_active {
                    self.log(LogLevel::Info, "window hidden to tray");
                    return window::set_mode(id, window::Mode::Hidden);
                }
                self.update(Message::RequestQuit)
            }
            Message::RequestQuit => {
                self.persist();
                if self.cli.is_some() && self.phase.is_ready() {
                    self.log(LogLevel::Info, "quit requested · stopping owned instance");
                    self.phase = ServicePhase::Stopping;
                    if let Some(cli) = self.cli.clone() {
                        if let Some(profile) = self.running_profile().cloned() {
                            let options = self.run_options();
                            let owner = self.service_owner.clone();
                            let instance = self.service_instance.clone();
                            return Task::perform(
                                async move {
                                    let _ = cli
                                        .runtime_stop(
                                            &profile.cli_profile,
                                            (!owner.is_empty()).then_some(owner.as_str()),
                                            (!instance.is_empty()).then_some(instance.as_str()),
                                            &options,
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
            Message::QuitAfterStop => iced::exit(),
            Message::TrayAction(action) => match action {
                tray::Action::Show => {
                    platform::show_main_window();
                    Task::none()
                }
                tray::Action::ToggleService => {
                    // 局域网启动会要求确认 Token；窗口隐藏时先把界面带回前台。
                    if self.selected_profile().scope == Scope::Lan && !self.phase.is_ready() {
                        platform::show_main_window();
                    }
                    self.update(Message::ServiceAction)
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
        self.metrics = Metrics::blank();
        let local = hardware::sample();
        self.metrics.ram_used = local.ram_used_gb;
        self.metrics.ram_total = local.ram_total_gb;
        self.metrics.vram_total = local.vram_total_gb;
        self.metrics.gpu = local.gpu;
    }

    fn on_tick(&mut self) -> Task<Message> {
        self.tick = self.tick.wrapping_add(1);
        // 服务未运行时用本机快照填充内存卡片，避免整块显示“不可用”。
        if !self.phase.is_ready()
            && let Some((used, total)) = hardware::ram_usage()
        {
            self.metrics.ram_used = used;
            self.metrics.ram_total = total;
        }
        if self.phase.is_ready() {
            self.uptime_secs = self.uptime_secs.saturating_add(1);
            if !self.demo_mode() {
                self.metrics.sample_age_secs = self.metrics.sample_age_secs.saturating_add(1);
            }
            if self.demo_mode() {
                self.metrics.tick(self.tick);
            }
        }
        if let Some((_, created)) = &self.toast
            && self.tick.saturating_sub(*created) >= 3
        {
            self.toast = None;
        }
        let now = self.tick;
        // 完成/失败的任务卡片保留 8 秒后自动收起。
        self.tasks.retain(|task| {
            task.state == TaskState::Running
                || task
                    .ended
                    .is_some_and(|ended| now.saturating_sub(ended) < 8)
        });
        // 设置项只写一个小 JSON；配置草稿与凭据留到显式保存/退出时再写，避免输入时反复阻塞。
        if self.settings_dirty {
            storage::save_settings(&self.settings);
            self.settings_dirty = false;
        }

        let mut tasks = Vec::new();
        // 有下载类任务时低频查询 Strata 的下载队列，拿到真实字节数、速度与剩余时间。
        if self.tasks_active() && !self.downloads_in_flight && self.tick % 3 == 0 {
            if let Some(cli) = self.cli.clone() {
                self.downloads_in_flight = true;
                let options = self.run_options();
                tasks.push(Task::perform(
                    async move { cli.downloads(&options).await.map_err(|error| error.message) },
                    Message::DownloadsPolled,
                ));
            }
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
        if self.phase.is_ready() && !self.demo_mode() && !self.telemetry_in_flight {
            if let Some(url) = self.service_api_url.clone() {
                let key = self.service_api_key.clone();
                self.telemetry_in_flight = true;
                tasks.push(Task::perform(
                    async move { telemetry::fetch(&url, &key).await },
                    Message::TelemetryLoaded,
                ));
            }
        }

        let status_period = if matches!(self.phase, ServicePhase::Starting) {
            2
        } else {
            10
        };
        if self.cli.is_some()
            && self.tick % status_period == 0
            && (self.phase.is_ready() || matches!(self.phase, ServicePhase::Starting))
        {
            if let Some(cli) = self.cli.clone() {
                if let Some(profile) = self
                    .service_profile
                    .and_then(|index| self.profiles.get(index))
                    .filter(|profile| !profile.cli_profile.is_empty())
                    .cloned()
                {
                    let options = self.run_options();
                    tasks.push(Task::perform(
                        async move {
                            cli.runtime_status(&profile.cli_profile, &options)
                                .await
                                .map(|value| service::parse_runtime(&value))
                                .map_err(|error| error.message)
                        },
                        Message::ServiceStatus,
                    ));
                }
            }
        }

        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    fn apply_telemetry(&mut self, telemetry: &Telemetry) {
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
        self.metrics.sample_age_secs = 0;

        if telemetry.loaded {
            if let Some(decode) = telemetry.decode {
                push_sample(&mut self.metrics.decode, decode);
            }
            if let Some(prefill) = telemetry.prefill {
                push_sample(&mut self.metrics.prefill, prefill);
            }
        } else {
            self.metrics.decode.clear();
            self.metrics.prefill.clear();
        }
        push_sample(&mut self.metrics.pcie_history, telemetry.pcie_mbps);
    }

    pub fn subscription(&self) -> iced::Subscription<Message> {
        // 运行中需要秒级刷新；空闲时降低到 10 秒一次，避免无意义的整页重绘。
        let live = self.phase.is_ready()
            || self.toast.is_some()
            || !self.tasks.is_empty()
            || matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping);
        let tick = if live {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(10)
        };

        let mut subs = vec![
            iced::time::every(tick).map(|_| Message::Tick),
            window::close_requests().map(Message::WindowClose),
            window::resize_events().map(|(_, size)| Message::WindowResized(size)),
            // 托盘事件由独立线程推送，只有真的点击菜单时才唤醒界面。
            tray::subscription().map(Message::TrayAction),
        ];
        if self.tasks_active() {
            subs.push(iced::time::every(Duration::from_millis(160)).map(|_| Message::TaskPulse));
        }

        iced::Subscription::batch(subs)
    }

    pub fn theme(&self) -> iced::Theme {
        iced::Theme::Dark
    }

    pub fn view(&self) -> iced::Element<'_, Message> {
        crate::ui::view(self)
    }
}

fn push_sample(queue: &mut std::collections::VecDeque<f32>, value: f32) {
    if queue.len() >= 120 {
        queue.pop_front();
    }
    queue.push_back(value);
}

fn format_bytes(bytes: u64) -> String {
    let gb = bytes as f64 / 1024.0 / 1024.0 / 1024.0;
    if gb >= 0.1 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

/// 额外启动参数不能覆盖应用管理的运行字段、实例归属或生命周期参数。
const RESERVED_EXTRA_FLAGS: &[&str] = &[
    "--max-context",
    "--max-ctx",
    "--ctx",
    "--context",
    "--ctx-size",
    "--ctx_size",
    "--max_context",
    "--max_ctx",
    "--parallel",
    "--alias",
    "--aliases",
    "--draft",
    "--drafting",
    "--host",
    "--bind",
    "--port",
    "--api-key",
    "--api-keys",
    "--api_key",
    "--api_keys",
    "--profile",
    "--die-with-pid",
    "--owner-id",
    "--if-owner-id",
    "--instance-id",
    "--if-instance-id",
    "--owner_id",
    "--instance_id",
    "--model",
    "--model-path",
    "--backend",
    "--quant",
    "--quantization",
    "--shutdown-timeout",
    "--log",
    "--ready-file",
    "--pack",
    "--native",
    "--ple-gguf",
    "--mmproj",
    "--draft-model",
    "--mtp",
];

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
