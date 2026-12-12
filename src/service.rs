//! 上游内容映射：模型列表 → 配置，引擎列表 → 视图，配置 → 私有 run config 副本。

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::cli::{Cli, CliError, RunOptions};
use crate::model::{
    ArgPair, CatalogFamily, CatalogSize, DiscoveredModel, DraftPlan, Drafting, EngineFamily,
    EngineState, EngineVersion, Profile, Scope, profile_id_for,
};
use crate::storage;

/// 额外启动参数不能覆盖应用管理的运行字段、实例归属或生命周期参数。
/// 界面校验与写运行配置共用这一份名单，避免“保存通过、启动时被悄悄丢掉”。
const RESERVED_ARGS: &[&str] = &[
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
    "--vision",
    "--mmproj",
    "--draft-model",
    "--mtp",
];

/// 不区分大小写判断一个 `--flag` 是否为应用保留参数。
pub fn is_reserved_arg(flag: &str) -> bool {
    let flag = flag.trim().to_ascii_lowercase();
    RESERVED_ARGS.contains(&flag.as_str())
}

/// Qwen4-35B-A3B 的训练上下文。上下文超过它时上游 setup 会写
/// `--rope-scaling yarn --rope-scale <ctx / 262144>`，否则引擎启动时会警告
/// "past the model's trained context ... and no rope scaling is active"。
const QWEN4_TRAINED_CONTEXT: u64 = 262_144;

