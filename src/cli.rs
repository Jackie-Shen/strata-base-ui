//! 受信 CLI 适配器：发现私有运行时、执行只读查询与受管操作。
//!
//! 所有命令都使用绝对入口 + 参数数组，不拼接 shell 字符串。

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use tokio::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct Cli {
    pub root: PathBuf,
    pub program: PathBuf,
    pub script: Option<PathBuf>,
    pub launcher: PathBuf,
    pub version: String,
}

#[derive(Debug, Clone)]
pub struct RunOptions {
    pub timeout: Duration,
    pub feed: Option<String>,
    pub components_dir: Option<String>,
    pub models_dir: Option<String>,
    /// `strata-*.json` 所在目录；`models list` 用它替代 CLI 的自动发现。
    pub install_dir: Option<String>,
    pub proxy: Option<String>,
    pub api_key: Option<String>,
    /// 模型文件下载源（auto / huggingface / modelscope）；None 表示沿用 CLI 保存的设置。
    pub download_source: Option<String>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(45),
            feed: None,
            components_dir: None,
            models_dir: None,
            install_dir: None,
            proxy: None,
            api_key: None,
            download_source: None,
        }
    }
}

impl RunOptions {
    pub fn long() -> Self {
        Self {
            timeout: Duration::from_secs(900),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone)]
pub struct CliError {
    pub message: String,
    pub code: Option<i32>,
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CliError {}

#[derive(Debug, Clone)]
pub struct Candidate {
    root: PathBuf,
    program: PathBuf,
    script: Option<PathBuf>,
    launcher: PathBuf,
}

/// 同步发现候选入口；版本探针在启动时异步执行。
pub fn discover(root: &Path) -> Option<Candidate> {
    if let Ok(explicit) = std::env::var("STRATA_CLI") {
        let path = Path::new(&explicit);
        if path.is_absolute() {
            if let Some(candidate) = candidate_from_path(path) {
                return Some(candidate);
            }
        }
    }
    let install_root = crate::model::install_root_for(root);
    // 新版把运行时放在 <程序根>\components；旧版在 <程序根>\cli\components，继续兼容。
    candidates_from_store(&install_root.join("components"))
        .into_iter()
        .next()
        .or_else(|| {
            candidates_from_store(&root.join("components"))
                .into_iter()
                .next()
        })
        .or_else(|| candidate_from_path(&root.join("bin").join("strata.cmd")))
        .or_else(|| candidate_from_path(&root.join("strata.exe")))
}

fn candidates_from_store(components: &Path) -> Vec<Candidate> {
    let mut out = Vec::new();
    let control = components.join("control");
    if let Ok(bytes) = std::fs::read(control.join("active.json")) {
        if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
            if let Some(folder) = value.get("folder").and_then(Value::as_str) {
                let mut parts = Path::new(folder).components();
                if matches!(parts.next(), Some(std::path::Component::Normal(_)))
                    && parts.next().is_none()
                {
                    out.extend(candidate_from_control_root(&control.join(folder)));
                }
            }
        }
    }

