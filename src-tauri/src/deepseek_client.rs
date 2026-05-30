use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// ═══════════════════════════════════════════════════════
//  Types
// ═══════════════════════════════════════════════════════

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AIConfig {
    pub provider: String,
    pub api_key: String,
    pub base_url: String,
    pub model: String,
}

impl Default for AIConfig {
    fn default() -> Self {
        Self {
            provider: "deepseek".into(),
            api_key: String::new(),
            base_url: "https://api.deepseek.com".into(),
            model: "deepseek-chat".into(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SemanticMatchResult {
    pub book_index: usize,
    pub bank_index: usize,
    pub confidence: f64,
    pub reason: String,
}

// DeepSeek API response structures (OpenAI-compatible)
#[derive(Debug, Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    content: String,
}

// ═══════════════════════════════════════════════════════
//  Config
// ═══════════════════════════════════════════════════════

fn config_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("config")
        .join("ai_config.json")
}

pub fn load_ai_config() -> AIConfig {
    let path = config_path();
    if path.exists() {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    } else {
        AIConfig::default()
    }
}

pub fn save_ai_config(config: &AIConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {}", e))?;
    }
    let json =
        serde_json::to_string_pretty(config).map_err(|e| format!("序列化配置失败: {}", e))?;
    std::fs::write(&path, json).map_err(|e| format!("写入配置文件失败: {}", e))?;
    Ok(())
}

// ═══════════════════════════════════════════════════════
//  DeepSeek API
// ═══════════════════════════════════════════════════════

/// 调用 DeepSeek 进行语义匹配
pub async fn deepseek_match(
    config: &AIConfig,
    book_items: &[BookItemBrief],
    bank_items: &[BankItemBrief],
) -> Result<Vec<SemanticMatchResult>, String> {
    if config.api_key.is_empty() {
        return Err("DeepSeek API Key 未配置".into());
    }

    let prompt = build_prompt(book_items, bank_items);
    let response = call_api(config, &prompt).await?;
    let results = parse_response(&response)?;
    Ok(results)
}

#[derive(Debug, Serialize, Clone)]
pub struct BookItemBrief {
    pub index: usize,
    pub date: String,
    pub amount: f64,
    pub direction: String,
    pub summary: String,
    pub voucher_no: String,
    pub counterparty: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct BankItemBrief {
    pub index: usize,
    pub date: String,
    pub amount: f64,
    pub direction: String,
    pub summary: String,
    pub counterparty: String,
}

fn build_prompt(book_items: &[BookItemBrief], bank_items: &[BankItemBrief]) -> String {
    let book_json = serde_json::to_string(book_items).unwrap_or_default();
    let bank_json = serde_json::to_string(bank_items).unwrap_or_default();

    format!(
        r#"你是一个专业的财务对账助手。请分析以下企业账目和银行流水，找出可能属于同一业务的匹配对。

## 企业账目 (book_items)
```json
{book_json}
```

## 银行流水 (bank_items)
```json
{bank_json}
```

## 匹配规则
1. 金额必须相同或非常接近（容差±1元）
2. 方向必须一致（收入对收入，支出对支出）
3. 摘要/客户名称应有语义关联（如同一学校的不同称呼、代付关系、简称等）
4. 考虑"代付"场景：银行摘要中的付款人可能是代付方，真实客户在企业账目中

## 输出要求
返回一个JSON数组，每个元素包含：
- book_index: 企业账目索引
- bank_index: 银行流水索引
- confidence: 置信度 (0.0-1.0)
- reason: 匹配原因（简短说明）

如果没有找到匹配，返回空数组 []
只返回JSON数组，不要返回其他内容。"#
    )
}

async fn call_api(config: &AIConfig, prompt: &str) -> Result<String, String> {
    let client = reqwest::Client::new();
    let url = format!("{}/v1/chat/completions", config.base_url);

    let body = serde_json::json!({
        "model": config.model,
        "messages": [
            {
                "role": "system",
                "content": "你是一个专业的财务对账助手，擅长从银行摘要中识别真实客户。只返回JSON，不要返回其他内容。"
            },
            {
                "role": "user",
                "content": prompt
            }
        ],
        "temperature": 0.1,
        "max_tokens": 4096,
        "response_format": { "type": "json_object" }
    });

    let response = client
        .post(&url)
        .header("Authorization", format!("Bearer {}", config.api_key))
        .header("Content-Type", "application/json")
        .json(&body)
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("DeepSeek API 请求失败: {}", e))?;

    if !response.status().is_success() {
        let status = response.status();
        let body_text = response.text().await.unwrap_or_default();
        return Err(format!("DeepSeek API 返回错误 {}: {}", status, body_text));
    }

    let resp: ChatResponse = response
        .json()
        .await
        .map_err(|e| format!("解析 DeepSeek 响应失败: {}", e))?;

    resp.choices
        .first()
        .map(|c| c.message.content.clone())
        .ok_or_else(|| "DeepSeek 返回空响应".into())
}

fn parse_response(response: &str) -> Result<Vec<SemanticMatchResult>, String> {
    // Try to extract JSON array from response
    let trimmed = response.trim();

    // Try direct parse first
    if let Ok(results) = serde_json::from_str::<Vec<SemanticMatchResult>>(trimmed) {
        return Ok(results);
    }

    // Try to find JSON array in the response
    if let Some(start) = trimmed.find('[') {
        if let Some(end) = trimmed.rfind(']') {
            let json_str = &trimmed[start..=end];
            if let Ok(results) = serde_json::from_str::<Vec<SemanticMatchResult>>(json_str) {
                return Ok(results);
            }
        }
    }

    // Try to find JSON object with "matches" or "results" key
    if let Ok(obj) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(arr) = obj
            .get("matches")
            .or_else(|| obj.get("results"))
            .or_else(|| obj.get("recommendations"))
        {
            if let Ok(results) = serde_json::from_value::<Vec<SemanticMatchResult>>(arr.clone()) {
                return Ok(results);
            }
        }
    }

    log::warn!("[DeepSeek] 无法解析响应: {}", &trimmed[..trimmed.len().min(200)]);
    Err(format!(
        "无法解析 DeepSeek 返回的JSON: {}",
        &trimmed[..trimmed.len().min(200)]
    ))
}
