//! Independent model policy for ordinary, latency-sensitive AI features.
//! Reconciliation and the decision council keep their existing configuration and call paths.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::{Mutex, OnceLock}, time::{Duration, Instant}};

pub const DEFAULT_FAST_MODEL: &str = "nvidia/nemotron-3.5-lightning:free";
pub const DEFAULT_FAST_BACKUP_A: &str = "nvidia/nemotron-3-ultra-550b-a55b:free";
pub const DEFAULT_FAST_BACKUP_B: &str = "nvidia/nemotron-3.5-super-vl:free";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FastAiConfig {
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
}

static MODEL_CACHE: OnceLock<Mutex<Option<(Instant, u64, Vec<FastAiModel>)>>> = OnceLock::new();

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
    !pricing.is_empty() && pricing.values().all(|value| {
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
        && has_reasoning(model)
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
            reasoning_supported: true,
            reasoning_mandatory: reasoning_mandatory(m),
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

pub async fn complete(
    action: &str,
    body: Value,
    model_override: Option<Vec<String>>,
    timeout: Option<u64>,
    streaming: Option<bool>,
    auto_failover: Option<bool>,
) -> Result<Value, String> {
    let config = load_config();
    let api = crate::deepseek_client::load_provider_config("openrouter")?;
    if api.api_key.trim().is_empty() { return Err("请先配置 OpenRouter API Key；极速 AI 不会切换到收费服务".into()); }
    let available = fast_ai_list_models().await?.into_iter().map(|m| (m.id, m.reasoning_mandatory)).collect::<std::collections::HashMap<_, _>>();
    let requested = model_override.unwrap_or_else(|| vec![config.model.clone(), config.backup_a.clone(), config.backup_b.clone()]);
    let mut models = Vec::new();
    for model in requested {
        if !model.is_empty() && available.contains_key(&model) && !models.contains(&model) { models.push(model); }
    }
    if models.is_empty() { return Err("极速候选模型当前不可用，未发送请求，也未切换收费模型。请刷新免费模型列表或更换候补。".into()); }
    let speed = config.enabled;
    let stream = streaming.unwrap_or(config.streaming);
    let failover = auto_failover.unwrap_or(config.auto_failover);
    let timeout = timeout.unwrap_or_else(|| timeout_for(action)).clamp(3, 60);
    let reasoning_supported = true;
    let attempts = if failover { models.len() } else { 1 };
    let mut errors = Vec::new();
    let mut tried = Vec::new();
    for model in models.into_iter().take(attempts).take(3) {
        tried.push(model.clone());
        match crate::ai_provider::fast_chat_single(&api, &model, body.clone(), timeout, stream, reasoning_supported && !available[&model], speed).await {
            Ok((mut value, _)) => {
                value["routed_model"] = json!(model);
                value["fast_attempted_models"] = json!(tried);
                return Ok(value);
            }
            Err(error) => {
                // A model-specific route/guardrail failure should try the next free ID;
                // credential/billing failures remain terminal.
                let can_retry = error.retryable() || matches!(error.status, Some(403 | 404 | 410));
                let message = error.message;
                if message.contains("内容已开始") || message.contains("停止重发") {
                    return Err(format!("{model}：{message}；为避免重复请求，未再切换模型"));
                }
                errors.push(format!("{model}：{message}"));
                if !can_retry { break; }
            }
        }
    }
    Err(format!("极速免费模型均未完成请求，未切换收费服务。{}", errors.join("；")))
}
