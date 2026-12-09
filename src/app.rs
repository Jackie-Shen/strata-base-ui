//! 应用状态机与消息调度。UI 只发意图、读取快照。

use std::collections::HashSet;
use std::time::{Duration, Instant};

use iced::{Task, window};

use crate::cli::{self, Cli, RunOptions};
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
    ImportGguf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathTarget {
    ModelDir,
    EngineDir,
    SetupModel,
    SetupEngine,
    ImportGguf,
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

    CliReady(Option<Cli>),
    ModelsLoaded(Result<Vec<DiscoveredModel>, String>),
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

    OpenDialog(Dialog),
    CloseDialog,

    SelectProfile(usize),
    NewProfile,
    SaveProfile,
    RequestRemoveProfile,
    ConfirmRemoveProfile,
    EditorName(String),
    EditorModel(String),
    EditorQuant(String),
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

    ImportPath(String),
    ConfirmImport,
    ImportPlanned(Result<serde_json::Value, String>),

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
    pub import_path: String,
    pub toast: Option<(String, u64)>,
    pub tick: u64,
    pub pending_start: Option<usize>,
    pub state_dirty: bool,
    pub settings_dirty: bool,

    pub cli: Option<Cli>,
    pub cli_state: CliState,
    pub cli_version: String,
    pub available_models: Vec<DiscoveredModel>,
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
            Some("import") => Some(Dialog::ImportGguf),
            Some("remove-profile") => Some(Dialog::RemoveProfile),
            Some("remove-arg") => Some(Dialog::RemoveArg { index: 0 }),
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
            import_path: String::new(),
            toast: None,
            tick: 0,
            pending_start: None,
            state_dirty: false,
            settings_dirty: false,
            cli: None,
            cli_state: CliState::Checking,
            cli_version: String::new(),
            available_models: Vec::new(),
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
        };

        app.log(LogLevel::Info, "Strata 启动 · 正在探测受信 CLI");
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

        let probe = Task::perform(
            async {
                match cli::discover() {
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
            components_dir: Some(self.settings.engine_dir.clone()),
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
            if let Some(model) = models.iter().find(|model| model.source_config == source) {
                profile.model = model.name.clone();
                profile.quant = service::quant_for_name(&model.name);
                profile.model_id = if model.model_id.is_empty() {
                    model.id.clone()
                } else {
                    model.model_id.clone()
                };
            }
        }
        self.available_models = models.clone();
        if models.is_empty() {
            if self.profiles.is_empty() {
                self.profiles.push(service::blank_profile(1));
            }
            return;
        }

        let existing: HashSet<String> = self
            .profiles
            .iter()
            .filter_map(|profile| profile.source_config.clone())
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
                if source.is_empty() || existing.contains(&source) {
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
        self.state_dirty = true;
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
            self.toast("未找到受信 Strata CLI，请先安装或设置 STRATA_CLI");
            self.log(LogLevel::Warn, "start blocked · CLI not found");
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

        self.dialog = None;
        self.service_profile = Some(index);
        self.phase = ServicePhase::Starting;
        self.scenario = Scenario::Loading;
        self.metrics = Metrics::blank();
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
                    self.metrics = Metrics::blank();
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

            Message::CliReady(result) => match result {
                Some(cli) => {
                    self.cli_state = CliState::Ready;
                    self.cli_version = cli.version.clone();
                    self.log(
                        LogLevel::Ok,
                        format!("CLI ready · {} · {}", cli.version, cli.launcher.display()),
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
                        "CLI not found · 可设置 STRATA_CLI 指向 strata.exe 或 strata.cmd",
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
            Message::EnginesLoaded(result) => {
                match result {
                    Ok(engines) => {
                        self.log(
                            LogLevel::Info,
                            format!("engines loaded · {} families", engines.len()),
                        );
                        self.engines = engines;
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
                    let index = self.selected;
                    self.begin_start(index)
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
                self.metrics = Metrics::blank();
                self.engine_version.clear();
                self.uptime_secs = 0;
                self.log(LogLevel::Info, "restart requested · owned instance");
                if self.demo_mode() {
                    return self.service_task(ServicePhase::Ready, 900);
                }
                let Some(cli) = self.cli.clone() else {
                    return Task::none();
                };
                let Some(profile) = self.profiles.get(index).cloned() else {
                    return Task::none();
                };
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
                self.log(LogLevel::Info, "unload requested");
                Task::perform(
                    async move { telemetry::unload(&url, &key).await },
                    Message::Unloaded,
                )
            }
            Message::Unloaded(result) => {
                match result {
                    Ok(()) => {
                        self.phase = ServicePhase::Unready;
                        self.scenario = Scenario::Loading;
                        self.toast(self.lang().action_unload());
                        self.log(LogLevel::Ok, "model unloaded · instance still owned");
                    }
                    Err(error) => {
                        self.toast(error.clone());
                        self.log(LogLevel::Warn, format!("unload failed · {error}"));
                    }
                }
                Task::none()
            }
            Message::ServiceStarted { profile, result } => {
                match result {
                    Ok(info) => {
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
                        self.metrics = Metrics::blank();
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
                        self.service_api_key.clear();
                        self.service_instance.clear();
                        self.service_owner.clear();
                        self.service_child_pid = None;
                        self.engine_version.clear();
                        self.metrics = Metrics::blank();
                        self.uptime_secs = 0;
                        self.toast(error.clone());
                        self.log(LogLevel::Error, format!("start failed · {error}"));
                    }
                }
                Task::none()
            }
            Message::ServiceStopped(result) => match result {
                Ok(info) => {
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
                    self.metrics = Metrics::blank();
                    self.log(LogLevel::Info, "service stopped · port released");
                    if let Some(index) = self.pending_start.take() {
                        self.begin_start(index)
                    } else {
                        Task::none()
                    }
                }
                Err(error) => {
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
                            self.metrics = Metrics::blank();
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
                    self.scenario = Scenario::Stopped;
                    if let Some(index) = self.pending_start.take() {
                        return self.begin_start(index);
                    }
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

            Message::OpenDialog(dialog) => {
                self.dialog = Some(dialog);
                Task::none()
            }
            Message::CloseDialog => {
                self.dialog = None;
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
                self.toast(self.lang().toast_created());
                Task::none()
            }
            Message::SaveProfile => {
                let profile = self.selected_profile();
                if profile.port.trim().parse::<u16>().is_err() {
                    self.toast("监听端口必须是 1–65535");
                    return Task::none();
                }
                if profile
                    .parallel
                    .trim()
                    .parse::<u16>()
                    .map(|value| value == 0)
                    .unwrap_or(true)
                {
                    self.toast("并发请求必须是正整数");
                    return Task::none();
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
            Message::EditorModel(value) => {
                if let Some(model) = self
                    .available_models
                    .iter()
                    .find(|model| model.id == value || model.name == value)
                    .cloned()
                {
                    let need_profile_id = self.selected_profile().cli_profile.trim().is_empty();
                    let profile_id = self.selected_profile().id;
                    let unique = if need_profile_id {
                        self.unique_cli_profile(&profile_id_for(&model.id), profile_id)
                    } else {
                        String::new()
                    };
                    let profile = self.selected_profile_mut();
                    profile.model = model.name.clone();
                    profile.model_id = if model.model_id.is_empty() {
                        model.id.clone()
                    } else {
                        model.model_id.clone()
                    };
                    profile.source_config = Some(model.source_config.clone());
                    profile.quant = service::quant_for_name(&model.name);
                    if let Some(tokens) = model.context_tokens {
                        profile.context = (tokens / 1024).max(1);
                    }
                    profile.aliases = model.aliases.clone();
                    profile.api_key = model.api_key.clone();
                    profile.key_dirty = true;
                    profile.drafting = model.drafting;
                    profile.missing = false;
                    if need_profile_id {
                        profile.cli_profile = unique;
                    }
                } else {
                    self.selected_profile_mut().model = value;
                }
                self.touch();
                Task::none()
            }
            Message::EditorQuant(value) => {
                self.selected_profile_mut().quant = value;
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
                    .unwrap_or_else(|| self.import_path.clone());
                Task::perform(platform::pick_gguf(start), |path| {
                    Message::PathPicked(PathTarget::RelocateModel, path)
                })
            }

            Message::ImportPath(value) => {
                self.import_path = value;
                Task::none()
            }
            Message::ConfirmImport => {
                self.dialog = None;
                let Some(cli) = self.cli.clone() else {
                    self.toast(self.lang().import_pending());
                    return Task::none();
                };
                let path = self.import_path.clone();
                if path.trim().is_empty() {
                    self.toast(self.lang().import_path());
                    return Task::none();
                }
                self.log(LogLevel::Info, format!("gguf import plan · {path}"));
                let options = self.long_options();
                Task::perform(
                    async move {
                        cli.models_import_plan(&path, &options)
                            .await
                            .map_err(|error| error.message)
                    },
                    Message::ImportPlanned,
                )
            }
            Message::ImportPlanned(result) => {
                match result {
                    Ok(value) => {
                        let ok = value
                            .get("ok")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false);
                        if !ok {
                            let message = service::engine_error(&value)
                                .unwrap_or_else(|| "GGUF 预检未通过".to_owned());
                            self.log(LogLevel::Warn, format!("gguf plan rejected · {message}"));
                            self.toast(message);
                            return Task::none();
                        }
                        self.log(LogLevel::Ok, "gguf plan · ok");
                        let path = self.import_path.clone();
                        if self
                            .profiles
                            .iter()
                            .any(|profile| profile.local_path.as_deref() == Some(path.as_str()))
                        {
                            self.toast("此本地 GGUF 已登记");
                            return Task::none();
                        }
                        let display = std::path::Path::new(&path)
                            .file_stem()
                            .and_then(|name| name.to_str())
                            .unwrap_or("imported-gguf")
                            .to_owned();
                        let id = self.profiles.iter().map(|p| p.id).max().unwrap_or(0) + 1;
                        let mut profile = service::blank_profile(id);
                        profile.name = display.clone();
                        profile.model = display;
                        profile.local_path = Some(path.clone());
                        profile.missing = !std::path::Path::new(&path).is_file();
                        self.profiles.push(profile);
                        self.selected = self.profiles.len() - 1;
                        self.state_dirty = true;
                        self.persist();
                        self.toast("已登记，尚未绑定运行配置");
                    }
                    Err(error) => {
                        self.toast(error.clone());
                        self.log(LogLevel::Warn, format!("gguf plan failed · {error}"));
                    }
                }
                Task::none()
            }

            Message::PickPath(target) => {
                if matches!(target, PathTarget::ImportGguf | PathTarget::RelocateModel) {
                    Task::perform(platform::pick_gguf(self.import_path.clone()), move |path| {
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
                    PathTarget::ImportGguf => self.import_path = path,
                    PathTarget::RelocateModel => {
                        self.import_path = path.clone();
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
                for dir in [&self.settings.model_dir, &self.settings.engine_dir] {
                    if let Err(error) = platform::check_writable(dir) {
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
                    "refreshing CLI, models, engines and runtime status",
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
                    self.toast("未找到受信 CLI");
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
                    self.toast("请先暂停服务，再更新引擎与 CLI");
                    return Task::none();
                }
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到受信 CLI");
                    return Task::none();
                };
                let options = self.long_options();
                self.engine_busy = true;
                self.log(LogLevel::Info, "update install requested");
                Task::perform(
                    async move {
                        cli.update_install(&options)
                            .await
                            .map_err(|error| error.message)
                    },
                    |result| Message::OperationDone("更新引擎与 CLI".to_owned(), result),
                )
            }
            Message::UpdateChecked(result) => match result {
                Ok(value) => {
                    let (summary, update) = summarize_update(&value);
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
                    self.toast("未找到受信 CLI");
                    return Task::none();
                };
                let profile = self.selected_profile().cli_profile.clone();
                if profile.is_empty() {
                    self.toast("先选择一个已绑定模型运行配置的配置");
                    return Task::none();
                }
                let options = self.long_options();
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
                        self.log(
                            LogLevel::Ok,
                            format!("{label} · {}", summarize_json(&value)),
                        );
                        self.toast(format!("{label} 完成"));
                    }
                    Err(error) => {
                        self.log(LogLevel::Warn, format!("{label} 失败 · {error}"));
                        self.toast(format!("{label} 失败：{error}"));
                    }
                }
                self.engine_busy = false;
                if label.contains("引擎") {
                    return self.load_remote();
                }
                Task::none()
            }
            Message::UseEngine(engine, shared) => {
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到受信 CLI");
                    return Task::none();
                };
                let options = self.long_options();
                self.engine_busy = true;
                self.log(LogLevel::Info, format!("switch engine · {engine}"));
                let label = engine.clone();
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
                let Some(cli) = self.cli.clone() else {
                    self.toast("未找到受信 CLI");
                    return Task::none();
                };
                let options = self.long_options();
                self.engine_busy = true;
                self.log(LogLevel::Info, format!("rollback engine · {engine}"));
                let label = engine.clone();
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
                    self.toast("未找到受信 CLI");
                    return Task::none();
                };
                let options = self.long_options();
                self.engine_busy = true;
                self.log(LogLevel::Info, format!("delete engine · {engine}"));
                self.dialog = None;
                let label = engine.clone();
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
                    platform::open_url(&self.settings.update_source);
                    self.toast("已打开 Releases 页面");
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
                self.page = Page::Overview;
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

    fn on_tick(&mut self) -> Task<Message> {
        self.tick = self.tick.wrapping_add(1);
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
        // 设置项只写一个小 JSON；配置草稿与凭据留到显式保存/退出时再写，避免输入时反复阻塞。
        if self.settings_dirty {
            storage::save_settings(&self.settings);
            self.settings_dirty = false;
        }

        let mut tasks = Vec::new();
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

        if self.cli.is_some()
            && self.tick % 10 == 0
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
            || matches!(self.phase, ServicePhase::Starting | ServicePhase::Stopping);
        let tick = if live {
            Duration::from_secs(1)
        } else {
            Duration::from_secs(10)
        };

        iced::Subscription::batch([
            iced::time::every(tick).map(|_| Message::Tick),
            window::close_requests().map(Message::WindowClose),
            window::resize_events().map(|(_, size)| Message::WindowResized(size)),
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

fn push_sample(queue: &mut std::collections::VecDeque<f32>, value: f32) {
    if queue.len() >= 120 {
        queue.pop_front();
    }
    queue.push_back(value);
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
            parts.push(format!("CLI {installed} → {offered}"));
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
