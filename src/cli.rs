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
    /// `strata-*.json` 所在目录；`models list` 用它替代 CLI 的自动发现。
    pub install_dir: Option<String>,
    /// 便携数据根目录：设置后所有 Strata 状态都落在它下面。
    pub data_root: Option<String>,
    pub proxy: Option<String>,
    pub api_key: Option<String>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(45),
            feed: None,
            components_dir: None,
            install_dir: None,
            data_root: None,
            proxy: None,
            api_key: None,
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
/// `portable_root` 指向便携数据根目录（其下应有 `components/`），优先于系统默认位置。
pub fn discover(portable_root: Option<&Path>) -> Option<Candidate> {
    let mut candidates: Vec<Candidate> = Vec::new();

    if let Ok(explicit) = std::env::var("STRATA_CLI") {
        candidates.extend(candidate_from_path(Path::new(&explicit)));
    }

    if let Some(root) = portable_root {
        candidates.extend(candidates_from_store(&root.join("components")));
        for rel in ["bin\\strata.cmd", "strata.exe"] {
            candidates.extend(candidate_from_path(&root.join(rel)));
        }
    }

    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    if !local.is_empty() {
        candidates.extend(candidates_from_store(
            &PathBuf::from(&local).join("Strata").join("components"),
        ));
        for rel in ["Strata\\bin\\strata.cmd", "Programs\\Strata\\strata.exe"] {
            candidates.extend(candidate_from_path(&PathBuf::from(&local).join(rel)));
        }
    }

    if let Some(path) = which("strata.exe").or_else(|| which("strata.cmd")) {
        candidates.extend(candidate_from_path(&path));
    }

    candidates.into_iter().next()
}

fn candidates_from_store(components: &Path) -> Vec<Candidate> {
    let mut out = Vec::new();
    let control = components.join("control");
    if let Ok(bytes) = std::fs::read(control.join("active.json")) {
        if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
            if let Some(folder) = value.get("folder").and_then(Value::as_str) {
                out.extend(candidate_from_control_root(&control.join(folder)));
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
    if !path.exists() {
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

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

impl Cli {
    pub async fn probe(candidate: Candidate) -> Option<Self> {
        let mut cli = Self {
            root: candidate.root,
            program: candidate.program,
            script: candidate.script,
            launcher: candidate.launcher,
            version: String::new(),
        };
        let text = cli
            .text(&["--version".to_owned()], &RunOptions::default())
            .await
            .ok()?;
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
        command.env_remove("STRATA_COMPONENTS_DIR");
        command.env_remove("STRATA_INSTALL_DIR");
        command.env_remove("STRATA_PROFILE_DIR");
        command.env_remove("STRATA_RUNTIME_DIR");
        command.env_remove("STRATA_SETTINGS_FILE");
        // 便携模式：把 Strata 的组件、配置、profiles、运行时和状态全部收进 data_root。
        if let Some(root) = options
            .data_root
            .as_deref()
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
        {
            let root = Path::new(root);
            command.env("STRATA_COMPONENTS_DIR", root.join("components"));
            command.env("STRATA_INSTALL_DIR", root.join("install"));
            command.env("STRATA_PROFILE_DIR", root.join("profiles"));
            command.env("STRATA_RUNTIME_DIR", root.join("runtime"));
            command.env("STRATA_SETTINGS_FILE", root.join("settings.json"));
            command.env("LOCALAPPDATA", root.join("state"));
            // Strata 的 connections / run-defaults.json 在 %APPDATA%\Strata 下。
            command.env("APPDATA", root.join("roaming"));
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

    pub async fn update_install(&self, options: &RunOptions) -> Result<Value, CliError> {
        let mut args = vec![
            "update".to_owned(),
            "--yes".to_owned(),
            "--output".to_owned(),
            "json".to_owned(),
        ];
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
