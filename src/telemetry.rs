//! 只读遥测采集：GET /metrics（带实例 API Key），标准化为 UI 快照。

use std::{sync::OnceLock, time::Duration};

use serde_json::Value;

use crate::model::{CompletedThroughput, ThroughputSample};

#[derive(Debug, Clone, Default)]
pub struct Telemetry {
    pub model: String,
    pub engine_version: String,
    pub loaded: bool,
    pub context: u32,
    pub uptime_s: u64,
    pub live_throughput: ThroughputSample,
    pub completed_throughput: Option<CompletedThroughput>,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub vram_used_gb: f32,
    pub vram_total_gb: f32,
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
    pub sampled_at: f64,
    pub activity: String,
    pub error: Option<String>,
}

pub async fn fetch(api_url: &str, api_key: &str) -> Result<Telemetry, String> {
    let base = api_url.trim_end_matches('/');
    let base = base.strip_suffix("/v1").unwrap_or(base);
    let url = format!("{base}/metrics");

    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(4))
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)?;

    let mut request = client.get(&url);
    if !api_key.trim().is_empty() {
        request = request.header("Authorization", format!("Bearer {api_key}"));
    }

    let response = request.send().await.map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let value: Value = response.json().await.map_err(|error| error.to_string())?;
    Ok(parse(&value))
}