/// 运行配置是否属于 Qwen4-35B-A3B 家族（官方 UD-Q4_K_XL 与第三方构建共用 `qwen4exp_*`）。
fn config_is_qwen4(config: &Value) -> bool {
    let arch = config
        .get("arch")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let name = config
        .get("model_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    arch.starts_with("qwen4") || name.starts_with("qwen4-35b-a3b")
}

/// 把表单里的额外参数合并进已有的 `user_args`：表单管理的 flag 覆盖，其余（例如从上游
/// 承接来的手工参数）保留，同一个 flag 只留一份。
fn merge_user_args(existing: &[Value], managed: Vec<Vec<Value>>) -> Vec<Value> {
    let managed_flags: std::collections::HashSet<&str> = managed
        .iter()
        .filter_map(|group| group.first().and_then(Value::as_str))
        .collect();
    let mut out = Vec::new();
    let mut skip = false;
    for item in existing {
        if let Some(text) = item.as_str()
            && text.starts_with("--")
        {
            skip = managed_flags.contains(text);
        }
        if !skip {
            out.push(item.clone());
        }
    }
    for group in managed {
        out.extend(group);
    }
    out
}

/// 把 Qwen4 的 RoPE 扩展对齐到当前上下文：超过 262144 时补 yarn 和倍数，
/// 回到训练长度以内时去掉（配置由源文件重写，不能残留上一次的高上下文参数）。
/// 额外启动参数随后覆盖，用户显式写的 `--rope-scaling` / `--rope-scale` 仍然优先。
fn apply_qwen4_rope_scaling(args: &mut Vec<Value>, context_tokens: u64) {
    remove_arg(args, "--rope-scaling");
    remove_arg(args, "--rope-scale");
    if context_tokens <= QWEN4_TRAINED_CONTEXT {
        return;
    }
    let factor = context_tokens as f64 / QWEN4_TRAINED_CONTEXT as f64;
    let text = if factor.fract() == 0.0 {
        (factor as u64).to_string()
    } else {
        format!("{factor}")
    };
    set_arg(args, "--rope-scaling", "yarn");
    set_arg(args, "--rope-scale", &text);
}

#[derive(Debug, Clone, Default)]
pub struct RuntimeInfo {
    pub state: String,
    pub phase: String,
    pub api_url: Option<String>,
    pub instance_id: String,
    pub owner_id: String,
    pub model_state: String,
    pub generation_ready: bool,
    pub host_pid: u64,
    pub child_pid: u64,
    pub error: Option<String>,
    pub api_identity_verified: bool,
}

impl RuntimeInfo {
    pub fn loaded_or_ready(&self) -> bool {
        self.state == "ready"
            || self.generation_ready
            || self.model_state == "ready"
            || self.api_identity_verified
    }
}

static _OLD_RUNTIME_INFO: () = ();

pub fn parse_runtime(value: &Value) -> RuntimeInfo {
    let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or(if ok { "unknown" } else { "stopped" })
        .to_owned();
    let error = value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
        .map(str::to_owned)
        .filter(|message| !message.trim().is_empty())
        .or_else(|| {
            // 结构化的失败结果可能只给出 state=failed；不要把它当成“运行但未就绪”。
            (state == "failed").then(|| {
                value
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| "启动失败".to_owned())
            })
        });

    RuntimeInfo {
        state,
        phase: value
            .get("phase")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        api_url: value
            .get("api_url")
            .and_then(Value::as_str)
            .map(str::to_owned),
        instance_id: value
            .get("instance_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        owner_id: value
            .get("owner_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        model_state: value
            .get("model_state")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        generation_ready: value
            .get("generation_ready")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        host_pid: value.get("host_pid").and_then(Value::as_u64).unwrap_or(0),
        child_pid: value.get("child_pid").and_then(Value::as_u64).unwrap_or(0),
        error,
        api_identity_verified: value
            .get("api_identity_verified")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

pub fn discovered_models(value: &Value) -> Vec<DiscoveredModel> {
    let mut out = Vec::new();
    let Some(models) = value.get("models").and_then(Value::as_array) else {
        return out;
    };

    for model in models {
        let id = model
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let name = model
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_owned();
        let source_config = model
            .get("source_config")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let context_tokens = model
            .get("context_tokens")
            .and_then(Value::as_u64)
            .map(|value| value as u32);
        let config = read_config(Path::new(&source_config)).unwrap_or(Value::Null);
        let context_tokens = context_tokens.or_else(|| config_context(&config));

        out.push(DiscoveredModel {
            id,
            name,
            source_config,
            context_tokens,
            aliases: config_aliases(&config),
            drafting: config_drafting(&config),
            images: config_images(&config),
            vision_gpu: config_vision_gpu(&config),
            model_id: config_string(&config, "model_name"),
            engine_component: config_engine_component(&config),
            custom: model
                .get("custom")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            base_family: model
                .get("base_family")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            base_model: model
                .get("base_model")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            custom_bytes: model.get("custom_bytes").and_then(Value::as_u64),
        });
    }

    out
}

/// 自有构建的展示说明：`qwen4-35b-a3b · UD-Q4_K_XL`，缺项时只用有的那一项。
pub fn custom_base_label(family: &str, model: &str) -> String {
    match (family.trim(), model.trim()) {
        ("", "") => String::new(),
        (family, "") => family.to_owned(),
        ("", model) => model.to_owned(),
        (family, model) => format!("{family} · {model}"),
    }
}

pub fn catalog_families(value: &Value) -> Vec<CatalogFamily> {
    let mut flash = CatalogFamily {
        family: "qwen3.8".to_owned(),
        title: "Qwen3.8-Flash-Next".to_owned(),
        sizes: Vec::new(),
    };
    let mut qwen36 = CatalogFamily {
        family: "qwen3.6".to_owned(),
        title: "Qwen3.6-35B-A3B".to_owned(),
        sizes: Vec::new(),
    };
    let mut others: Vec<CatalogFamily> = Vec::new();

    let Some(families) = value.get("families").and_then(Value::as_array) else {
        return Vec::new();
    };

    for family in families {
        let key = family
            .get("family")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let title = family
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or(&key)
            .to_owned();
        if title.trim().is_empty() {
            continue;
        }
        let lower = format!("{key} {title}").to_ascii_lowercase();
        let native = matches!(
            key.as_str(),
            "hy4-flash" | "inkling-2-mini" | "ling-3.2-air" | "qwen4-35b-a3b"
        );
        let ornith = key == "ornith" || lower.contains("ornith");
        // 与 Strata 桌面端 `officialCatalogModels` 相同的展示分组：
        // Qwen3.8 系列（qwen/swift/coder/unsloth/gyro/nvfp4）合成一个入口，
        // Ornith 归入 Qwen3.6，Hy4/Inkling/Ling/Qwen4 各自独立。
        let is36 = !native
            && (lower.contains("qwen3.6")
                || lower.contains("35b-a3b")
                || lower.contains("35b_a3b")
                || lower.contains("35b a3b"));
        let is38 = !native
            && (matches!(
                key.as_str(),
                "qwen" | "swift" | "coder" | "unsloth" | "gyro"
            ) || lower.contains("qwen3.8")
                || lower.contains("flash-next")
                || lower.contains("flash next")
                || lower.contains("flashnext"));
        let edition = match key.as_str() {
            "swift" => "Swift 1.5",
            "coder" => "Coder",
            "unsloth" => "Unsloth",
            "gyro" => "Gyro",
            "ornith" => "Ornith",
            _ => "",
        };

        let mut sizes = Vec::new();
        if let Some(items) = family.get("sizes").and_then(Value::as_array) {
            for size in items {
                let id = size
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let model = size
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or(&id)
                    .to_owned();
                if model.trim().is_empty() {
                    continue;
                }
                let label = if edition.is_empty() || model.eq_ignore_ascii_case(edition) {
                    model.clone()
                } else {
                    format!("{edition} · {model}")
                };
                sizes.push(CatalogSize {
                    id,
                    label,
                    installed: size
                        .get("installed")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    family: key.clone(),
                    model,
                    images: size
                        .get("images")
                        .or_else(|| family.get("images"))
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    third_party: None,
                });
            }
        }
        if sizes.is_empty() {
            continue;
        }

        if ornith || is36 {
            qwen36.sizes.extend(sizes);
        } else if is38 {
            flash.sizes.extend(sizes);
        } else if let Some(group) = others.iter_mut().find(|group| group.family == key) {
            group.sizes.extend(sizes);
        } else {
            others.push(CatalogFamily {
                family: key,
                title,
                sizes,
            });
        }
    }

    // Qwen3.6：UD-Q4_K_XL 优先，Ornith 版本排在最后（与桌面端 orderQwen36Sizes 一致）。
    qwen36.sizes.sort_by_key(|size| {
        if size.label.contains("UD-Q4_K_XL") {
            0
        } else if size.label.starts_with("Ornith") {
            2
        } else {
            1
        }
    });

    let mut out = vec![flash, qwen36];
    out.extend(others);
    out.retain(|group| !group.sizes.is_empty());
    // 第三方仓库：追加在官方家族之后；下载后按自有构建登记（不进入上游安装器）。
    out.extend(crate::third_party::families().iter().map(|family| {
        CatalogFamily {
            family: family.family.clone(),
            title: family.title.clone(),
            sizes: family
                .builds
                .iter()
                .map(|build| CatalogSize {
                    id: build.id.clone(),
                    label: build.label.clone(),
                    installed: false,
                    family: family.base_family.clone(),
                    model: family.base_model.clone(),
                    images: true,
                    third_party: Some(build.id.clone()),
                })
                .collect(),
        }
    }));
    out
}

pub fn profiles_from_models<'a>(
    models: impl IntoIterator<Item = &'a DiscoveredModel>,
) -> Vec<Profile> {
    models
        .into_iter()
        .enumerate()
        .map(|(index, model)| {
            let model_id = if model.model_id.is_empty() {
                model.id.clone()
            } else {
                model.model_id.clone()
            };

            Profile {
                id: index as u64 + 1,
                name: if model.custom {
                    model.name.clone()
                } else {
                    model.id.clone()
                },
                model: model_display_name(&model.name),
                quant: quant_for_name(&model.name),
                context: model
                    .context_tokens
                    .map(|tokens| (tokens / 1024).max(1))
                    .unwrap_or(32),
                parallel: "1".to_owned(),
                aliases: model.aliases.clone(),
                drafting: model.drafting,
                images: model.images,
                vision_gpu: model.vision_gpu,
                scope: Scope::Local,
                port: crate::model::default_port(index as u64),
                // 不从上游安装记录导出 Key（设计 §7.2）；Key 只由用户在本应用中设置。
                api_key: String::new(),
                key_dirty: false,
                user_args: Vec::new(),
                dirty: false,
                missing: false,
                source_config: Some(model.source_config.clone()),
                local_path: None,
                cli_profile: profile_id_for(&model.id),
                model_id,
                engine_component: model.engine_component.clone(),
                custom: model.custom,
                custom_base: if model.custom {
                    custom_base_label(&model.base_family, &model.base_model)
                } else {
                    String::new()
                },
            }
        })
        .collect()
}

pub fn engine_families(value: &Value) -> Vec<EngineFamily> {
    let mut out = Vec::new();
    let Some(families) = value.get("families").and_then(Value::as_array) else {
        return out;
    };

    for family in families {
        let family_id = family
            .get("family")
            .and_then(Value::as_str)
            .unwrap_or("engine")
            .to_owned();
        let title = family
            .get("title")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if family_id == "qwen" {
                    "Qwen 及通用模型".to_owned()
                } else {
                    family_id.trim_start_matches("shape:").to_owned()
                }
            });

        let mut versions = Vec::new();
        let mut badge = None;
        let mut total_bytes = 0.0;
        let mut installed = 0usize;

        if let Some(engines) = family.get("engines").and_then(Value::as_array) {
            for engine in engines {
                let active = engine
                    .get("active")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let version = engine
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let backend = engine
                    .get("backend")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let variant = engine
                    .get("variant")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let bytes = engine.get("bytes").and_then(Value::as_u64).unwrap_or(0) as f64;
                total_bytes += bytes;
                installed += 1;

                if active {
                    badge = Some(format!(
                        "已激活 · v{version}{}",
                        if backend.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", backend.to_ascii_uppercase())
                        }
                    ));
                }

                let note = if engine
                    .get("running")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || active
                {
                    "当前正在使用 · 签名与文件校验通过 · 正在使用的引擎不可删除".to_owned()
                } else if !engine
                    .get("can_delete")
                    .and_then(Value::as_bool)
                    .unwrap_or(true)
                {
                    "当前不可删除；请先切换到其他版本".to_owned()
                } else if engine
                    .get("can_use")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    "可切换至此版本".to_owned()
                } else {
                    "已安装".to_owned()
                };

                versions.push(EngineVersion {
                    raw: engine
                        .get("folder")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| version.clone()),
                    version: format!(
                        "v{version}{}",
                        if variant.is_empty() {
                            String::new()
                        } else {
                            format!(" · {variant}")
                        }
                    ),
                    state: if active {
                        EngineState::Active
                    } else {
                        EngineState::Retained
                    },
                    detail: format!(
                        "{} · {}",
                        backend.to_ascii_uppercase(),
                        engine
                            .get("platform")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                    ),
                    note,
                    size: format_gb(bytes),
                });
            }
        }

        versions.sort_by(|a, b| b.version.cmp(&a.version));

        out.push(EngineFamily {
            name: title.clone(),
            component: if family_id == "qwen" {
                "strata-engine".to_owned()
            } else {
                format!(
                    "strata-{}",
                    family_id.trim_start_matches("shape:").replace('_', "-")
                )
            },
            description: family
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    format!(
                        "组件目录 {} · {installed} 个已安装版本 · 合计 {}",
                        value
                            .get("components_dir")
                            .and_then(Value::as_str)
                            .unwrap_or("—"),
                        format_gb(total_bytes)
                    )
                }),
            badge,
            versions,
            used_by: 0,
            shared: family_id == "qwen",
        });
    }

    out
}

