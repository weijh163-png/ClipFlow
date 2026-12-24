//! Independent model policy for ordinary, latency-sensitive AI features.
//! Reconciliation and the decision council keep their existing configuration and call paths.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::{Mutex, OnceLock}, time::{Duration, Instant}};

pub const DEFAULT_FAST_MODEL: &str = "nvidia/nemotron-3.5-lightning:free";
pub const DEFAULT_FAST_BACKUP_A: &str = "nvidia/nemotron-3-ultra-550b-a55b:free";
pub const DEFAULT_FAST_BACKUP_B: &str = "nvidia/nemotron-3.5-super-vl:free";

fn default_provider() -> String { "openrouter".into() }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FastAiConfig {
    /// openrouter=沿用免费极速队列；default=便签/剪贴板普通 AI 跟随全软件默认服务（可用 Kimi/中转站）
    #[serde(default = "default_provider")]
    pub provider: String,
    pub enabled: bool,
    pub model: String,
    pub backup_a: String,
    pub backup_b: String,
    pub streaming: bool,
    pub auto_failover: bool,
    pub timeout_quick_reply_secs: u64,
    pub timeout_note_secs: u64,
    pub timeout_summary_secs: u64,
    pub timeout_title_secs: u64,
}

impl Default for FastAiConfig {
    fn default() -> Self {
        Self {
            provider: "openrouter".into(),
            enabled: true,
            model: DEFAULT_FAST_MODEL.into(),
            backup_a: DEFAULT_FAST_BACKUP_A.into(),
            backup_b: DEFAULT_FAST_BACKUP_B.into(),
            streaming: true,
            auto_failover: true,
            timeout_quick_reply_secs: 8,
            timeout_note_secs: 12,
            timeout_summary_secs: 15,
            timeout_title_secs: 8,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FastAiModel {
    pub id: String,
    pub name: String,
    pub reasoning_supported: bool,
    pub reasoning_mandatory: bool,
    pub context_length: u64,
    pub supported_parameters: Vec<String>,
    pub max_completion_tokens: Option<u64>,
}

static MODEL_CACHE: OnceLock<Mutex<Option<(Instant, u64, Vec<FastAiModel>)>>> = OnceLock::new();

pub fn refresh_model_catalog() -> Result<(), String> {
    let config = crate::deepseek_client::load_provider_config("openrouter")?;
    crate::ai_provider::invalidate_catalog(&config);
    if let Some(cache) = MODEL_CACHE.get() { if let Ok(mut guard) = cache.lock() { *guard = None; } }
    Ok(())
}

fn config_path() -> PathBuf {
    crate::ai_db::app_data_dir().join("config").join("ai_fast.json")
}

pub fn load_config() -> FastAiConfig {
    let mut config: FastAiConfig = std::fs::read_to_string(config_path())
        .ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    config.timeout_quick_reply_secs = config.timeout_quick_reply_secs.clamp(3, 60);
    config.timeout_note_secs = config.timeout_note_secs.clamp(3, 60);
    config.timeout_summary_secs = config.timeout_summary_secs.clamp(3, 60);
    config.timeout_title_secs = config.timeout_title_secs.clamp(3, 60);
    config
}

#[tauri::command]
pub async fn fast_ai_load_config() -> Result<FastAiConfig, String> { Ok(load_config()) }

#[tauri::command]
pub async fn fast_ai_save_config(config: FastAiConfig) -> Result<FastAiConfig, String> {
    let mut config = config;
    if !matches!(config.provider.as_str(), "openrouter" | "default") {
        return Err("普通 AI 服务来源不合法".into());
    }
    for model in [&config.model, &config.backup_a, &config.backup_b] {
        if !model.is_empty() && (!model.ends_with(":free") || model.to_lowercase().contains("deepseek")) {
            return Err("极速 AI 只接受 OpenRouter :free 模型 ID".into());
        }
    }
    config.timeout_quick_reply_secs = config.timeout_quick_reply_secs.clamp(3, 60);
    config.timeout_note_secs = config.timeout_note_secs.clamp(3, 60);
    config.timeout_summary_secs = config.timeout_summary_secs.clamp(3, 60);
    config.timeout_title_secs = config.timeout_title_secs.clamp(3, 60);
    let path = config_path();
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("无法创建 AI 配置目录：{e}"))?; }
    std::fs::write(&path, serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?)
        .map_err(|e| format!("极速 AI 配置保存失败：{e}"))?;
    Ok(config)
}

fn zero_priced(model: &Value) -> bool {
    let Some(pricing) = model["pricing"].as_object() else { return false };
    pricing.contains_key("prompt") && pricing.contains_key("completion") && pricing.values().all(|value| {
        value.as_f64().or_else(|| value.as_str().and_then(|s| s.parse::<f64>().ok())).is_some_and(|price| price == 0.0)
    })
}

fn has_reasoning(model: &Value) -> bool {
    model["supported_parameters"].as_array().is_some_and(|items| items.iter().any(|v| v == "reasoning"))
}

fn reasoning_mandatory(model: &Value) -> bool {
    model["reasoning"]["mandatory"].as_bool().unwrap_or(false)
        || model["default_parameters"]["reasoning"]["mandatory"].as_bool().unwrap_or(false)
        || model["top_provider"]["reasoning"]["mandatory"].as_bool().unwrap_or(false)
}

fn eligible(model: &Value) -> bool {
    let id = model["id"].as_str().unwrap_or("");
    id.ends_with(":free") && !id.to_lowercase().contains("deepseek") && zero_priced(model)
        && model["architecture"]["output_modalities"].as_array().is_none_or(|m| m.iter().any(|v| v == "text"))
        && ["temperature", "max_tokens"].iter().all(|key| model["supported_parameters"].as_array().is_some_and(|items| items.iter().any(|v| v == key)))
}

#[tauri::command]
pub async fn fast_ai_list_models() -> Result<Vec<FastAiModel>, String> {
    let config = crate::deepseek_client::load_provider_config("openrouter")?;
    if config.api_key.trim().is_empty() { return Err("请先在 AI 服务设置中配置 OpenRouter API Key，才能读取当前免费模型目录".into()); }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    config.api_key.hash(&mut hasher);
    config.base_url.hash(&mut hasher);
    let account_key = hasher.finish();
    let cache = MODEL_CACHE.get_or_init(|| Mutex::new(None));
    if let Some((at, key, models)) = cache.lock().ok().and_then(|guard| guard.clone()) {
        if key == account_key && at.elapsed() < Duration::from_secs(300) { return Ok(models); }
    }
    let catalog = crate::ai_provider::catalog_snapshot(&config).await?;
    let mut models = catalog["data"].as_array().into_iter().flatten().filter(|m| eligible(m)).filter_map(|m| {
        Some(FastAiModel {
            id: m["id"].as_str()?.to_string(),
            name: m["name"].as_str().unwrap_or(m["id"].as_str()?).to_string(),
            reasoning_supported: has_reasoning(m),
            reasoning_mandatory: reasoning_mandatory(m),
            context_length: m["context_length"].as_u64().unwrap_or(0),
            supported_parameters: m["supported_parameters"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            max_completion_tokens: m["top_provider"]["max_completion_tokens"].as_u64(),
        })
    }).collect::<Vec<_>>();
    models.sort_by(|a, b| {
        let rank = |id: &str| match id { DEFAULT_FAST_MODEL => 0, DEFAULT_FAST_BACKUP_A => 1, DEFAULT_FAST_BACKUP_B => 2, _ => 3 };
        rank(&a.id).cmp(&rank(&b.id)).then_with(|| a.name.cmp(&b.name))
    });
    if let Ok(mut guard) = cache.lock() { *guard = Some((Instant::now(), account_key, models.clone())); }
    Ok(models)
}

pub fn timeout_for(action: &str) -> u64 {
    let config = load_config();
    match action {
        "quick_reply" => config.timeout_quick_reply_secs,
        "article_summary" | "web_summary" | "note_summary" => config.timeout_summary_secs,
        "auto_title" => config.timeout_title_secs,
        _ => config.timeout_note_secs,
    }
}

#[derive(Default)]
struct Health { latency_ms: u64, until: Option<Instant> }
fn health() -> &'static Mutex<std::collections::HashMap<(u64, String), Health>> {
    static HEALTH: OnceLock<Mutex<std::collections::HashMap<(u64, String), Health>>> = OnceLock::new();
    HEALTH.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}
fn account_key(key: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new(); key.hash(&mut hash); hash.finish()
}
fn compatible(model: &FastAiModel, body: &Value) -> bool {
    let text = body["messages"].to_string();
    let non_ascii = text.chars().filter(|c| !c.is_ascii()).count();
    let output = body["max_tokens"].as_u64().unwrap_or(4096);
    let estimated = (text.len() - text.chars().filter(|c| !c.is_ascii()).map(char::len_utf8).sum::<usize>()).div_ceil(3) + non_ascii * 2 + 512;
    model.context_length >= estimated as u64 + output
        && model.max_completion_tokens.is_none_or(|limit| output <= limit)
        && ["temperature", "max_tokens", "response_format", "tools", "tool_choice"].iter()
            .all(|key| body.get(*key).is_none() || model.supported_parameters.iter().any(|v| v == key))
}
fn plan(available: &[FastAiModel], requested: Vec<String>, body: &Value, failover: bool, account: u64) -> Vec<FastAiModel> {
    let state = health().lock().unwrap_or_else(|e| e.into_inner());
    let mut candidates = available.iter().filter(|m| compatible(m, body)).filter(|m|
        !state.get(&(account, m.id.clone())).and_then(|h| h.until).is_some_and(|until| until > Instant::now())
    ).cloned().collect::<Vec<_>>();
    candidates.sort_by_key(|m| (requested.iter().position(|id| id == &m.id).unwrap_or(usize::MAX),
        state.get(&(account, m.id.clone())).map(|h| h.latency_ms).filter(|ms| *ms > 0).unwrap_or(10_000), m.id.clone()));
    if !failover { candidates.retain(|m| requested.first() == Some(&m.id)); }
    candidates.truncate(if failover { 3 } else { 1 });
    candidates
}
fn fallback_allowed(error: &crate::ai_provider::CallFailure) -> bool {
    if error.message.contains("内容已开始") || error.message.contains("停止重发") { return false; }
    error.retryable() || matches!(error.status, Some(403 | 404 | 410))
        || ["免费模型没有返回正文", "响应不是有效JSON", "流式响应格式损坏", "流式响应包含无效 UTF-8"]
            .iter().any(|message| error.message.contains(message))
}

pub async fn complete(
    action: &str,
    body: Value,
    model_override: Option<Vec<String>>,
    timeout: Option<u64>,
    streaming: Option<bool>,
    auto_failover: Option<bool>,
) -> Result<Value, String> {
    let config = load_config();
    // 显式跟随默认服务时，便签/剪贴板普通 AI 使用用户选定的 Kimi/中转站/DeepSeek 模型；
    // 快捷回复自带模型覆盖（model_override）仍走原有免费队列，避免误切换收费模型。
    if config.provider == "default" && model_override.is_none() {
        let default_api = crate::deepseek_client::load_ai_config();
        if default_api.provider != "openrouter" {
            if default_api.api_key.trim().is_empty() {
                return Err("请先在 AI 设置中填写所选服务的 API Key".into());
            }
            let timeout = timeout.unwrap_or_else(|| timeout_for(action)).clamp(3, 60);
            let mut body = body;
            body.as_object_mut().map(|fields| fields.remove("small_format_request"));
            let started = Instant::now();
            let mut value = tokio::time::timeout(Duration::from_secs(timeout), crate::ai_provider::chat(&default_api, body, timeout)).await
                .map_err(|_| "所选 AI 服务请求超时，请稍后重试".to_string())??;
            value["routed_model"] = json!(default_api.model);
            value["fast_attempted_models"] = json!([default_api.model]);
            value["fast_elapsed_ms"] = json!(started.elapsed().as_millis() as u64);
            return Ok(value);
        }
    }
    let api = crate::deepseek_client::load_provider_config("openrouter")?;
    if api.api_key.trim().is_empty() { return Err("请先配置 OpenRouter API Key；极速 AI 不会切换到收费服务".into()); }
    let timeout = timeout.unwrap_or_else(|| timeout_for(action)).clamp(3, 60);
    let deadline = tokio::time::Instant::now() + Duration::from_secs((timeout * 2).min(60));
    let available = tokio::time::timeout_at(deadline, fast_ai_list_models()).await.map_err(|_| "免费模型目录读取超过本次总时间预算，请稍后重试")??;
    let requested = model_override.unwrap_or_else(|| vec![config.model.clone(), config.backup_a.clone(), config.backup_b.clone()]);
    let failover = auto_failover.unwrap_or(config.auto_failover);
    let account = account_key(&api.api_key);
    let models = plan(&available, requested, &body, failover, account);
    if models.is_empty() { return Err(if failover { "当前免费模型没有满足本次容量和格式要求的可用候选，或候选正在故障冷却，请稍后重试。" } else { "指定主模型当前不可用或不适合本次输入；自动切换已关闭，可在 AI 设置中开启。" }.into()); }
    let speed = config.enabled;
    let stream = streaming.unwrap_or(config.streaming);
    let mut errors = Vec::new();
    let mut tried = Vec::new();
    for candidate in models {
        let model = candidate.id;
        tried.push(model.clone());
        let result = tokio::time::timeout_at(deadline, crate::ai_provider::fast_chat_single(&api, &model, body.clone(), timeout, stream, candidate.reasoning_supported && !candidate.reasoning_mandatory, speed)).await;
        let result = match result { Ok(value) => value, Err(_) => return Err(format!("本次 AI 请求已达到总时间上限，已停止等待；尝试模型：{}", tried.join(" → "))) };
        match result {
            Ok((mut value, latency)) => {
                if let Ok(mut state) = health().lock() { state.insert((account, model.clone()), Health { latency_ms: latency, until: None }); }
                value["routed_model"] = json!(model);
                value["fast_attempted_models"] = json!(tried);
                return Ok(value);
            }
            Err(error) => {
                // A model-specific route/guardrail failure should try the next free ID;
                // credential/billing failures remain terminal.
                let can_retry = fallback_allowed(&error);
                let message = &error.message;
                if message.contains("内容已开始") || message.contains("停止重发") {
                    return Err(format!("{model}：{message}；为避免重复请求，未再切换模型"));
                }
                if can_retry {
                    let seconds = error.retry_after.unwrap_or(if matches!(error.status, Some(403 | 404 | 410)) { 3600 } else { 30 }).clamp(1, 86400);
                    if let Ok(mut state) = health().lock() { state.insert((account, model.clone()), Health { latency_ms: 0, until: Some(Instant::now() + Duration::from_secs(seconds)) }); }
                }
                errors.push(format!("{model}：{message}"));
                if !can_retry { break; }
            }
        }
    }
    Err(format!("极速免费模型均未完成请求，未切换收费服务。{}", errors.join("；")))
}

#[cfg(test)]
mod reliability_tests {
    use super::*;
    #[test]
    fn ordinary_ai_source_defaults_to_openrouter_free_queue() {
        assert_eq!(load_config().provider, "openrouter");
        assert_eq!(FastAiConfig::default().provider, "openrouter");
    }
    #[test]
    fn fallback_does_not_repeat_partial_output_or_authentication_failures() {
        use crate::ai_provider::CallFailure;
        assert!(fallback_allowed(&CallFailure::new("免费模型没有返回正文")));
        assert!(fallback_allowed(&CallFailure::new("流式响应包含无效 UTF-8")));
        assert!(!fallback_allowed(&CallFailure::new("响应接收中断（内容已开始，停止重发）")));
        assert!(!fallback_allowed(&CallFailure::with_status("HTTP 401", 401, None)));
        assert!(fallback_allowed(&CallFailure::with_status("HTTP 429", 429, Some(20))));
    }
    fn model(id: &str) -> FastAiModel {
        FastAiModel { id: id.into(), name: id.into(), reasoning_supported: false, reasoning_mandatory: false,
            context_length: 32768, supported_parameters: vec!["temperature".into(), "max_tokens".into()], max_completion_tokens: Some(8192) }
    }
    #[test]
    fn text_free_model_does_not_need_reasoning_support() {
        let value = json!({"id":"vendor/trial:free","pricing":{"prompt":"0","completion":"0"},"supported_parameters":["temperature","max_tokens"]});
        assert!(eligible(&value));
        assert!(!has_reasoning(&value));
        let mut paid = value.clone(); paid["pricing"]["request"] = json!("0.01"); assert!(!eligible(&paid));
        let mut unknown = value.clone(); unknown["pricing"] = json!({"request":"0"}); assert!(!eligible(&unknown));
        let mut image = value; image["architecture"]["output_modalities"] = json!(["image"]); assert!(!eligible(&image));
    }
    #[test]
    fn current_catalog_fills_missing_candidates_but_respects_failover_off() {
        let models = vec![model("vendor/new:free"), model("vendor/backup:free")];
        let body = json!({"messages":[{"role":"user","content":"你好"}],"max_tokens":100});
        assert_eq!(plan(&models, vec!["retired:free".into(), "vendor/backup:free".into()], &body, true, 101)[0].id, "vendor/backup:free");
        assert!(plan(&models, vec!["retired:free".into(), "vendor/backup:free".into()], &body, false, 101).is_empty());
        assert_eq!(plan(&models, vec!["retired:free".into()], &body, true, 101).len(), 2);
    }
    #[test]
    fn task_parameters_context_and_output_capacity_are_checked() {
        let candidate = model("vendor/text:free");
        assert!(compatible(&candidate, &json!({"messages":[],"max_tokens":100})));
        assert!(!compatible(&candidate, &json!({"messages":[],"max_tokens":9000})));
        assert!(!compatible(&candidate, &json!({"messages":[],"max_tokens":100,"response_format":{"type":"json_object"}})));
        assert!(!compatible(&candidate, &json!({"messages":[{"content":"中".repeat(20_000)}],"max_tokens":100})));
    }
    #[test]
    fn cooldown_is_account_scoped_and_latency_orders_dynamic_fallbacks() {
        let models = vec![model("v/a:free"), model("v/b:free"), model("v/c:free")];
        {
            let mut state = health().lock().unwrap();
            state.insert((202, "v/a:free".into()), Health { latency_ms: 10, until: Some(Instant::now() + Duration::from_secs(60)) });
            state.insert((202, "v/c:free".into()), Health { latency_ms: 20, until: None });
        }
        let body = json!({"messages":[],"max_tokens":100});
        let planned = plan(&models, vec![], &body, true, 202);
        assert_eq!(planned[0].id, "v/c:free");
        assert_eq!(planned.len(), 2);
        assert_eq!(plan(&models, vec![], &body, true, 203).len(), 3);
    }
}