fn parse(value: &Value) -> Telemetry {
    let mut out = Telemetry {
        activity: value
            .pointer("/live/state")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned(),
        ..Telemetry::default()
    };

    out.model = value
        .pointer("/engine/model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    out.engine_version = value
        .pointer("/engine/version")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    out.loaded = !out.model.is_empty() && out.activity != "unloaded";
    out.context = value
        .pointer("/engine/max_context")
        .or_else(|| value.pointer("/engine/context"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;

    out.sampled_at = value.get("time").and_then(Value::as_f64).unwrap_or(0.0);
    let since = value
        .pointer("/totals/since")
        .and_then(Value::as_f64)
        .unwrap_or(out.sampled_at);
    out.uptime_s = if out.sampled_at > since {
        (out.sampled_at - since) as u64
    } else {
        0
    };

    out.requests = value
        .pointer("/totals/requests")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    out.input_tokens = value
        .pointer("/totals/prompt_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    out.output_tokens = value
        .pointer("/totals/output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    out.cached_tokens = value
        .pointer("/totals/reused")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    out.has_session_stats = ["requests", "prompt_tokens", "output_tokens", "reused"]
        .iter()
        .all(|key| value["totals"][key].as_u64().is_some());

    // 官方历史曲线只在实际生成或预填充的阶段采对应的速度。
    let live_rate = |key: &str| value["live"][key].as_f64().map(|rate| rate as f32);
    match out.activity.as_str() {
        "generating" | "thinking" => {
            out.live_throughput.decode =
                positive_rate(live_rate("tok_s").or_else(|| live_rate("tok_s_mean")));
        }
        "reading" => {
            out.live_throughput.prefill = positive_rate(live_rate("prefill_tok_s_mean"));
        }
        _ => {}
    }
    if out.loaded
        && let Some(latest) = value["requests"].as_array().and_then(|items| {
            items
                .iter()
                .find(|item| item["error"].is_null() || item["error"].as_bool() == Some(false))
        })
    {
        out.completed_throughput = Some(CompletedThroughput {
            time: latest["time"].as_f64(),
            count: out.requests,
            speed: ThroughputSample {
                decode: positive_rate(request_decode_tok_s(latest)),
                prefill: positive_rate(request_prefill_tok_s(latest)),
            },
        });
    }

    out.ram_used_gb = gib(value.pointer("/hardware/ram_used").and_then(Value::as_f64));
    out.ram_total_gb = gib(value.pointer("/hardware/ram_total").and_then(Value::as_f64));
    out.vram_used_gb = gib(value
        .pointer("/hardware/gpu_mem_used")
        .and_then(Value::as_f64));
    out.vram_total_gb = gib(value
        .pointer("/hardware/gpu_mem_total")
        .and_then(Value::as_f64));
    out.gpu = value
        .pointer("/hardware_static/gpu_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    out.pcie_gen = value
        .pointer("/hardware/gpu_pcie_gen")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u8;
    out.pcie_lanes = value
        .pointer("/hardware/gpu_pcie_width")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u8;
    out.pcie_max_gen = value
        .pointer("/hardware/gpu_pcie_gen_max")
        .and_then(Value::as_u64)
        .unwrap_or(out.pcie_gen as u64) as u8;
    let rx = value
        .pointer("/hardware/gpu_pcie_rx_mb")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let tx = value
        .pointer("/hardware/gpu_pcie_tx_mb")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    out.pcie_mbps = (rx + tx) as f32;

    out
}

fn positive_rate(rate: Option<f32>) -> Option<f32> {
    rate.filter(|rate| rate.is_finite() && *rate > 0.0)
}

/// 官方口径的生成速度：优先用引擎给出的 `decode_tok_s`（明确定义为
/// `engine_generated / decode_ms`）。老版本引擎没有该字段时用 `engine_generated`，
/// 再退到 `output_tokens`；单 token 回复和 0ms 解码不报速度（与官方 `answer_speed` 一致）。
fn request_decode_tok_s(item: &Value) -> Option<f32> {
    if let Some(value) = item.get("decode_tok_s") {
        // 字段存在但为 null：官方同样不显示该请求的速度，不能自行补一个。
        return value.as_f64().map(|value| value as f32);
    }
    let made = item
        .get("engine_generated")
        .and_then(Value::as_f64)
        .or_else(|| item.get("output_tokens").and_then(Value::as_f64))?;
    let ms = item.get("decode_ms").and_then(Value::as_f64)?;
    if made < 2.0 || ms <= 0.0 {
        None
    } else {
        Some((made / ms * 1000.0) as f32)
    }
}

/// 官方口径的预填充速度：`prompt_read`（或 `prompt_tokens - reused`）/ `prompt_ms`。
fn request_prefill_tok_s(item: &Value) -> Option<f32> {
    let prompt = item.get("prompt_tokens").and_then(Value::as_f64)?;
    let reused = item.get("reused").and_then(Value::as_f64).unwrap_or(0.0);
    let read = item
        .get("prompt_read")
        .and_then(Value::as_f64)
        .unwrap_or(prompt - reused);
    let ms = item.get("prompt_ms").and_then(Value::as_f64)?;
    if read <= 0.0 || ms <= 0.0 {
        None
    } else {
        Some((read / ms * 1000.0) as f32)
    }
}

fn gib(bytes: Option<f64>) -> f32 {
    (bytes.unwrap_or(0.0) / 1024.0 / 1024.0 / 1024.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metrics_sample() {
        let value = serde_json::json!({
            "time": 100.0,
            "engine": {"model": "m", "context": 32768},
            "live": {"state": "idle", "tok_s": null},
            "requests": [{"prompt_tokens": 1000, "prompt_ms": 500.0, "output_tokens": 50, "decode_ms": 1000.0}],
            "totals": {"since": 40.0, "requests": 3, "prompt_tokens": 3000, "reused": 1000, "output_tokens": 300},
            "hardware": {"ram_used": 8.0 * 1024.0 * 1024.0 * 1024.0, "ram_total": 16.0 * 1024.0 * 1024.0 * 1024.0, "gpu_mem_used": 4.0 * 1024.0 * 1024.0 * 1024.0, "gpu_mem_total": 8.0 * 1024.0 * 1024.0 * 1024.0, "gpu_pcie_gen": 4, "gpu_pcie_width": 16, "gpu_pcie_gen_max": 4, "gpu_pcie_rx_mb": 1.5, "gpu_pcie_tx_mb": 2.5},
            "hardware_static": {"gpu_name": "GPU"}
        });
        let t = parse(&value);
        assert_eq!(t.model, "m");
        assert_eq!(t.uptime_s, 60);
        let speed = t.completed_throughput.unwrap().speed;
        assert_eq!(speed.decode, Some(50.0));
        assert_eq!(speed.prefill, Some(2000.0));
        assert_eq!(t.requests, 3);
        assert_eq!(t.cached_tokens, 1000);
        assert_eq!(t.ram_total_gb, 16.0);
        assert_eq!(t.pcie_lanes, 16);
        assert_eq!(t.pcie_mbps, 4.0);
        assert!(t.has_session_stats);
    }

    #[test]
    fn missing_counters_are_not_a_zero_session() {
        let sample = serde_json::json!({
            "engine": {"model": "m"},
            "totals": {"requests": 0, "prompt_tokens": 0, "output_tokens": 0}
        });
        assert!(!parse(&sample).has_session_stats);
    }

    #[test]
    fn idle_speed_matches_official_metrics() {
        let value = serde_json::json!({
            "engine": {"model": "m"},
            "live": {"state": "idle", "tok_s": 20.0, "prefill_tok_s_mean": 400.0},
            "requests": [{
                "prompt_tokens": 1000, "reused": 600, "prompt_read": 400, "prompt_ms": 200.0,
                "output_tokens": 50, "engine_generated": 100, "decode_ms": 1000.0, "decode_tok_s": 100.0
            }]
        });
        let t = parse(&value);
        assert!(t.live_throughput.decode.is_none());
        assert!(t.live_throughput.prefill.is_none());
        let speed = t.completed_throughput.unwrap().speed;
        // 生成速度用 decode_tok_s（engine_generated / decode_ms），不是输出 token 数。
        assert_eq!(speed.decode, Some(100.0));
        // 预填充只计算真正读取的 token：prompt_read / prompt_ms。
        assert_eq!(speed.prefill, Some(2000.0));
    }

    #[test]
    fn samples_only_the_active_phase_with_positive_throughput() {
        let mut value = serde_json::json!({
            "engine": {"model": "m"},
            "live": {"state": "reading", "tok_s": 50.0, "prefill_tok_s_mean": 1200.0}
        });
        let reading = parse(&value).live_throughput;
        assert_eq!(reading.decode, None);
        assert_eq!(reading.prefill, Some(1200.0));

        value["live"]["state"] = serde_json::json!("generating");
        let generating = parse(&value).live_throughput;
        assert_eq!(generating.decode, Some(50.0));
        assert_eq!(generating.prefill, None);

        value["live"]["tok_s"] = serde_json::json!(0.0);
        value["live"]["tok_s_mean"] = serde_json::json!(49.0);
        assert_eq!(parse(&value).live_throughput.decode, None);
    }

    #[test]
    fn idle_speed_falls_back_to_engine_generated() {
        let value = serde_json::json!({
            "engine": {"model": "m"},
            "live": {"state": "idle", "tok_s": null},
            "requests": [{
                "prompt_tokens": 1000, "reused": 600, "prompt_ms": 200.0,
                "output_tokens": 50, "engine_generated": 80, "decode_ms": 1000.0
            }]
        });
        let t = parse(&value);
        let speed = t.completed_throughput.unwrap().speed;
        assert_eq!(speed.decode, Some(80.0));
        assert_eq!(speed.prefill, Some(2000.0));
    }

    #[test]
    fn idle_speed_honours_explicit_null() {
        let value = serde_json::json!({
            "engine": {"model": "m"},
            "live": {"state": "idle", "tok_s": null},
            "requests": [{
                "prompt_tokens": 1000, "prompt_ms": 200.0,
                "output_tokens": 50, "engine_generated": 50, "decode_ms": 1000.0, "decode_tok_s": null
            }]
        });
        assert_eq!(
            parse(&value).completed_throughput.unwrap().speed.decode,
            None
        );
    }

    #[test]
    fn parses_live_unloaded_sample() {
        let value = serde_json::json!({
            "time": 1796801859.21,
            "engine": {"model": "qwen3.8-flash-next-iq3_s", "max_context": 204800, "version": "0.1.73"},
            "live": {"state": "unloaded", "tok_s": null, "prefill_tok_s_mean": null},
            "requests": [],
            "totals": {"since": 1796801854.86, "requests": 0, "prompt_tokens": 0, "reused": 0, "output_tokens": 0},
            "hardware": {"ram_used": 32985964544.0, "ram_total": 137356627968.0, "gpu_mem_used": 1350291456.0, "gpu_mem_total": 34351349760.0, "gpu_pcie_gen": 1, "gpu_pcie_width": 16, "gpu_pcie_gen_max": 4},
            "hardware_static": {"gpu_name": "NVIDIA GeForce RTX 4080 SUPER"}
        });
        let t = parse(&value);
        assert_eq!(t.context, 204800);
        assert!(!t.loaded);
        assert_eq!(t.uptime_s, 4);
        assert_eq!(t.ram_total_gb.round(), 128.0);
        assert_eq!(t.vram_total_gb.round(), 32.0);
    }
}