pub fn write_run_config(profile: &Profile, models_root: Option<&Path>) -> Result<PathBuf, String> {
    let Some(source) = &profile.source_config else {
        return Err("此配置尚未绑定模型运行配置".to_owned());
    };
    let mut config =
        read_config(Path::new(source)).ok_or_else(|| format!("无法读取模型运行配置：{source}"))?;
    // 上游安装记录里的模型路径是写入时的绝对路径。默认模型目录变更或用户移动过
    // 模型后，这些路径可能已经失效；启动前按当前模型目录重新定位。
    if let Some(root) = models_root {
        repair_model_paths(&mut config, root);
    }
    let has_vision = has_vision_section(&config);
    let qwen4 = config_is_qwen4(&config);
    let Some(object) = config.as_object_mut() else {
        return Err("模型运行配置不是 JSON 对象".to_owned());
    };

    if let Ok(port) = profile.port.trim().parse::<u64>() {
        object.insert("port".to_owned(), Value::from(port));
    }

    let aliases: Vec<Value> = profile
        .aliases
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| Value::from(value.to_owned()))
        .collect();
    object.insert("aliases".to_owned(), Value::Array(aliases));

    // 凭据只存 Windows Credential Manager，并经 STRATA_API_KEY 传给自有实例；
    // 运行配置副本中绝不写入明文 Key。
    object.remove("api_key");
    object.remove("api_keys");

    match profile.drafting {
        // Auto 表示交给引擎决定：不能把源配置里的历史选择继续带进来。
        Drafting::Auto => {
            object.remove("drafting");
        }
        Drafting::Mtp => {
            object.insert("drafting".to_owned(), Value::from("mtp"));
        }
        Drafting::DFlash => {
            object.insert("drafting".to_owned(), Value::from("dflash2"));
        }
        Drafting::Off => {
            object.insert("drafting".to_owned(), Value::from("off"));
        }
    }

    // 与上游桌面端同一开关：关闭时服务端不会启动图片编码器，也不会带 --vision。
    // vision 段与历史参数保留，重新开启时无需再次下载；纯文本配置不写这个键。
    if has_vision {
        object.insert("ui_vision_enabled".to_owned(), Value::Bool(profile.images));
        if let Some(vision) = object.get_mut("vision").and_then(Value::as_object_mut) {
            vision.insert("gpu".to_owned(), Value::Bool(profile.vision_gpu));
        }
        object.insert(
            "ui_vision_device".to_owned(),
            Value::from(if profile.vision_gpu { "gpu" } else { "cpu" }),
        );
    }

    object.insert("ui_context_chosen".to_owned(), Value::Bool(true));
    let context_tokens = profile.context.saturating_mul(1024).max(1024);
    let mut args = object
        .get("args")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    set_arg(&mut args, "--max-context", &context_tokens.to_string());
    if qwen4 {
        apply_qwen4_rope_scaling(&mut args, u64::from(context_tokens));
    }
    let existing_user_args = object
        .get("user_args")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut managed_user_args = Vec::new();
    for arg in &profile.user_args {
        let key = arg.key.trim();
        if key.is_empty() || !key.starts_with("--") || is_reserved_arg(key) {
            continue;
        }
        let mut group = vec![Value::from(key.to_owned())];
        if !arg.value.trim().is_empty() {
            group.push(Value::from(arg.value.trim().to_owned()));
        }
        remove_arg(&mut args, key);
        args.extend(group.iter().cloned());
        managed_user_args.push(group);
    }
    // 与上游 `user_args.stamp()` 一致：UI 自己写入的改动也要记进 user_args / args_written，
    // 否则下次 setup 会把“上下文/预留显存”当成手工改动，或把参数当历史残留丢掉。
    let merged_user_args = merge_user_args(&existing_user_args, managed_user_args);
    if merged_user_args.is_empty() {
        object.remove("user_args");
    } else {
        object.insert("user_args".to_owned(), Value::Array(merged_user_args));
    }
    object.insert("args_written".to_owned(), Value::Array(args.clone()));
    object.insert("args".to_owned(), Value::Array(args));

    let path = storage::run_config_path(&profile.cli_profile);
    storage::write_json_atomic(&path, &config).map_err(|error| error.to_string())?;
    Ok(path)
}