    if let Ok(entries) = std::fs::read_dir(&control) {
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
        for dir in dirs {
            out.extend(candidate_from_control_root(&dir));
        }
    }
    out
}

fn candidate_from_path(path: &Path) -> Option<Candidate> {
    if !path.is_file() {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let root = path.parent()?.to_path_buf();

    if ext == "exe" {
        return Some(Candidate {
            root: root.clone(),
            program: path.to_path_buf(),
            script: None,
            launcher: path.to_path_buf(),
        });
    }

    if ext != "cmd" {
        return None;
    }
    let control_root = if root.file_name().is_some_and(|name| name == "bin") {
        root.parent()?.to_path_buf()
    } else {
        root.clone()
    };

    candidate_from_control_root(&control_root)
}

fn candidate_from_control_root(root: &Path) -> Option<Candidate> {
    let script = root.join("strata.py");
    let python = root.join("python").join("python.exe");
    if script.exists() && python.exists() {
        return Some(Candidate {
            root: root.to_path_buf(),
            program: python,
            script: Some(script),
            launcher: root.join("bin").join("strata.cmd"),
        });
    }
    None
}

impl Cli {
    pub async fn probe(candidate: Candidate, options: &RunOptions) -> Option<Self> {
        let mut cli = Self {
            root: candidate.root,
            program: candidate.program,
            script: candidate.script,
            launcher: candidate.launcher,
            version: String::new(),
        };
        let text = cli.text(&["--version".to_owned()], options).await.ok()?;
        cli.version = text.lines().next().unwrap_or_default().trim().to_owned();
        if cli.version.is_empty() {
            return None;
        }
        Some(cli)
    }

    fn interpreter_command(&self, options: &RunOptions) -> Command {
        let mut command = Command::new(&self.program);

        command.current_dir(&self.root);
        command.env("PYTHONUTF8", "1");
        command.env("PYTHONNOUSERSITE", "1");
        command.env_remove("PYTHONHOME");
        command.env_remove("PYTHONPATH");
        let root = crate::model::default_portable_root();
        command.env("STRATA_DATA_DIR", &root);
        command.env(
            "STRATA_COMPONENTS_DIR",
            crate::model::default_components_root(),
        );
        command.env("STRATA_MODELS_DIR", crate::model::default_models_root());
        command.env("STRATA_INSTALL_DIR", root.join("install"));
        command.env("STRATA_PROFILE_DIR", root.join("profiles"));
        command.env("STRATA_RUNTIME_DIR", root.join("runtime"));
        command.env("STRATA_PRESET_DIR", root.join("presets"));
        command.env("STRATA_SETTINGS_FILE", crate::storage::cli_settings_path());
        command.env("LOCALAPPDATA", root.join("state"));
        command.env("APPDATA", root.join("roaming"));
        if let Some(dir) = &options.models_dir {
            command.env("STRATA_MODELS_DIR", dir);
        }
        if let Some(dir) = &options.install_dir {
            if !dir.trim().is_empty() {
                command.env("STRATA_INSTALL_DIR", dir.trim());
            }
        }
        if let Some(dir) = &options.components_dir {
            if !dir.trim().is_empty() {
                command.env("STRATA_COMPONENTS_DIR", dir);
            }
        }
        // 只使用本应用解析出的 Key；避免父进程残留的 STRATA_API_KEY 改变实例行为。
        command.env_remove("STRATA_API_KEY");
        if let Some(key) = &options.api_key {
            // 空字符串会被 CLI 视为“给了 Key 但内容为空”而拒绝启动；留空必须完全省略。
            if !key.trim().is_empty() {
                command.env("STRATA_API_KEY", key.trim());
            }
        }
        if let Some(proxy) = &options.proxy {
            if !proxy.trim().is_empty() {
                command.env("HTTP_PROXY", proxy);
                command.env("HTTPS_PROXY", proxy);
                command.env("http_proxy", proxy);
                command.env("https_proxy", proxy);
            }
        }
        if let Some(source) = &options.download_source {
            let choice = source.trim();
            if matches!(choice, "auto" | "huggingface" | "modelscope") {
                command.env("STRATA_SOURCE", choice);
            }
        }
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }

    fn command(&self, options: &RunOptions) -> Command {
        let mut command = self.interpreter_command(options);
        if let Some(script) = &self.script {
            command.arg(script);
        }
        command
    }

    pub async fn text(&self, args: &[String], options: &RunOptions) -> Result<String, CliError> {
        let mut command = self.command(options);
        self.capture(command.args(args), options).await
    }

    async fn capture(
        &self,
        command: &mut Command,
        options: &RunOptions,
    ) -> Result<String, CliError> {
        let output = tokio::time::timeout(options.timeout, command.output())
            .await
            .map_err(|_| CliError {
                message: format!("CLI 超时（{} 秒）", options.timeout.as_secs()),
                code: None,
            })?
            .map_err(|error| CliError {
                message: format!("无法启动 CLI：{error}"),
                code: None,
            })?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();

        if output.status.success() {
            return Ok(if stdout.is_empty() { stderr } else { stdout });
        }

        Err(CliError {
            message: if let Some(message) = json_error(&stdout) {
                message
            } else if stderr.is_empty() {
                if stdout.is_empty() {
                    format!("CLI 退出码 {:?}", output.status.code())
                } else {
                    truncate(&stdout, 800)
                }
            } else {
                truncate(&stderr, 800)
            },
            code: output.status.code(),
        })
    }

    pub async fn json(&self, args: &[String], options: &RunOptions) -> Result<Value, CliError> {
        let text = self.text(args, options).await?;
        let start = text.find(['{', '[']).unwrap_or(0);
        serde_json::from_str(&text[start..]).map_err(|error| CliError {
            message: format!("CLI 返回了无法解析的 JSON：{error}"),
            code: None,
        })
    }

    pub async fn engines(&self, options: &RunOptions) -> Result<Value, CliError> {
        let mut args = vec![
            "components".to_owned(),
            "engines".to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
        if let Some(dir) = &options.components_dir {
            args.extend(["--components-dir".to_owned(), dir.clone()]);
        }
        self.json(&args, options).await
    }

    pub async fn models(&self, options: &RunOptions) -> Result<Value, CliError> {
        let mut args = vec![
            "models".to_owned(),
            "list".to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
        // 指定目录时 CLI 只在该目录找 `strata-*.json`；留空保持 CLI 自己的发现顺序。
        if let Some(dir) = &options.install_dir {
            if !dir.trim().is_empty() {
                args.extend(["--install-dir".to_owned(), dir.trim().to_owned()]);
            }
        }
        self.json(&args, options).await
    }

    /// Strata 的完整模型目录（setup.py 的 MODELS/FAMILIES，经 `tools/strata_mcp.py` 的 `strata_models`）。
    pub async fn catalog(&self, options: &RunOptions) -> Result<Value, CliError> {
        let source = self.root.to_string_lossy().to_string();
        let root = options
            .install_dir
            .as_deref()
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .unwrap_or(&source)
            .to_owned();
        let tools = self.root.join("tools").to_string_lossy().to_string();
        let code = format!(
            "import sys, json\n\
             sys.path.insert(0, {tools:?})\n\
             import strata_mcp as m\n\
             s = m.Strata(root={root:?}, src={source:?})\n\
             print(json.dumps(m.Tools(s).strata_models(), ensure_ascii=False))"
        );
        let mut command = self.interpreter_command(options);
        let text = self
            .capture(command.args(["-c", code.as_str()]), options)
            .await?;
        let start = text.find(['{', '[']).unwrap_or(0);
        serde_json::from_str(&text[start..]).map_err(|error| CliError {
            message: format!("模型目录返回了无法解析的 JSON：{error}"),
            code: None,
        })
    }

    pub async fn profiles(&self, options: &RunOptions) -> Result<Value, CliError> {
        self.json(
            &[
                "profile".to_owned(),
                "list".to_owned(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }

    pub async fn profile_create(
        &self,
        name: &str,
        config: &str,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        self.json(
            &[
                "profile".to_owned(),
                "create".to_owned(),
                name.to_owned(),
                "--from-config".to_owned(),
                config.to_owned(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }

    pub async fn profile_use_config(
        &self,
        name: &str,
        config: &str,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        self.json(
            &[
                "profile".to_owned(),
                "use-config".to_owned(),
                name.to_owned(),
                "--from-config".to_owned(),
                config.to_owned(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }

    pub async fn profile_set(
        &self,
        name: &str,
        assignments: &[String],
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        let mut args = vec!["profile".to_owned(), "set".to_owned(), name.to_owned()];
        args.extend(assignments.iter().cloned());
        args.extend(["--output".to_owned(), "json".to_owned()]);
        self.json(&args, options).await
    }

    pub async fn runtime_status(
        &self,
        profile: &str,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        self.json(
            &[
                "runtime".to_owned(),
                "status".to_owned(),
                "--profile".to_owned(),
                profile.to_owned(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }

    pub async fn runtime_start_plan(
        &self,
        profile: &str,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        self.json(
            &[
                "runtime".to_owned(),
                "start".to_owned(),
                "--profile".to_owned(),
                profile.to_owned(),
                "--plan".to_owned(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }

    pub async fn runtime_start(
        &self,
        profile: &str,
        die_with_pid: u32,
        wait_seconds: u64,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        self.json(
            &[
                "runtime".to_owned(),
                "start".to_owned(),
                "--profile".to_owned(),
                profile.to_owned(),
                "--die-with-pid".to_owned(),
                die_with_pid.to_string(),
                "--wait".to_owned(),
                wait_seconds.to_string(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }

    pub async fn runtime_stop(
        &self,
        profile: &str,
        owner_id: Option<&str>,
        instance_id: Option<&str>,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        let mut args = vec![
            "runtime".to_owned(),
            "stop".to_owned(),
            "--profile".to_owned(),
            profile.to_owned(),
        ];
        if let Some(owner) = owner_id.filter(|value| !value.trim().is_empty()) {
            args.extend(["--if-owner-id".to_owned(), owner.to_owned()]);
        }
        if let Some(instance) = instance_id.filter(|value| !value.trim().is_empty()) {
            args.extend(["--if-instance-id".to_owned(), instance.to_owned()]);
        }
        args.extend(["--output".to_owned(), "json".to_owned()]);
        self.json(&args, options).await
    }

    pub async fn runtime_restart(
        &self,
        profile: &str,
        owner_id: Option<&str>,
        instance_id: Option<&str>,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        let mut args = vec![
            "runtime".to_owned(),
            "restart".to_owned(),
            "--profile".to_owned(),
            profile.to_owned(),
        ];
        if let Some(owner) = owner_id.filter(|value| !value.trim().is_empty()) {
            args.extend(["--if-owner-id".to_owned(), owner.to_owned()]);
        }
        if let Some(instance) = instance_id.filter(|value| !value.trim().is_empty()) {
            args.extend(["--if-instance-id".to_owned(), instance.to_owned()]);
        }
        args.extend(["--output".to_owned(), "json".to_owned()]);
        self.json(&args, options).await
    }

    pub async fn update_install(
        &self,
        options: &RunOptions,
        runtime_only: bool,
    ) -> Result<Value, CliError> {
        let mut args = vec![
            "update".to_owned(),
            "--yes".to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
        if runtime_only {
            args.push("--no-engine".to_owned());
        }
        if let Some(feed) = &options.feed {
            if !feed.trim().is_empty() {
                args.extend(["--feed".to_owned(), feed.clone()]);
            }
        }
        if let Some(dir) = &options.components_dir {
            if !dir.trim().is_empty() {
                args.extend(["--components-dir".to_owned(), dir.clone()]);
            }
        }
        self.json(&args, options).await
    }

    pub async fn update_check(&self, options: &RunOptions) -> Result<Value, CliError> {
        let mut args = vec![
            "update".to_owned(),
            "--check".to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
        if let Some(feed) = &options.feed {
            if !feed.trim().is_empty() {
                args.extend(["--feed".to_owned(), feed.clone()]);
            }
        }
        if let Some(dir) = &options.components_dir {
            args.extend(["--components-dir".to_owned(), dir.clone()]);
        }
        self.json(&args, options).await
    }

    pub async fn components_verify(
        &self,
        profile: &str,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        self.json(
            &[
                "components".to_owned(),
                "verify".to_owned(),
                "--profile".to_owned(),
                profile.to_owned(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }

    pub async fn components_use(
        &self,
        engine: &str,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        let mut args = vec![
            "components".to_owned(),
            "use".to_owned(),
            engine.to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
        if let Some(dir) = &options.components_dir {
            args.extend(["--components-dir".to_owned(), dir.clone()]);
        }
        self.json(&args, options).await
    }

    pub async fn components_rollback(&self, options: &RunOptions) -> Result<Value, CliError> {
        let mut args = vec![
            "components".to_owned(),
            "rollback".to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
        if let Some(dir) = &options.components_dir {
            args.extend(["--components-dir".to_owned(), dir.clone()]);
        }
        self.json(&args, options).await
    }

    pub async fn components_remove(
        &self,
        engine: &str,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        let mut args = vec![
            "components".to_owned(),
            "remove".to_owned(),
            engine.to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
        if let Some(dir) = &options.components_dir {
            args.extend(["--components-dir".to_owned(), dir.clone()]);
        }
        self.json(&args, options).await
    }

    /// 显式安装器的下载命令：模型文件、按需的图片编码器（`images`）与预测草稿，
    /// `--output jsonl` 逐行回报进度。
    ///
    /// 有 `setup.py` 时直接运行它（`strata install` 只是转发）：这样运行配置仍写入
    /// `STRATA_INSTALL_DIR`，同时不受部分打包布局里 `install` 目录没有安装器的影响。
    pub fn install(
        &self,
        family: &str,
        model: &str,
        images: bool,
        options: &RunOptions,
    ) -> Command {
        let setup = self.root.join("setup.py");
        let mut command = if self.script.is_some() && setup.is_file() {
            let mut command = self.interpreter_command(options);
            // Control 模式把运行配置写到 STRATA_INSTALL_DIR；安装器在桌面端不会拉取引擎，
            // 缺引擎时也应继续下载模型与预测草稿（引擎由运行时/更新流程单独安装）。
            command.env("STRATA_CONTROL_INSTALL", "1");
            command.env("STRATA_ALLOW_NO_ENGINE", "1");
            command.env_remove("STRATA_NEED_ENGINE");
            command.env("PYTHONPATH", &self.root);
            command.arg(setup);
            command.arg("--setup");
            command
        } else {
            let mut command = self.command(options);
            command.arg("install");
            command
        };
        command.args([
            "--family",
            family,
            "--model",
            model,
            "--vision",
            if images { "yes" } else { "no" },
            "--no-start",
            "--yes",
            "--output",
            "jsonl",
        ]);
        // setup.py 不读 STRATA_MODELS_DIR，只认 --models-dir；对齐 App 里配置的模型目录。
        if let Some(dir) = &options.models_dir {
            if !dir.trim().is_empty() {
                command.args(["--models-dir", dir.trim()]);
            }
        }
        command
    }

    /// 第三方仓库的自有构建：先由 App 下载文件，再用上游的
    /// `--gguf-dir/--custom-label` 通道登记；下载步骤不经过 `strata install`。
    pub fn install_custom(
        &self,
        family: &crate::third_party::Family,
        build: &crate::third_party::Build,
        dir: &std::path::Path,
        options: &RunOptions,
    ) -> Command {
        let mut command = self.install(&family.base_family, &family.base_model, true, options);
        let main = dir.join(&build.main.name).to_string_lossy().to_string();
        let mmproj = dir.join(&family.mmproj.name).to_string_lossy().to_string();
        let dir_text = dir.to_string_lossy().to_string();
        command.args([
            "--gguf-dir".to_owned(),
            dir_text,
            "--gguf-file".to_owned(),
            format!("shard1={main}"),
            "--gguf-file".to_owned(),
            format!("shard2={main}"),
            "--gguf-file".to_owned(),
            format!("mmproj={mmproj}"),
            "--custom-label".to_owned(),
            build.install_label.to_owned(),
            // 由本家族的 mtp.enabled（其次 drafters.json）决定：开着就在安装时构建 MTP 运行时。
            "--mtp".to_owned(),
            if family.drafter_enabled("mtp") {
                "on"
            } else {
                "off"
            }
            .to_owned(),
        ]);
        // 家族有独立数据目录时：预处理文件放在模型文件旁边（目录名就是 family.folder），
        // 并用一份独立的 settings 让安装器把 pack / 草稿也写进这个目录。
        // 这样安装器不会改写全局 data_dir，官方模型仍然使用原来的目录。
        if let Some(root) = family.data_root() {
            if let Some(settings) = third_party_settings(family, &root) {
                command.env("STRATA_SETTINGS_FILE", settings);
            }
            command.arg("--prepared-beside-files");
        }
        command
    }

    /// DFlash2 预测草稿的下载命令；`--if-needed` 只在当前选择确实需要且文件缺失时下载。
    pub fn drafting_fetch(
        &self,
        family: &str,
        model: &str,
        mode: &str,
        data_dir: Option<&str>,
        options: &RunOptions,
    ) -> Command {
        let mut command = self.command(options);
        command.args([
            "drafting", "fetch", "--family", family, "--model", model, "--mode", mode,
        ]);
        add_data_dir(&mut command, data_dir);
        command.args(["--if-needed", "--output", "jsonl"]);
        command
    }

    /// 只给一个已安装模型补预测草稿：用运行配置定位数据目录与模型，不重新安装模型。
    pub fn drafting_fetch_config(
        &self,
        config: &str,
        mode: &str,
        data_dir: Option<&str>,
        options: &RunOptions,
    ) -> Command {
        let mut command = self.command(options);
        command.args(["drafting", "fetch", "--config", config, "--mode", mode]);
        add_data_dir(&mut command, data_dir);
        command.args(["--if-needed", "--output", "jsonl"]);
        command
    }

    /// 查询所选草稿是否还需要下载（`strata drafting plan --output json`）。
    pub async fn drafting_plan(
        &self,
        config: Option<&str>,
        family: Option<&str>,
        model: Option<&str>,
        mode: &str,
        options: &RunOptions,
    ) -> Result<Value, CliError> {
        let mut args = vec![
            "drafting".to_owned(),
            "plan".to_owned(),
            "--mode".to_owned(),
            mode.to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
        if let Some(config) = config.map(str::trim).filter(|value| !value.is_empty()) {
            args.extend(["--config".to_owned(), config.to_owned()]);
        }
        if let Some(family) = family.map(str::trim).filter(|value| !value.is_empty()) {
            args.extend(["--family".to_owned(), family.to_owned()]);
        }
        if let Some(model) = model.map(str::trim).filter(|value| !value.is_empty()) {
            args.extend(["--model".to_owned(), model.to_owned()]);
        }
        self.json(&args, options).await
    }

    pub async fn downloads(&self, options: &RunOptions) -> Result<Value, CliError> {
        self.json(
            &[
                "downloads".to_owned(),
                "list".to_owned(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }

    pub async fn doctor(&self, options: &RunOptions) -> Result<Value, CliError> {
        self.json(
            &[
                "doctor".to_owned(),
                "--output".to_owned(),
                "json".to_owned(),
            ],
            options,
        )
        .await
    }
}

/// 命令失败时 stdout 可能是结构化 JSON；优先给出可直接读懂的错误，而不是整段原始输出。
fn json_error(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let value: Value = serde_json::from_str(&text[start..]).ok()?;
    value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
        .or_else(|| value.get("message").and_then(Value::as_str))
        .or_else(|| value.get("detail").and_then(Value::as_str))
        .map(str::to_owned)
        .filter(|message| !message.trim().is_empty())
}

fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        text.to_owned()
    } else {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &text[..end])
    }
}

/// 名称的稳定短哈希（同一次运行和下次运行一致），用于给第三方 settings 文件去重。
fn short_hash(text: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:08x}", hasher.finish() as u32)
}

/// 给草稿命令加 `--data-dir`：第三方家族指定了独立目录时，草稿文件跟着它走。
fn add_data_dir(command: &mut Command, data_dir: Option<&str>) {
    if let Some(dir) = data_dir.map(str::trim).filter(|dir| !dir.is_empty()) {
        command.args(["--data-dir", dir]);
    }
}

/// 第三方安装器的独立设置：`data_dir` 指向该家族的数据根目录。
/// 安装器会读写这个文件，全局设置（官方模型使用的 data_dir）因此保持不变。
fn third_party_settings(family: &crate::third_party::Family, root: &Path) -> Option<PathBuf> {
    let dir = crate::storage::app_dir();
    let _ = std::fs::create_dir_all(&dir);
    let name: String = family
        .family
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    // 名称清洗后可能撞车（例如 "a b" 与 "a-b"），带上家族名的短哈希保证每个家族
    // 都有自己的一份 settings，不会互相改掉 data_dir。
    let path = dir.join(format!(
        "cli-settings-{name}-{}.json",
        short_hash(&family.family)
    ));
    let install_dir = crate::model::default_portable_root().join("install");
    let value = serde_json::json!({
        "data_dir": root.to_string_lossy(),
        "installs": [install_dir.to_string_lossy()],
    });
    let bytes = serde_json::to_vec_pretty(&value).ok()?;
    match std::fs::write(&path, bytes) {
        Ok(()) => Some(path),
        Err(error) => {
            eprintln!(
                "third-party settings could not be written ({}): {error}",
                path.display()
            );
            None
        }
    }
}