pub async fn sync_profile(
    cli: &Cli,
    profile: &Profile,
    options: &RunOptions,
) -> Result<(), CliError> {
    if profile.cli_profile.trim().is_empty() {
        return Err(CliError {
            message: "配置没有 CLI profile 标识".to_owned(),
            code: None,
        });
    }

    let config = write_run_config(profile, options.models_dir.as_deref().map(Path::new)).map_err(
        |message| CliError {
            message,
            code: None,
        },
    )?;
    let config = config.to_string_lossy().to_string();

    let profiles = cli.profiles(options).await?;
    let exists = profiles
        .get("profiles")
        .and_then(Value::as_array)
        .map(|items| {
            items.iter().any(|item| {
                item.get("id").and_then(Value::as_str) == Some(profile.cli_profile.as_str())
            })
        })
        .unwrap_or(false);

    if exists {
        cli.profile_use_config(&profile.cli_profile, &config, options)
            .await?;
    } else {
        cli.profile_create(&profile.cli_profile, &config, options)
            .await?;
    }

    // 对外端口是配置里的端口，由桌面端的前置网关监听；CLI 自己绑 0（随机端口），
    // 实际端口从运行时状态的 api_url 读回。CLI 只监听回环，局域网由网关按配置暴露。
    let mut assignments = vec!["host=127.0.0.1".to_owned(), "port=0".to_owned()];
    if let Ok(parallel) = profile.parallel.trim().parse::<u16>() {
        assignments.push(format!("parallel={parallel}"));
    }
    cli.profile_set(&profile.cli_profile, &assignments, options)
        .await?;

    Ok(())
}

pub fn read_api_key(profile: &Profile) -> String {
    profile.api_key.clone()
}

pub fn read_config(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice(bytes).ok()
}

/// 把运行配置里失效的模型绝对路径重新落到当前模型目录。
/// 只处理 `args` 和 `vision` 中的路径；仍然存在的路径（包括外部模型目录）保持不动。
fn repair_model_paths(config: &mut Value, models_root: &Path) {
    if let Some(args) = config.get_mut("args").and_then(Value::as_array_mut) {
        for arg in args {
            repair_path_value(arg, models_root);
        }
    }
    if let Some(vision) = config.get_mut("vision").and_then(Value::as_object_mut) {
        for key in ["mmproj", "model"] {
            if let Some(value) = vision.get_mut(key) {
                repair_path_value(value, models_root);
            }
        }
    }
}

fn repair_path_value(value: &mut Value, models_root: &Path) {
    let Some(text) = value.as_str() else {
        return;
    };
    let path = Path::new(text);
    if path.is_absolute() && !path.exists() {
        if let Some(suffix) = model_relative_suffix(path) {
            let candidate = models_root.join(suffix);
            if candidate.is_file() {
                *value = Value::from(candidate.to_string_lossy().into_owned());
            }
        }
    }
}

/// 取 `…\models\` 之后的部分，用来把旧绝对路径映射到当前模型目录。
fn model_relative_suffix(path: &Path) -> Option<PathBuf> {
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for component in path.components().rev() {
        match component {
            std::path::Component::Normal(part) => {
                if part.eq_ignore_ascii_case("models") {
                    return if parts.is_empty() {
                        None
                    } else {
                        Some(parts.iter().rev().collect())
                    };
                }
                parts.push(part.to_os_string());
            }
            _ => break,
        }
    }
    None
}

fn config_string(config: &Value, key: &str) -> String {
    config
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn config_aliases(config: &Value) -> String {
    config
        .get("aliases")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

/// 运行配置是否写入了图片编码器（vision 段或 --vision / --vision-shard 参数）。
fn has_vision_section(config: &Value) -> bool {
    if config.get("vision").is_some_and(|value| !value.is_null()) {
        return true;
    }
    config
        .get("args")
        .and_then(Value::as_array)
        .is_some_and(|args| {
            args.iter()
                .any(|arg| matches!(arg.as_str(), Some("--vision" | "--vision-shard")))
        })
}

/// 运行配置当前是否启用了图片输入：显式关闭优先，其次看是否写入了图片编码器。
fn config_images(config: &Value) -> bool {
    config.get("ui_vision_enabled") != Some(&Value::Bool(false)) && has_vision_section(config)
}

/// 图片编码器设备：界面显式保存过就按保存值，否则默认 GPU。
fn config_vision_gpu(config: &Value) -> bool {
    match config.get("ui_vision_device").and_then(Value::as_str) {
        Some("cpu") => false,
        Some("gpu") => true,
        _ => true,
    }
}

/// 解析 `strata drafting plan --output json` 的结果。
pub fn draft_plan(value: &Value) -> DraftPlan {
    let field = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let mut text = field("text");
    if text.is_empty() {
        text = field("line");
    }
    DraftPlan {
        needed: value
            .get("needed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        ready: value.get("ready").and_then(Value::as_bool).unwrap_or(false),
        serves: value.get("serves").and_then(Value::as_bool).unwrap_or(true),
        mtp_needed: value
            .get("mtp_needed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        gb: value.get("gb").and_then(Value::as_f64).unwrap_or(0.0),
        drafter: field("drafter"),
        choice: field("choice"),
        text,
        note: field("note"),
    }
}

fn config_drafting(config: &Value) -> Drafting {
    match config
        .get("drafting")
        .and_then(Value::as_str)
        .unwrap_or("auto")
        .to_ascii_lowercase()
        .as_str()
    {
        "off" => Drafting::Off,
        "mtp" => Drafting::Mtp,
        "dflash2" => Drafting::DFlash,
        _ => Drafting::Auto,
    }
}

fn config_engine_component(config: &Value) -> String {
    config
        .get("exe")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .strip_prefix("component:")
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn config_context(config: &Value) -> Option<u32> {
    let args = config.get("args")?.as_array()?;
    let index = args
        .iter()
        .position(|value| value.as_str() == Some("--max-context"))?;
    args.get(index + 1)?.as_str()?.parse::<u32>().ok()
}

fn set_arg(args: &mut Vec<Value>, flag: &str, value: &str) {
    if let Some(index) = args.iter().position(|item| item.as_str() == Some(flag)) {
        let has_value = args
            .get(index + 1)
            .and_then(Value::as_str)
            .is_some_and(|next| !next.starts_with("--"));
        if has_value {
            args[index + 1] = Value::from(value.to_owned());
        } else {
            args.insert(index + 1, Value::from(value.to_owned()));
        }
    } else {
        args.push(Value::from(flag.to_owned()));
        args.push(Value::from(value.to_owned()));
    }
}

fn remove_arg(args: &mut Vec<Value>, flag: &str) {
    while let Some(index) = args.iter().position(|item| item.as_str() == Some(flag)) {
        args.remove(index);
        if let Some(next) = args.get(index) {
            if !next.as_str().is_some_and(|value| value.starts_with("--")) {
                args.remove(index);
            }
        }
    }
}

/// 比较两个运行配置路径是否指向同一文件（Windows 路径大小写与分隔符不敏感）。
pub fn same_source(a: &str, b: &str) -> bool {
    source_key(a) == source_key(b)
}

/// 路径比较用的规范键：统一分隔符，Windows 下忽略大小写。
pub fn source_key(path: &str) -> String {
    let normalized = path.trim().replace('/', "\\");
    if cfg!(windows) {
        normalized.to_ascii_lowercase()
    } else {
        normalized
    }
}

pub fn quant_for_name(name: &str) -> String {
    let quant = split_model_name(name).1;
    if quant.is_empty() {
        "—".to_owned()
    } else {
        quant
    }
}

/// 模型展示名（去掉量化后缀并做大小写规整）。
/// `qwen3.8-flash-next-iq3_s` → `Qwen3.8-Flash-Next`
pub fn model_display_name(name: &str) -> String {
    split_model_name(name).0
}

/// `strata` 的 `model_name` 通常把量化写进名字里；这里拆成「模型名 + 量化标签」。
/// `qwen3.8-flash-next-iq3_s` → (`Qwen3.8-Flash-Next`, `IQ3_S`)
/// `qwen4-35b-a3b-ud-q4_k_xl` → (`Qwen4-35B-A3B`, `UD-Q4_K_XL`)
pub fn split_model_name(name: &str) -> (String, String) {
    if !name.is_ascii() {
        return (name.to_owned(), String::new());
    }
    let tokens = name_tokens(name);
    let mut quant_start = None;
    for (index, (_, _, token)) in tokens.iter().enumerate() {
        if is_quant_token(token) {
            // Unsloth 的 UD 前缀属于量化标签，不能留在模型名里。
            let start = if index > 0 && tokens[index - 1].2.eq_ignore_ascii_case("ud") {
                index - 1
            } else {
                index
            };
            quant_start = Some(start);
            break;
        }
    }
    let Some(start) = quant_start else {
        return (humanize_model_name(name), String::new());
    };

    let display =
        humanize_model_name(name[..tokens[start].0].trim_end_matches(['-', '_', '.', ' ']));
    let parts: Vec<String> = tokens[start..]
        .iter()
        .map(|(_, _, token)| token.to_ascii_uppercase())
        .collect();
    let quant = if parts.first().is_some_and(|first| first == "UD") && parts.len() > 1 {
        format!("{}-{}", parts[0], parts[1..].join("_"))
    } else {
        parts.join("_")
    };
    (display, quant)
}

fn name_tokens(name: &str) -> Vec<(usize, usize, &str)> {
    let mut tokens = Vec::new();
    let bytes = name.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        while index < bytes.len() && matches!(bytes[index], b'-' | b'_' | b' ' | b'.') {
            index += 1;
        }
        let start = index;
        while index < bytes.len() && !matches!(bytes[index], b'-' | b'_' | b' ' | b'.') {
            index += 1;
        }
        if start < index {
            tokens.push((start, index, &name[start..index]));
        }
    }
    tokens
}

fn is_quant_token(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    if lower.is_empty() || lower.starts_with("qwen") {
        return false;
    }
    lower.starts_with("iq")
        || (lower.starts_with('q') && lower.chars().nth(1).is_some_and(|ch| ch.is_ascii_digit()))
        || lower == "f16"
        || lower.starts_with("bf16")
}

fn humanize_model_name(raw: &str) -> String {
    let mut out = String::new();
    let mut capitalize = true;
    for ch in raw.chars() {
        if ch == '-' || ch == '_' || ch == ' ' {
            if !out.ends_with('-') {
                out.push('-');
            }
            capitalize = true;
        } else if ch == '.' {
            out.push('.');
            capitalize = false;
        } else {
            if capitalize && ch.is_ascii_alphabetic() {
                out.push(ch.to_ascii_uppercase());
            } else {
                out.push(ch);
            }
            capitalize = ch.is_ascii_digit();
        }
    }
    out
}

fn format_gb(bytes: f64) -> String {
    let gb = bytes / 1024.0 / 1024.0 / 1024.0;
    if gb >= 0.1 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes / 1024.0 / 1024.0)
    }
}

/// 读取官方应用 ready 文件，用于展示外部实例（只读）。
pub fn external_ready() -> Option<(String, String)> {
    let local = std::env::var("LOCALAPPDATA").ok()?;
    let dir = PathBuf::from(local).join("Strata").join("runtime");
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        else {
            continue;
        };
        if !name.ends_with(".ready.json") {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        if value.get("api_state").and_then(Value::as_str) == Some("ready") {
            let Some(url) = value.get("api_url").and_then(Value::as_str) else {
                continue;
            };
            if !endpoint_reachable(url) {
                continue;
            }
            let model = value.get("model_id").and_then(Value::as_str).unwrap_or("");
            return Some((url.to_owned(), model.to_owned()));
        }
    }
    None
}

/// 就绪文件可能残留在磁盘上；先确认端点仍然接受连接，避免把陈旧文件当成外部实例。
fn endpoint_reachable(url: &str) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};

    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let default_port = if url.starts_with("https://") { 443 } else { 80 };
    let target = if authority.contains(':') {
        authority.to_owned()
    } else {
        format!("{authority}:{default_port}")
    };
    let Ok(mut addresses) = target.to_socket_addrs() else {
        return false;
    };
    addresses.any(|address| {
        TcpStream::connect_timeout(&address, std::time::Duration::from_millis(250)).is_ok()
    })
}

/// 将引擎 JSON 中的 `why_not` 等错误信息提取为一行说明。
pub fn engine_error(value: &Value) -> Option<String> {
    value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
        .map(str::to_owned)
        .filter(|message| !message.trim().is_empty())
}

/// 生成一个空配置，用于没有模型时的默认展示。
pub fn blank_profile(index: u64) -> Profile {
    Profile {
        id: index,
        name: format!("profile-{index}"),
        model: "未选择模型".to_owned(),
        quant: "—".to_owned(),
        context: 8,
        parallel: "1".to_owned(),
        aliases: String::new(),
        drafting: Drafting::Auto,
        images: true,
        vision_gpu: true,
        scope: Scope::Local,
        port: crate::model::default_port(index),
        api_key: String::new(),
        key_dirty: false,
        user_args: Vec::new(),
        dirty: false,
        missing: true,
        source_config: None,
        local_path: None,
        cli_profile: String::new(),
        model_id: String::new(),
        engine_component: String::new(),
        custom: false,
        custom_base: String::new(),
    }
}

/// 合并键值对参数到配置副本（供未来设置页使用）。
pub fn args_from_pairs(pairs: &[ArgPair]) -> Map<String, Value> {
    let mut out = Map::new();
    for pair in pairs {
        out.insert(pair.key.clone(), Value::from(pair.value.clone()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_runtime_phase() {
        let value = serde_json::json!({
            "ok": true,
            "state": "starting",
            "phase": "loading"
        });
        let info = parse_runtime(&value);
        assert_eq!(info.state, "starting");
        assert_eq!(info.phase, "loading");
    }

    #[test]
    fn parses_draft_plan_status() {
        let value = serde_json::json!({
            "ok": true,
            "needed": true,
            "ready": false,
            "serves": true,
            "mtp_needed": false,
            "gb": 0.79,
            "drafter": "off",
            "choice": "dflash2",
            "text": "The DFlash2 drafter is 0.79 GB to download.",
            "note": "no drafter is downloaded yet"
        });
        let plan = draft_plan(&value);
        assert!(plan.needed);
        assert!(!plan.ready);
        assert!(plan.serves);
        assert!(plan.blocks_start());
        assert_eq!(plan.drafter, "off");
        assert_eq!(plan.choice, "dflash2");
        assert_eq!(plan.gb, 0.79);
        assert!(plan.text.contains("0.79 GB"));

        let ready = draft_plan(&serde_json::json!({
            "ok": true, "needed": false, "ready": true, "serves": true
        }));
        assert!(!ready.needed);
        assert!(ready.ready);
        assert!(!ready.blocks_start());
        // 缺字段时 serves 按 true 处理，避免把未知硬件误判成不可用。
        assert!(ready.serves);
    }

    #[test]
    fn catalog_groups_variants_like_strata() {
        let value = serde_json::json!({
            "families": [
                {"family": "qwen", "title": "Qwen3.8-Flash-Next", "sizes": [
                    {"id": "iq3_s", "model": "IQ3_S", "installed": true}
                ]},
                {"family": "swift", "title": "Swift 1.5", "sizes": [
                    {"id": "swift-iq3_s", "model": "IQ3_S", "installed": false}
                ]},
                {"family": "ornith", "title": "Ornith-1.5-35B-A3B", "sizes": [
                    {"id": "ornith-1.5-35b-a3b-q4_k_m", "model": "Q4_K_M", "installed": false}
                ]},
                {"family": "qwen36", "title": "Qwen3.6-35B-A3B", "sizes": [
                    {"id": "qwen36-q8_0", "model": "Q8_0", "installed": false},
                    {"id": "qwen36-ud-q4_k_xl", "model": "UD-Q4_K_XL", "installed": false}
                ]},
                {"family": "hy4-flash", "title": "Tencent Hy4-Flash", "sizes": [
                    {"id": "hy4-flash-sq-64", "model": "SQ-64", "installed": false}
                ]},
                {"family": "qwen4-35b-a3b", "title": "Qwen Qwen4-35B-A3B", "sizes": [
                    {"id": "qwen4-35b-a3b-ud-q4_k_xl", "model": "UD-Q4_K_XL", "installed": true, "images": false}
                ]}
            ]
        });
        let families = catalog_families(&value);
        assert_eq!(families.len(), 5);
        assert_eq!(families[0].title, "Qwen3.8-Flash-Next");
        assert_eq!(families[0].sizes.len(), 2);
        assert_eq!(families[0].sizes[1].label, "Swift 1.5 · IQ3_S");
        assert_eq!(families[1].title, "Qwen3.6-35B-A3B");
        assert_eq!(families[1].sizes.len(), 3);
        assert_eq!(families[1].sizes[0].label, "UD-Q4_K_XL");
        assert_eq!(families[1].sizes[2].label, "Ornith · Q4_K_M");
        assert_eq!(families[2].title, "Tencent Hy4-Flash");
        assert_eq!(families[3].title, "Qwen Qwen4-35B-A3B");
        // 目录没写 images 时按支持图片处理；写了 false 的量化要如实反映。
        assert!(families[0].sizes[0].images);
        assert!(!families[3].sizes[0].images);
        // 第三方仓库追加在官方家族之后，并带上自有构建的下载标记。
        let third_party = crate::third_party::families();
        assert_eq!(families.len(), 4 + third_party.len());
        for (index, family) in third_party.iter().enumerate() {
            assert_eq!(families[4 + index].title, family.title);
            assert!(
                families[4 + index]
                    .sizes
                    .iter()
                    .all(|size| size.third_party.is_some())
            );
        }
    }

    #[test]
    fn images_follow_the_run_config() {
        assert!(config_images(&serde_json::json!({
            "vision": {"mmproj": "mmproj.gguf"}
        })));
        assert!(config_images(&serde_json::json!({
            "args": ["--vision", "vision.strata"]
        })));
        assert!(!config_images(&serde_json::json!({
            "vision": {"mmproj": "mmproj.gguf"},
            "ui_vision_enabled": false
        })));
        assert!(!config_images(&serde_json::json!({
            "args": ["--max-context", "32768"]
        })));
        assert!(!has_vision_section(&serde_json::json!({
            "args": ["--vision-reader", "gpu"]
        })));
    }

    #[test]
    fn split_model_name_separates_quant() {
        assert_eq!(
            split_model_name("qwen3.8-flash-next-iq3_s"),
            ("Qwen3.8-Flash-Next".to_owned(), "IQ3_S".to_owned())
        );
        assert_eq!(
            split_model_name("qwen4-35b-a3b-ud-q4_k_xl"),
            ("Qwen4-35B-A3B".to_owned(), "UD-Q4_K_XL".to_owned())
        );
        assert_eq!(
            split_model_name("qwen3-8b-q4_k_m"),
            ("Qwen3-8B".to_owned(), "Q4_K_M".to_owned())
        );
        assert_eq!(
            split_model_name("qwen3-8b"),
            ("Qwen3-8B".to_owned(), String::new())
        );
        assert_eq!(quant_for_name("qwen3-8b"), "—");
    }

    #[test]
    fn discovered_models_keep_custom_build_metadata() {
        let value = serde_json::json!({
            "models": [{
                "id": "qwen4-35b-a3b-custom-demo-q4-k-m",
                "name": "Demo-Build-Q4_K_M",
                "source_config": "__missing__.json",
                "custom": true,
                "display_name": "Demo-Build-Q4_K_M",
                "base_family": "qwen4-35b-a3b",
                "base_model": "UD-Q4_K_XL",
                "custom_bytes": 36_007_915_296u64
            }]
        });
        let models = discovered_models(&value);
        assert_eq!(models.len(), 1);
        assert!(models[0].custom);
        assert_eq!(models[0].base_family, "qwen4-35b-a3b");
        assert_eq!(models[0].base_model, "UD-Q4_K_XL");
        assert_eq!(models[0].custom_bytes, Some(36_007_915_296));

        let profiles = profiles_from_models(&models);
        assert!(profiles[0].custom);
        assert_eq!(profiles[0].custom_base, "qwen4-35b-a3b · UD-Q4_K_XL");
        assert_eq!(profiles[0].model, "Demo-Build");
        assert_eq!(profiles[0].quant, "Q4_K_M");
    }

    #[test]
    fn custom_base_label_skips_missing_parts() {
        assert_eq!(custom_base_label("", ""), "");
        assert_eq!(custom_base_label("qwen", ""), "qwen");
        assert_eq!(custom_base_label("", "Q4"), "Q4");
        assert_eq!(custom_base_label("qwen", "Q4"), "qwen · Q4");
    }

    #[test]
    fn run_config_strips_key_and_applies_form_fields() {
        let dir = std::env::temp_dir().join("strata-base-ui-tests");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let source = dir.join("source-config.json");
        let source_value = serde_json::json!({
            "model_name": "test-model",
            "api_key": "plaintext-should-not-copy",
            "vision": {"mmproj": "mmproj.gguf"},
            "args": ["--max-context", "4096", "--keep"],
            "user_args": ["--threads", "4", "--vram-reserve-mib", "512"]
        });
        std::fs::write(&source, serde_json::to_vec_pretty(&source_value).unwrap()).unwrap();

        let mut profile = blank_profile(99);
        profile.cli_profile = "baseui-unit-test".to_owned();
        profile.source_config = Some(source.to_string_lossy().to_string());
        profile.port = "8099".to_owned();
        profile.context = 200;
        profile.aliases = "alpha, beta".to_owned();
        profile.user_args.push(ArgPair {
            key: "--threads".to_owned(),
            value: "8".to_owned(),
        });
        profile.user_args.push(ArgPair {
            key: "--host".to_owned(),
            value: "0.0.0.0".to_owned(),
        });

        let path = write_run_config(&profile, None).expect("write config");
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(value.get("api_key").is_none());
        assert_eq!(
            value.get("port").and_then(serde_json::Value::as_u64),
            Some(8099)
        );
        assert_eq!(value["aliases"], serde_json::json!(["alpha", "beta"]));
        assert_eq!(value["ui_context_chosen"], serde_json::json!(true));
        assert_eq!(value["ui_vision_enabled"], serde_json::json!(true));
        let args = value["args"].as_array().unwrap();
        let has_pair = |a: &str, b: &str| {
            args.windows(2)
                .any(|w| w[0].as_str() == Some(a) && w[1].as_str() == Some(b))
        };
        assert!(has_pair("--max-context", "204800"));
        assert!(has_pair("--threads", "8"));
        assert!(!has_pair("--host", "0.0.0.0"));
        // UI 自己写进去的参数要同步到 user_args / args_written，setup 才不会再当成手工改动；
        // 表单没管理的上游参数（预留显存）保留，同名参数只留表单的值。
        assert_eq!(value["args_written"], value["args"]);
        assert_eq!(
            value["user_args"],
            serde_json::json!(["--vram-reserve-mib", "512", "--threads", "8"])
        );
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn run_config_derives_qwen4_rope_scaling_from_context() {
        let dir = std::env::temp_dir().join(format!("strata-rope-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let source = dir.join("source-config.json");
        let source_value = serde_json::json!({
            "arch": "qwen4exp_q4_lite",
            "model_name": "qwen4-35b-a3b-ud-q4_k_xl",
            "args": ["--max-context", "131072", "--rope-scaling", "linear", "--rope-scale", "3", "--keep"]
        });
        std::fs::write(&source, serde_json::to_vec_pretty(&source_value).unwrap()).unwrap();

        let mut profile = blank_profile(100);
        profile.cli_profile = format!("baseui-rope-{}", std::process::id());
        profile.source_config = Some(source.to_string_lossy().to_string());
        profile.context = 512;

        let path = write_run_config(&profile, None).expect("write config");
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let args = value["args"].as_array().unwrap();
        let has_pair = |a: &str, b: &str| {
            args.windows(2)
                .any(|w| w[0].as_str() == Some(a) && w[1].as_str() == Some(b))
        };
        assert!(has_pair("--max-context", "524288"));
        assert!(has_pair("--rope-scaling", "yarn"));
        assert!(has_pair("--rope-scale", "2"));
        assert!(!has_pair("--rope-scaling", "linear"));
        assert!(!has_pair("--rope-scale", "3"));
        assert_eq!(value["args_written"], value["args"]);

        // 回到训练长度以内：上一次的高上下文 RoPE 参数不能留下。
        profile.context = 128;
        let path = write_run_config(&profile, None).expect("rewrite config");
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let args = value["args"].as_array().unwrap();
        assert!(!args.iter().any(|item| {
            matches!(item.as_str(), Some("--rope-scaling") | Some("--rope-scale"))
        }));
        assert_eq!(value["args_written"], value["args"]);

        // 非 Qwen4 的模型保持原样，不按 262144 去改它们的 RoPE 设置。
        let other = dir.join("other-config.json");
        let other_value = serde_json::json!({
            "arch": "other_arch",
            "model_name": "other-model",
            "args": ["--max-context", "131072", "--rope-scaling", "linear", "--rope-scale", "3"]
        });
        std::fs::write(&other, serde_json::to_vec_pretty(&other_value).unwrap()).unwrap();
        profile.source_config = Some(other.to_string_lossy().to_string());
        let path = write_run_config(&profile, None).expect("write other config");
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let args = value["args"].as_array().unwrap();
        assert!(args.windows(2).any(|w| {
            w[0].as_str() == Some("--rope-scaling") && w[1].as_str() == Some("linear")
        }));

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&other);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn run_config_rebases_stale_model_paths() {
        let dir = std::env::temp_dir().join(format!("strata-rebase-{}", std::process::id()));
        let models = dir.join("cli").join("models");
        std::fs::create_dir_all(models.join("demo")).unwrap();
        std::fs::write(models.join("demo").join("trunk.gguf"), b"x").unwrap();
        std::fs::write(models.join("demo").join("mmproj.gguf"), b"x").unwrap();
        // 仍然存在的外部路径不应该被改写。
        let external = dir.join("external");
        std::fs::create_dir_all(&external).unwrap();
        std::fs::write(external.join("keep.gguf"), b"x").unwrap();

        let stale = dir.join("old").join("models").join("demo");
        let source = dir.join("source.json");
        let source_value = serde_json::json!({
            "vision": {
                "mmproj": stale.join("mmproj.gguf").to_string_lossy(),
                "model": stale.join("trunk.gguf").to_string_lossy()
            },
            "args": [
                "--native",
                stale.join("trunk.gguf").to_string_lossy(),
                "--external",
                external.join("keep.gguf").to_string_lossy()
            ]
        });
        std::fs::write(&source, serde_json::to_vec_pretty(&source_value).unwrap()).unwrap();

        let mut profile = blank_profile(100);
        profile.cli_profile = "baseui-rebase-test".to_owned();
        profile.source_config = Some(source.to_string_lossy().into_owned());

        let path = write_run_config(&profile, Some(&models)).expect("write config");
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let trunk = models
            .join("demo")
            .join("trunk.gguf")
            .to_string_lossy()
            .into_owned();
        let mmproj = models
            .join("demo")
            .join("mmproj.gguf")
            .to_string_lossy()
            .into_owned();
        assert_eq!(value["args"][1], serde_json::json!(trunk));
        assert_eq!(value["vision"]["mmproj"], serde_json::json!(mmproj));
        assert_eq!(value["vision"]["model"], serde_json::json!(trunk));
        assert_eq!(
            value["args"][3],
            serde_json::json!(external.join("keep.gguf").to_string_lossy())
        );

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
