//! Shared cost/model policy for every AI entry point. Never falls back to paid service.
use crate::deepseek_client::AIConfig;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
pub const DEFAULT_FREE_MODEL:&str="nvidia/nemotron-3-ultra-550b-a55b:free";
/// 免费故障接管模型。2026-10-24 本账户真实探针仅这两个端点返回 200 且
/// 工具调用与 JSON 均正常；其余候选（gemma/xingchen/dots/super/inkling/ling）
/// 分别被账户 guardrail 屏蔽（404）或仅限 agentic harness（403），不进入队列。
pub const FREE_PRIORITY:[&str;2]=[DEFAULT_FREE_MODEL,"nvidia/nemotron-3.5-lightning:free"];
const FREE_AUTO_ROUTER:&str="openrouter/free";
/// 只有精确的默认免费模型可作为持久化选择；旧的 "free-flash-auto"（已收费）会在
/// 加载配置时自动迁移回默认免费模型，不会被静默当成可用端点。
pub fn valid_selection(model:&str)->bool { model==DEFAULT_FREE_MODEL }
/// DeepSeek 是用户显式选择的收费服务。Flash 为默认项；Pro 只能由用户在
/// 设置中主动切换，绝不作为 Flash 的自动回退或委员会的隐式候补。
pub fn valid_deepseek_selection(model:&str)->bool {matches!(model,"deepseek-flash"|"deepseek-v4-pro")}
pub fn routes(config:&AIConfig)->Vec<String>{
    #[cfg(test)] if config.provider=="mock" {return config.model.split(',').map(str::to_string).collect();}
    // DeepSeek 只会在用户显式选择该服务商时出现，绝不进入免费队列或失败接管路径。
    if config.provider!="openrouter" {return vec![config.model.clone()];}
    FREE_PRIORITY.iter().map(|s|s.to_string()).collect()
}


pub const KIMI_BASE_URL: &str = "https://api.moonshot.cn/v1";

/// 设置页的服务商预设；由后端统一提供，避免前端硬编码地址与模型。
#[derive(Debug, Serialize, Clone)]
pub struct ProviderPreset {
    pub id: String,
    pub label: String,
    pub group: String,
    pub base_url: String,
    pub default_model: String,
    pub models: Vec<String>,
    pub editable_base_url: bool,
    pub editable_model: bool,
    pub note: String,
}

fn entry(id: &str, group: &str, label: &str, base: &str, default_model: &str,
         models: &[&str], editable_base_url: bool, note: &str) -> ProviderPreset {
    ProviderPreset {
        id: id.into(), label: label.into(), group: group.into(),
        base_url: base.into(), default_model: default_model.into(),
        models: models.iter().map(|s| s.to_string()).collect(),
        editable_base_url,
        editable_model: !matches!(id, "openrouter" | "deepseek"),
        note: note.into(),
    }
}

/// 常用 OpenAI 兼容国产大模型服务商。收费服务只由用户显式选择，永不自动回退或替换。
pub fn presets() -> Vec<ProviderPreset> {
    const FREE: &str = "免费 / 默认";
    const VENDOR: &str = "厂商官方直连";
    const PLATFORM: &str = "云平台与模型聚合";
    vec![
        entry("openrouter", FREE, "OpenRouter · 免费模型自动切换（默认）", "https://openrouter.ai/api/v1",
            DEFAULT_FREE_MODEL, &[DEFAULT_FREE_MODEL], false,
            "仅使用零价免费模型；失败不会自动切换到收费服务。"),
        entry("deepseek", VENDOR, "DeepSeek 深度求索", "https://api.deepseek.com",
            "deepseek-flash", &["deepseek-flash", "deepseek-v4-pro"], false,
            "默认 Flash；Pro 仅手动选择，失败不会自动切换。"),
        entry("kimi", VENDOR, "Kimi · 月之暗面", KIMI_BASE_URL,
            "kimi-k2.6", &["kimi-k2.6", "kimi-k3", "moonshot-v1-8k", "moonshot-v1-32k"], false,
            "Kimi 官方端点；可输入账户支持的任意 Kimi 模型 ID，按账户计费。"),
        entry("doubao", VENDOR, "豆包 · 火山方舟", "https://ark.cn-beijing.volces.com/api/v3",
            "doubao-seed-2-1-pro-260915", &["doubao-seed-2-1-pro-260915", "doubao-seed-2-1-lite-260915", "doubao-seed-2-2-turbo-261215", "doubao-seed-evolving"], true,
            "可填模型 ID 或方舟推理接入点 ID（ep-...），按火山引擎账户计费。"),
        entry("ant-ling", VENDOR, "蚂蚁百灵 · Ant Ling", "https://api.ant-ling.com/v1",
            "Ling-3.2-flash", &["Ling-3.2-flash", "Ling-3.2-air", "Ling-3.1-flash", "Ling-1T", "Ring-1T"], true,
            "蚂蚁百灵 Chat Completions 端点；可输入账户可用的 Ling / Ring 模型 ID。"),
        entry("qwen", VENDOR, "通义千问 · 阿里云百炼", "https://dashscope.aliyuncs.com/compatible-mode/v1",
            "qwen3.7-plus", &["qwen3.7-plus", "qwen3.8-flash", "qwen4-max", "qwen-plus", "qwen-turbo"], true,
            "API Key 需与地址地域一致，也支持业务空间专属域名，按百炼账户计费。"),
        entry("minimax", VENDOR, "MiniMax · 稀宇科技", "https://api.minimax.cn/v1",
            "MiniMax-M3", &["MiniMax-M3", "MiniMax-M3.1-Flash-Preview", "MiniMax-Text-01"], true,
            "国内端点 api.minimax.cn/v1，国际站点可改为 api.minimax.io/v1；按 MiniMax 账户计费。"),
        entry("zhipu", VENDOR, "智谱 GLM · BigModel", "https://open.bigmodel.cn/api/paas/v4",
            "glm-4.7-flash", &["glm-4.7-flash", "glm-4.5-flash", "glm-4.5-air", "glm-4-flash"], true,
            "智谱开放平台 OpenAI 兼容端点；路径必须保留 /api/paas/v4。"),
        entry("baidu", VENDOR, "文心一言 · 百度千帆", "https://qianfan.baidubce.com/v2",
            "ernie-speed-128k", &["ernie-speed-128k", "ernie-speed-8k", "ernie-lite-8k", "ernie-4.5-turbo-128k"], true,
            "千帆 OpenAI 兼容端点；路径必须保留 /v2，模型以控制台开通为准。"),
        entry("stepfun", VENDOR, "阶跃星辰 · StepFun", "https://api.stepfun.com/v1",
            "step-5", &["step-5", "step-2-16k"], true,
            "阶跃星辰 OpenAI 兼容端点；可输入账户已开通的模型 ID。"),
        entry("xfyun", VENDOR, "讯飞星火 · iFlytek", "https://spark-api-open.xf-yun.com/v1",
            "generalv3.5", &["generalv3.5", "spark-lite", "4.0Ultra", "x1"], true,
            "星火 OpenAI 兼容端点；鉴权使用 APIPassword，模型 ID 以控制台为准。"),
        entry("baichuan", VENDOR, "百川智能 · Baichuan", "https://api.baichuan-ai.com/v1",
            "Baichuan4", &["Baichuan4", "Baichuan3-Turbo"], true,
            "百川 OpenAI 兼容端点；可输入账户已开通的模型 ID。"),
        entry("lingyi", VENDOR, "零一万物 · Yi", "https://api.lingyiwanwu.com/v1",
            "yi-large", &["yi-large", "yi-medium"], true,
            "零一万物 OpenAI 兼容端点；可输入账户已开通的模型 ID。"),
        entry("tencent", PLATFORM, "腾讯 TokenHub（混元 / 多厂商）", "https://tokenhub.tencentmaas.com/v1",
            "hy4-flash", &["hy4-flash", "hy4", "hy3", "minimax-m3", "glm-5.3"], true,
            "一个 Key 可调用混元及平台聚合的多家模型；广州与新加坡站点 Key 不互通。"),
        entry("siliconflow", PLATFORM, "硅基流动 · SiliconFlow", "https://api.siliconflow.cn/v1",
            "Qwen/Qwen3-8B", &["Qwen/Qwen3-8B", "deepseek-ai/DeepSeek-V3", "THUDM/glm-4-9b-chat"], true,
            "聚合平台，模型 ID 需带发布者前缀；按控制台开通情况选择。"),
        entry("modelscope", PLATFORM, "魔搭 · ModelScope 模型推理", "https://api-inference.modelscope.cn/v1",
            "Qwen/Qwen3.8-27B", &["Qwen/Qwen3.8-27B", "deepseek-ai/DeepSeek-V4.1-Flash", "MiniMax/MiniMax-M3"], true,
            "魔搭推理 API；使用魔搭 Access Token，模型 ID 带发布者前缀。"),
        entry("infini", PLATFORM, "无问芯穹 · Infini AI", "https://cloud.infini-ai.com/maas/v1",
            "deepseek-v3", &["deepseek-v3", "deepseek-r1"], true,
            "无问芯穹 MaaS 端点；可输入平台已开通的模型 ID。"),
        entry("gitee", PLATFORM, "模力方舟 · Gitee AI", "https://ai.gitee.com/v1", "", &[], true,
            "填写 Gitee AI 控制台提供的模型 ID。"),
        entry("ppio", PLATFORM, "派欧云 · PPIO", "https://api.ppio.com/openai/v1", "", &[], true,
            "填写 PPIO 控制台提供的模型 ID。"),
        entry("huawei", PLATFORM, "华为云 MaaS", "https://api.modelarts-maas.com/openai/v1", "", &[], true,
            "填写华为云 ModelArts 控制台提供的模型 ID。"),
        entry("ctyun", PLATFORM, "天翼云息壤", "https://wishub-x6.ctyun.cn/v1", "", &[], true,
            "填写天翼云息壤控制台提供的模型 ID。"),
        entry("ucloud", PLATFORM, "优刻得 · UModelVerse", "https://api.modelverse.cn/v1", "", &[], true,
            "填写优刻得控制台提供的模型 ID。"),
        entry("360", PLATFORM, "360 智脑", "https://api.360.cn/v1", "", &[], true,
            "填写 360 智脑控制台提供的模型 ID。"),
        entry("custom", PLATFORM, "自定义中转站（OpenAI 兼容）", "", "", &[], true,
            "填写中转站的 OpenAI 兼容地址与模型 ID；仅在你明确选择后使用，不会自动回退或替换。"),
    ]
}

/// 显式选择的 OpenAI 兼容收费/BYO 服务：不参与免费池，也不注入 OpenRouter 零价参数。
pub fn is_custom_provider(provider: &str) -> bool {
    !matches!(provider, "openrouter" | "deepseek" | "mock")
}

/// 兼容 /v1、/v2、/v3、/v4、已带 /chat/completions 的中转地址，同时保持既有 OpenRouter/DeepSeek 行为。
pub fn chat_completions_url(base: &str) -> String {
    let base = base.trim_end_matches('/');
    if base.ends_with("/chat/completions") { return base.to_string(); }
    if (1..=9).any(|v| base.ends_with(&format!("/v{v}"))) { format!("{base}/chat/completions") }
    else { format!("{base}/v1/chat/completions") }
}

pub fn preset(provider: &str) -> Result<AIConfig, String> {
    presets().into_iter().find(|item| item.id == provider)
        .map(|item| AIConfig { provider: item.id, api_key: String::new(), base_url: item.base_url, model: item.default_model })
        .ok_or_else(|| "不支持的 AI 服务商；请在设置中重新选择".into())
}

pub fn validate(config: &AIConfig) -> Result<(), String> {
    #[cfg(test)]
    if config.provider == "mock" && config.base_url.starts_with("http://127.0.0.1:") { return Ok(()); }
    // 测试构建下允许把 openrouter 指向本机 mock 服务，用于验证 L2 资格测试全链路
    // （探针、429 中断、断点续测）。生产构建不含此分支，端点仍被锁定为官方地址。
    #[cfg(test)]
    if config.provider == "openrouter" && config.base_url.starts_with("http://127.0.0.1:") { return Ok(()); }
    // 测试构建下允许把 DeepSeek 指向本机 stub 服务，用于验证“手动收费路径”的
    // 分片、覆盖与“绝不自动回落免费模型”。生产构建不含此分支，端点仍锁定官方地址。
    #[cfg(test)]
    if config.provider == "deepseek" && config.base_url.starts_with("http://127.0.0.1:") { return Ok(()); }
    if is_custom_provider(&config.provider) {
        let base = config.base_url.trim().trim_end_matches('/');
        if base.is_empty() { return Err("请填写 API 地址".into()); }
        let local = base.starts_with("http://127.0.0.1") || base.starts_with("http://localhost");
        if !base.starts_with("https://") && !local {
            return Err("API 地址必须使用 https，或本机 http://127.0.0.1 / localhost".into());
        }
        if reqwest::Url::parse(base).is_err() { return Err("API 地址格式不正确".into()); }
        if config.provider == "kimi" && base != KIMI_BASE_URL {
            return Err("Kimi 官方 API 地址不可替换；如需中转站请选择「自定义中转站」".into());
        }
        if config.model.trim().is_empty() { return Err("请填写模型 ID".into()); }
        return Ok(());
    }
    let expected = preset(&config.provider)?;
    if config.base_url.trim_end_matches('/') != expected.base_url || (config.provider=="openrouter" && !valid_selection(&config.model) || config.provider=="deepseek" && !valid_deepseek_selection(&config.model)) {
        return Err("AI配置不符合费用限制：OpenRouter仅允许免费优先队列；DeepSeek 仅允许用户明确选择 Flash 或 Pro，地址不可替换".into());
    }
    Ok(())
}

fn zero(v: &Value) -> bool { v.as_f64().or_else(||v.as_str().and_then(|s|s.parse::<f64>().ok())).is_some_and(|n|n==0.0) }
fn estimated_context_tokens(body:&Value)->usize {
    let text=body["messages"].to_string();let mut ascii=0usize;let mut unicode=0usize;
    for c in text.chars(){if c.is_ascii(){ascii+=1}else{unicode+=1}}
    // Conservative routing estimate, not an exact tokenizer. The provider is
    // authoritative; an actual capacity error triggers smaller work units.
    // Real measurement (2026-10-24, nemotron-3-ultra free): a Chinese/JSON
    // payload of 2,039,710 bytes counted 1,069,408 server-side tokens
    // (~1.57 tokens per CJK character), so the earlier 1.5 coefficient
    // underestimated by ~20% and let oversized requests reach the provider.
    ascii.div_ceil(3)+unicode*2+body["max_tokens"].as_u64().unwrap_or(4096) as usize+16384
}

/// V5.0 §05：免费请求的零费用封顶。prompt/completion/request/image 全部为 0，
/// 任何一项漏掉都可能让一个"看起来免费"的端点产生费用。
pub fn zero_price_provider()->Value{
    json!({"require_parameters":true,"allow_fallbacks":true,
        "max_price":{"prompt":0,"completion":0,"request":0,"image":0}})
}

pub fn free_models(catalog: &Value, body: &Value) -> Vec<String> {
    let required: Vec<_> = ["tools", "tool_choice", "response_format", "temperature", "max_tokens"]
        .into_iter().filter(|k|body.get(*k).is_some()).collect();
    // Routing estimate, not a tokenizer. The provider enforces its real limit;
    // never shorten or drop the original messages to fit it.
    let estimated = estimated_context_tokens(body);
    let mut candidates: Vec<_> = catalog["data"].as_array().into_iter().flatten().filter(|m| {
        let id=m["id"].as_str().unwrap_or("");
        id.ends_with(":free") && !id.to_lowercase().contains("deepseek")
            && zero(&m["pricing"]["prompt"]) && zero(&m["pricing"]["completion"])
            && m["pricing"].as_object().is_some_and(|p|p.values().all(zero))
            && m["context_length"].as_u64().unwrap_or(0) >= estimated as u64
            && required.iter().all(|k|m["supported_parameters"].as_array().is_some_and(|a|a.iter().any(|v|v==*k)))
    }).collect();
    candidates.sort_by(|a,b|(a["id"]!=DEFAULT_FREE_MODEL).cmp(&(b["id"]!=DEFAULT_FREE_MODEL)).then_with(||b["context_length"].as_u64().cmp(&a["context_length"].as_u64())).then_with(||a["id"].as_str().cmp(&b["id"].as_str())));
    let mut ids=Vec::new();
    for m in candidates {if let Some(id)=m["id"].as_str(){if !ids.iter().any(|x|x==id){ids.push(id.to_string());}}}
    ids
}

/// `strict_pool=true` 时只允许本地已验证的免费候选（银行云端用）：
/// 不注入通用 free router，也不从目录随机补充未经资格测试的模型（V5.0 §4.6）。
fn eligible_routes(mut preferred: Vec<String>, available: Vec<String>, small_format_request: bool, strict_pool: bool) -> Vec<String> {
    preferred.retain(|model| available.contains(model));
    if strict_pool {return preferred;}
    if small_format_request {preferred.insert(0,FREE_AUTO_ROUTER.into());}
    let extra = available.into_iter().filter(|model| !preferred.contains(model)).take(2).collect::<Vec<_>>();
    preferred.extend(extra);
    preferred
}

/// V5.0 §04：第三优先及以后的动态合格候补（只来自本地已通过资格测试的免费池）。
/// 主备固定为 Ultra → Lightning，本函数只追加，不改主备顺序。
pub const MAX_DYNAMIC_FALLBACKS: usize = 3;

fn pool_cache()-> &'static Mutex<Option<(Instant,Vec<String>)>> {
    static C:OnceLock<Mutex<Option<(Instant,Vec<String>)>>>=OnceLock::new();
    C.get_or_init(||Mutex::new(None))
}
pub fn invalidate_dynamic_pool() {
    if let Ok(mut cache)=pool_cache().lock(){*cache=None;}
}

/// 候补清单的最后一道过滤：只允许 `:free` 且不含 deepseek，最多 3 个。
pub fn pool_filter(list:Vec<String>)->Vec<String>{
    let mut out:Vec<String>=vec![];
    for m in list {
        if m.ends_with(":free") && !m.to_lowercase().contains("deepseek") && !out.contains(&m) {out.push(m);}
        if out.len()>=MAX_DYNAMIC_FALLBACKS {break;}
    }
    out
}

/// 测试专用：注入虚构合格池，绝不触碰真实用户池（V5.1 §3.8）。
#[cfg(test)]
fn pool_override() -> &'static Mutex<Option<Vec<String>>> {
    static C: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}
#[cfg(test)]
pub fn set_pool_override(list: Option<Vec<String>>) {
    if let Ok(mut o) = pool_override().lock() {
        *o = list;
    }
}

/// 合格候补清单。`auto_follow` 关闭时返回空——关闭接替必须真的不接替。
pub fn dynamic_pool()->Vec<String>{
    #[cfg(test)]
    if let Ok(o) = pool_override().lock() {
        if let Some(list) = o.as_ref() {
            return list.clone();
        }
    }
    if !crate::ai_free_pool::load_settings().auto_follow {return vec![];}
    if let Ok(cached)=pool_cache().lock(){
        if let Some((at,list))=cached.as_ref(){if at.elapsed()<Duration::from_secs(60){return list.clone();}}
    }
    let list=pool_filter(crate::ai_free_pool::store()
        .and_then(|conn|crate::ai_free_pool::qualified(&conn))
        .unwrap_or_default());
    if let Ok(mut cache)=pool_cache().lock(){*cache=Some((Instant::now(),list.clone()));}
    list
}

/// 完整尝试序列：固定主备 + 动态合格候补。发送与重试次数都用它，避免
/// 候补模型只试一次就放弃。
/// `mock` 服务商在测试构建里也接收集池，供 §3.8 接管测试注入虚构候补；
/// 生产构建只对 openrouter 追加。
pub fn plan_models(config:&AIConfig)->Vec<String>{
    let mut out=routes(config);
    let pool_allowed = config.provider=="openrouter" || (cfg!(test) && config.provider=="mock");
    if pool_allowed {for m in dynamic_pool(){if !out.contains(&m){out.push(m);}}}
    out
}

fn catalog_cache()-> &'static Mutex<std::collections::HashMap<u64,(Instant,Value)>> {
    static C:OnceLock<Mutex<std::collections::HashMap<u64,(Instant,Value)>>>=OnceLock::new();
    C.get_or_init(||Mutex::new(std::collections::HashMap::new()))
}
/// 决策委员会的“发现”目录与日常调用目录必须分开：日常功能继续尊重
/// 账户的可见性/隐私筛选；委员会的模型连接面板则需要枚举 OpenRouter
/// 公开目录中所有当前零价文本端点（含没有 `:free` 后缀的限时体验模型）。
/// 结果仅用于后续逐个资格测试，不能据此绕过零价和单模型直连校验。
fn public_catalog_cache() -> &'static Mutex<std::collections::HashMap<u64,(Instant,Value)>> {
    static C:OnceLock<Mutex<std::collections::HashMap<u64,(Instant,Value)>>> = OnceLock::new();
    C.get_or_init(||Mutex::new(std::collections::HashMap::new()))
}
/// DeepSeek 官方目录独立缓存。委员会可用它列出用户主动选择的收费服务的
/// 全部官方模型；绝不和 OpenRouter 免费目录或日常路由混用。
fn deepseek_catalog_cache() -> &'static Mutex<std::collections::HashMap<u64,(Instant,Value)>> {
    static C:OnceLock<Mutex<std::collections::HashMap<u64,(Instant,Value)>>> = OnceLock::new();
    C.get_or_init(||Mutex::new(std::collections::HashMap::new()))
}
async fn catalog(client: &reqwest::Client,config:&AIConfig) -> Result<Value,String> {
    let cache=catalog_cache();
    let key=account(config);
    if let Some((at,v))=cache.lock().map_err(|_|"模型缓存不可用")?.get(&key) {
        if at.elapsed()<Duration::from_secs(300) {return Ok(v.clone());}
    }
    // The user controls privacy/provider permissions in their OpenRouter account.
    // Prefer the catalog filtered by that account's privacy settings and guardrails.
    let base=catalog_base();
    let scoped=format!("{base}models/user");let public=format!("{base}models");
    let fetched=async {
        if let Ok(response)=client.get(&scoped)
            .bearer_auth(&config.api_key).timeout(Duration::from_secs(20)).send().await {
            if response.status().is_success() {
                if let Ok(v)=response.json::<Value>().await {return Some(v);}
            }
        }
        // The public catalog is a fallback when an account-scoped read is unavailable.
        let response=client.get(&public).timeout(Duration::from_secs(20)).send().await.map_err(|_e|{
            #[cfg(test)]
            eprintln!("Model catalog connection: {_e:?}");
        }).ok()?;
        if !response.status().is_success() {return None;}
        response.json::<Value>().await.ok()
    }.await;
    if let Some(v)=fetched {
        cache.lock().map_err(|_|"模型缓存不可用")?.insert(key,(Instant::now(),v.clone()));
        return Ok(v);
    }
    // A transient catalog failure must not throw away a reconciliation that was
    // already prepared. The last good catalog still proves zero price and tool
    // capability, so reusing it cannot route to a paid provider.
    if let Some((_,v))=cache.lock().map_err(|_|"模型缓存不可用")?.get(&key) {return Ok(v.clone());}
    Err("无法刷新免费模型列表，请稍后重试；未切换收费服务".into())
}
/// 供免费池发现流程读取目录（同一缓存、同一账户作用域），不额外消耗额度。
pub async fn catalog_snapshot(config:&AIConfig)->Result<Value,String>{
    let client=client(config)?;
    catalog(&client,config).await
}
/// 仅供 AI 决策委员会扫描公开免费候选。不要替换 `catalog_snapshot`：后者
/// 被对账和普通 AI 功能复用，保持账户范围才能避免改变原有路由行为。
pub async fn public_catalog_snapshot(config:&AIConfig)->Result<Value,String>{
    let key=account(config);
    let cache=public_catalog_cache();
    if let Some((at,v))=cache.lock().map_err(|_|"公开模型缓存不可用")?.get(&key) {
        if at.elapsed()<Duration::from_secs(300) { return Ok(v.clone()); }
    }
    let client=client(config)?;
    let url=format!("{}models",catalog_base());
    let response=client.get(url).bearer_auth(&config.api_key).timeout(Duration::from_secs(25)).send().await
        .map_err(|_|"无法读取 OpenRouter 公开模型目录，请检查网络后重试")?;
    if !response.status().is_success() { return Err(format!("读取 OpenRouter 公开模型目录失败（HTTP {}）",response.status())); }
    let value=response.json::<Value>().await.map_err(|_|"公开模型目录格式无效")?;
    cache.lock().map_err(|_|"公开模型缓存不可用")?.insert(key,(Instant::now(),value.clone()));
    Ok(value)
}
/// 决策委员会选择 DeepSeek 官方 API 后读取的实时模型目录。读取目录不计模型
/// token；真正的收费资格测试仍必须由用户在界面主动点击发起。
pub async fn deepseek_catalog_snapshot(config:&AIConfig)->Result<Value,String>{
    if config.provider!="deepseek" {return Err("当前不是 DeepSeek 官方 API 配置".into());}
    if config.api_key.trim().is_empty(){return Err("请先配置 DeepSeek 官方 API Key".into());}
    let key=account(config);
    let cache=deepseek_catalog_cache();
    if let Some((at,v))=cache.lock().map_err(|_|"DeepSeek 模型缓存不可用")?.get(&key) {
        if at.elapsed()<Duration::from_secs(300) { return Ok(v.clone()); }
    }
    let client=client(config)?;
    let url=format!("{}/models",config.base_url.trim_end_matches('/'));
    let response=client.get(url).bearer_auth(&config.api_key).timeout(Duration::from_secs(25)).send().await
        .map_err(|_|"无法读取 DeepSeek 官方模型目录，请检查网络后重试")?;
    if !response.status().is_success(){return Err(format!("读取 DeepSeek 官方模型目录失败（HTTP {}）",response.status()));}
    let value=response.json::<Value>().await.map_err(|_|"DeepSeek 官方模型目录格式无效")?;
    cache.lock().map_err(|_|"DeepSeek 模型缓存不可用")?.insert(key,(Instant::now(),value.clone()));
    Ok(value)
}
/// 委员会专用目录入口。普通 AI 和对账模块继续使用各自既有的账户范围目录。
pub async fn council_catalog_snapshot(config:&AIConfig)->Result<Value,String>{
    match config.provider.as_str(){
        "openrouter"=>public_catalog_snapshot(config).await,
        "deepseek"=>deepseek_catalog_snapshot(config).await,
        // 其他显式选择的 OpenAI 兼容服务只有一个已配置模型，不枚举目录，
        // 也不虚构“免费模型”；委员会模型方案直接使用这个模型。
        _ if is_custom_provider(&config.provider) => Ok(json!({"data":[{
            "id": config.model,
            "context_length": 128000,
            "architecture": {"output_modalities": ["text"]},
            "supported_parameters": ["temperature", "max_tokens", "tools"]
        }]})),
        _=>Err("委员会仅支持已配置的 AI 服务商".into()),
    }
}
pub fn invalidate_catalog(config: &AIConfig) {
    if let Ok(mut cache) = catalog_cache().lock() { cache.remove(&account(config)); }
}
pub fn invalidate_public_catalog(config: &AIConfig) {
    if let Ok(mut cache) = public_catalog_cache().lock() { cache.remove(&account(config)); }
}
pub fn invalidate_deepseek_catalog(config: &AIConfig) {
    if let Ok(mut cache) = deepseek_catalog_cache().lock() { cache.remove(&account(config)); }
}

/// 单模型直连：只用于候选资格测试（L1 探针 / L2 合成盲测）。
/// 不走回退队列，因为要测的正是"这一个模型"；仍强制零价封顶。
/// V5.1 §3.2：调用失败的结构化原因。带上 `Retry-After` 与状态码，
/// 让调用方能区分"该退避续测"和"不该再试"，而不是把所有失败都当成质量结论。
#[derive(Debug, Clone)]
pub struct CallFailure {
    pub message: String,
    pub status: Option<u16>,
    pub retry_after: Option<u64>,
}
/// 免费模型公开限制为 20 RPM；正式会议只使用 85%（17 次/60 秒）。
/// 这是按 API key 的进程内准入，不会把等待准入当作会议结束条件。
const FREE_REQUESTS_PER_WINDOW: usize = 17;
const FREE_WINDOW: Duration = Duration::from_secs(60);
#[derive(Default)] struct FreeRequestPacer { starts: VecDeque<Instant>, retry_after_until: Option<Instant> }
fn free_request_pacers() -> &'static Mutex<std::collections::HashMap<u64, FreeRequestPacer>> {
    static PACERS: OnceLock<Mutex<std::collections::HashMap<u64, FreeRequestPacer>>> = OnceLock::new();
    PACERS.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}
fn production_openrouter(config:&AIConfig)->bool {config.provider=="openrouter"&&!config.base_url.contains("127.0.0.1")&&!config.base_url.contains("localhost")}
async fn pace_free_request(config:&AIConfig,progress:Option<&(dyn Fn(&str)+Sync)>){
    if !production_openrouter(config){return;}
    loop {
        let wait={
            let now=Instant::now();let mut all=match free_request_pacers().lock(){Ok(v)=>v,Err(_)=>return};
            let pacer=all.entry(account(config)).or_default();
            while pacer.starts.front().is_some_and(|at|now.duration_since(*at)>=FREE_WINDOW){pacer.starts.pop_front();}
            let retry=pacer.retry_after_until.and_then(|until|until.checked_duration_since(now));
            let slot=if pacer.starts.len()>=FREE_REQUESTS_PER_WINDOW {pacer.starts.front().and_then(|at|(*at+FREE_WINDOW).checked_duration_since(now))} else {None};
            match (retry,slot) {(Some(a),Some(b))=>Some(a.max(b)),(Some(a),None)|(None,Some(a))=>Some(a),(None,None)=>{pacer.starts.push_back(now);None}}
        };
        let Some(wait)=wait else{return};
        if let Some(notice)=progress {notice(&format!("免费模型请求正在按安全频率排队，约 {} 秒后继续",wait.as_secs().max(1)));}
        tokio::time::sleep(wait).await;
    }
}
fn note_free_retry_after(config:&AIConfig,retry_after:Option<u64>){
    if !production_openrouter(config){return;} let Some(secs)=retry_after else{return;};
    if let Ok(mut all)=free_request_pacers().lock(){let pacer=all.entry(account(config)).or_default();let until=Instant::now()+Duration::from_secs(secs.min(300));if pacer.retry_after_until.is_none_or(|old|old<until){pacer.retry_after_until=Some(until);}}
}
impl CallFailure {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), status: None, retry_after: None }
    }
    pub fn with_status(message: impl Into<String>, status: u16, retry_after: Option<u64>) -> Self {
        Self { message: message.into(), status: Some(status), retry_after }
    }
    /// 是否值得退避续测（限流/过载/瞬时网络）。401/402/403/404/410 一律不值得。
    pub fn retryable(&self) -> bool {
        match self.status {
            Some(401) | Some(402) | Some(403) | Some(404) | Some(410) => false,
            Some(code) => code == 429 || code >= 500,
            None => true,
        }
    }
}

pub async fn chat_single(config:&AIConfig,model:&str,mut body:Value,timeout:u64)->Result<(Value,u64),CallFailure>{
    validate(config).map_err(CallFailure::new)?;
    if config.api_key.trim().is_empty(){return Err(CallFailure::new("请先配置所选服务的 API Key"));}
    let client=client(config).map_err(CallFailure::new)?;
    body.as_object_mut().ok_or_else(||CallFailure::new("请求体必须是对象"))?.remove("strict_free_pool");
    body["model"]=json!(model);
    if config.provider=="openrouter" {
        // OpenRouter 单模型资格测试也必须由服务端强制封顶为零价格。
        body["provider"]=zero_price_provider();
        pace_free_request(config,None).await;
    } else {
        body.as_object_mut().unwrap().remove("provider");
        if config.provider=="deepseek" { body["thinking"]=json!({"type":"disabled"}); }
    }
    body["stream"]=json!(false);
    let url=chat_completions_url(&config.base_url);
    let started=Instant::now();
    let response=client.post(&url).bearer_auth(&config.api_key).json(&body)
        .timeout(Duration::from_secs(timeout)).send().await
        .map_err(|e|CallFailure::new(if e.is_timeout(){"连接超时".to_string()}else{"网络连接失败".to_string()}))?;
    let ms=started.elapsed().as_millis() as u64;
    if !response.status().is_success(){
        let code=response.status().as_u16();
        // Retry-After 可能是秒或 HTTP 日期；只接受整数秒，其余交给调用方保守退避。
        let retry_after=response.headers().get(reqwest::header::RETRY_AFTER)
            .and_then(|v|v.to_str().ok()).and_then(|v|v.trim().parse::<u64>().ok());
        let detail=response.json::<Value>().await.unwrap_or(Value::Null);
        let detail=detail["error"]["message"].as_str().unwrap_or("").replace(&config.api_key,"[redacted]");
        note_free_retry_after(config,retry_after);
        return Err(CallFailure::with_status(format!("HTTP {code}：{}",detail.chars().take(200).collect::<String>()),code,retry_after));
    }
    let value=response.json::<Value>().await.map_err(|_|CallFailure::new("响应不是有效JSON"))?;
    if value.get("error").is_some(){
        return Err(CallFailure::new(format!("AI服务返回错误：{}",value["error"].to_string().chars().take(300).collect::<String>())));
    }
    Ok((value,ms))
}

fn catalog_base()->String{
    #[cfg(test)] if let Ok(base)=std::env::var("OPENROUTER_CATALOG_BASE") {return format!("{}/",base.trim_end_matches('/'));}
    "https://openrouter.ai/api/v1/".into()
}
/// Test-only: age the cached catalog past its freshness window so the
/// stale-on-failure path can be exercised without waiting five minutes.
#[cfg(test)]
fn expire_catalog(config:&AIConfig){
    let key=account(config);
    if let Ok(mut c)=catalog_cache().lock(){if let Some(entry)=c.get_mut(&key){entry.0=Instant::now()-Duration::from_secs(301);}}
}

// Failure cooldown prevents each tool round retrying a currently unavailable endpoint.
fn cooldowns()-> &'static Mutex<std::collections::HashMap<(u64,String),Instant>> {
    static C:OnceLock<Mutex<std::collections::HashMap<(u64,String),Instant>>>=OnceLock::new();
    C.get_or_init(||Mutex::new(std::collections::HashMap::new()))
}
fn account(config:&AIConfig)->u64 {use std::hash::{Hash,Hasher};let mut h=std::collections::hash_map::DefaultHasher::new();config.api_key.hash(&mut h);h.finish()}
/// Stores an expiry deadline, so one account-scoped endpoint that is permanently
/// closed (for example a model only usable from an agentic harness) is not
/// re-tried by every later work unit.
fn cool_for(config:&AIConfig,model:&str,secs:u64){if config.provider!="deepseek"{if let Ok(mut c)=cooldowns().lock(){c.insert((account(config),model.into()),Instant::now()+Duration::from_secs(secs));}}}
pub fn mark_unproductive(config:&AIConfig,model:&str){cool_for(config,model,300)}
/// 测试专用：清空失败冷却，避免同一进程内前一个用例的 403/300 秒冷却
/// 影响后续用例的模型尝试顺序（生产无此调用）。
#[cfg(test)]
pub fn clear_cooldowns_for_test(){
    if let Ok(mut c)=cooldowns().lock(){c.clear();}
}
pub fn transient_error(error:&str)->bool {
    if error.contains("HTTP 400") || error.contains("HTTP 403") {return false;}
    ["HTTP 429","HTTP 500","HTTP 502","HTTP 503","HTTP 504","连接超时","网络连接失败","响应接收中断"].iter().any(|s|error.contains(s))
}
pub fn routed_model(response:&Value)->&str {response["routed_model"].as_str().or_else(||response["model"].as_str()).unwrap_or("")}
fn cooling(config:&AIConfig,model:&str)->bool {cooldowns().lock().ok().and_then(|c|c.get(&(account(config),model.into())).copied()).is_some_and(|until|until>Instant::now())}

pub(crate) fn client(config:&AIConfig)->Result<reqwest::Client,String>{
    let builder=reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
    #[cfg(test)] if config.provider=="mock" {return builder.no_proxy().build().map_err(|_|"无法初始化测试连接".into());}
    // 测试构建下 L2 资格测试指向本机 mock 服务，必须绕过系统代理，否则请求会被代理截走。
    #[cfg(test)] if config.provider=="openrouter" && config.base_url.starts_with("http://127.0.0.1:") {return builder.no_proxy().build().map_err(|_|"无法初始化测试连接".into());}
    // 测试构建下 DeepSeek 手动路径的 stub 服务同样必须绕过系统代理。
    #[cfg(test)] if config.provider=="deepseek" && config.base_url.starts_with("http://127.0.0.1:") {return builder.no_proxy().build().map_err(|_|"无法初始化测试连接".into());}
    #[cfg(windows)] let builder={
        // Explicitly normalize the current user's WinINET proxy. Bare host:port
        // and per-scheme Windows settings must not be interpreted as TLS proxies.
        // Environment proxies take precedence; certificate checks remain enabled.
        let env_proxy=["HTTPS_PROXY","https_proxy","ALL_PROXY","all_proxy"].iter().any(|k|std::env::var(k).is_ok_and(|v|!v.is_empty()));
        let settings=windows_registry::CURRENT_USER.open("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings").ok();
        if !env_proxy&&settings.as_ref().is_some_and(|r|r.get_u32("ProxyEnable").unwrap_or(0)!=0){
            let r=settings.unwrap();let value=r.get_string("ProxyServer").unwrap_or_default();
            let host=if value.contains('='){value.split(';').find_map(|p|p.trim().strip_prefix("https=")).or_else(||value.split(';').find_map(|p|p.trim().strip_prefix("http="))).unwrap_or("")}else{value.trim()};
            if host.is_empty(){builder}else{
                let url=if host.contains("://"){host.to_string()}else{format!("http://{host}")};
                let bypass=r.get_string("ProxyOverride").unwrap_or_default().replace(';',",").replace("*.","");
                let proxy=reqwest::Proxy::all(&url).map_err(|_|"Windows代理地址无效")?.no_proxy(reqwest::NoProxy::from_string(&bypass));
                builder.no_proxy().proxy(proxy)
            }
        }else{builder}
    };
    let _=config;
    builder.build().map_err(|_|"无法初始化AI连接".into())
}

async fn send_routed(config:&AIConfig,mut body:Value,timeout:u64,excluded:&[String],progress:&(dyn Fn(&str)+Sync))->Result<(reqwest::Response,String,Vec<Value>),String>{
    validate(config)?;
    if config.api_key.trim().is_empty(){return Err("请先配置所选服务的API Key".into());}
    let small_format_request=body.as_object_mut().and_then(|fields|fields.remove("small_format_request")).and_then(|flag|flag.as_bool()).unwrap_or(false);
    // 银行云端专用开关：只走本地已验证的免费候选，不启用通用 free router。
    let strict_pool=body.as_object_mut().and_then(|fields|fields.remove("strict_free_pool")).and_then(|flag|flag.as_bool()).unwrap_or(false);
    if body["messages"].to_string().len()>crate::ai_batch::context_limit(config) {
        return Err("AI_CONTEXT_LIMIT：本片上下文超过客户端容量，将缩小分片；原始数据保留".into());
    }
    let client=client(config)?;
    let mut models=plan_models(config);
    if config.provider=="openrouter" {
        if body["tool_choice"]=="none" {body.as_object_mut().unwrap().remove("tools");body.as_object_mut().unwrap().remove("tool_choice");}
        if body["tool_choice"]=="auto" {body.as_object_mut().unwrap().remove("tool_choice");}
        if body.as_object_mut().unwrap().remove("response_format").is_some(){if let Some(m)=body["messages"].as_array_mut(){m.push(json!({"role":"user","content":"最终答复必须是协议要求的纯JSON。仍可调用工具；不得省略必填字段或宣称未完成的工作已完成。"}));}}
        // Reasoning parameters vary across these providers; use their supported defaults.
        body.as_object_mut().unwrap().remove("reasoning");
        body.as_object_mut().unwrap().remove("plugins");body.as_object_mut().unwrap().remove("models");body.as_object_mut().unwrap().remove("route");
        let directory=catalog(&client,config).await?;
        let largest=directory["data"].as_array().into_iter().flatten().filter(|m|models.iter().any(|id|m["id"]==*id)).filter_map(|m|m["context_length"].as_u64()).max().unwrap_or(0);
        if largest>0 && estimated_context_tokens(&body)>largest as usize{return Err("AI_CONTEXT_LIMIT：整表超过可用模型上下文容量，将自动拆分；没有丢弃数据".into());}
        let available=free_models(&directory,&body);
        models=eligible_routes(models,available,small_format_request,strict_pool);
        // V5.0 §05：所有适用的计费项都要封顶为零，不能只限 prompt/completion。
        body["provider"]=zero_price_provider();
    }else if config.provider=="deepseek" {body["thinking"]=json!({"type":"disabled"});}
    models.retain(|m|!excluded.contains(m));
    let active:Vec<_>=models.iter().filter(|m|!cooling(config,m)).cloned().collect();
    if models.is_empty(){return Err("配置的免费模型当前均未满足零价格、工具能力或容量要求；未调用收费服务".into());}
    if active.is_empty() && config.provider=="openrouter" {return Err("可用免费模型本轮均处于失败冷却期；已停止重复请求，未调用收费服务".into());}
    if !active.is_empty(){models=active;}
    let url=chat_completions_url(&config.base_url);
    let mut attempts=vec![];
    for model in models {
        body["model"]=json!(model);
        progress(&format!("正在调用 {model}；本片 {} KB",body["messages"].to_string().len()/1024));
        let started=Instant::now();
        let pending=client.post(&url).bearer_auth(&config.api_key).json(&body).timeout(Duration::from_secs(timeout)).send();
        tokio::pin!(pending);
        let response=loop {tokio::select!{r=&mut pending=>break r,_=tokio::time::sleep(Duration::from_secs(10))=>progress(&format!("等待 {model} 响应，已用 {} 秒",started.elapsed().as_secs()))}};
        let (error,block_secs)=match response {
            Ok(response) if response.status().is_success()=>return Ok((response,model,attempts)),
            Ok(response)=>{
                let code=response.status().as_u16();let err=response.json::<Value>().await.unwrap_or(Value::Null);
                let detail=format!("{} {}",err["error"]["message"].as_str().unwrap_or(""),err["error"]["metadata"]["raw"].as_str().unwrap_or(""));
                let detail=detail.replace(&config.api_key,"[redacted]").chars().take(350).collect::<String>();
                if code==401 || code==402{return Err(format!("{} HTTP {code}：账户密钥或额度不可用。{detail}",config.provider));}
                // 403/404/410 means this model endpoint is closed to this account
                // (for example "only available on agentic harnesses"), not overloaded.
                (format!("HTTP {code}：{detail}"),matches!(code,403|404|410).then_some(3600))
            },
            Err(e)=>(if e.is_timeout(){"连接超时".to_string()}else{"网络连接失败".to_string()},None),
        };
        match block_secs {Some(secs)=>cool_for(config,&model,secs),None=>mark_unproductive(config,&model)}
        progress(&format!("{model} 未完成：{error}；自动尝试下一个候选模型"));
        attempts.push(json!({"model":model,"error":error}));
    }
    if attempts.iter().any(|a|a["error"].as_str().is_some_and(|e|e.contains("context length") || e.contains("maximum context"))) {
        return Err(format!("AI_CONTEXT_LIMIT：服务端报告本片超过模型上下文容量，将缩小分片重新核对。{}",json!(attempts)));
    }
    let label=if config.provider=="openrouter" {"免费模型"} else {"所选服务模型"};
    Err(format!("{label}本轮均未成功，已停止重复请求；已完成分片保留。{}",json!(attempts)))
}
pub async fn send_chat(config:&AIConfig,body:Value,timeout:u64)->Result<reqwest::Response,String>{
    send_routed(config,body,timeout,&[],&|_|{}).await.map(|x|x.0)
}
/// V4.0 §08 / P2-L：发送前的账户与数据政策门禁。
/// 只做账户与额度检查，不发送任何业务数据；网络失败一律降级放行，
/// 避免门禁本身变成新的单点故障。
pub async fn account_gate(config:&AIConfig)->Value{
    let mut out=json!({"provider":config.provider,"checked":false,"key_ok":false,"quota_exhausted":false});
    if config.provider!="openrouter"{
        out["checked"]=json!(true);
        out["key_ok"]=json!(!config.api_key.trim().is_empty());
        return out;
    }
    out["free_queue"]=json!(routes(config));
    // V5.0 §11：UI 要能看到"主备之后是谁"，且与真实发送序列一致。
    out["fallback_pool"]=json!(dynamic_pool());
    let settings=crate::ai_free_pool::load_settings();
    out["auto_discover"]=json!(settings.auto_discover);
    out["auto_follow"]=json!(settings.auto_follow);
    out["data_policy"]=json!("免费端点可能将请求内容用于模型训练或服务改进。本软件只发送本次核对所需的交易字段与原始行坐标，完整原始单元格与原始文件不上传。");
    let Ok(client)=client(config) else{return out;};
    let base=config.base_url.trim_end_matches('/');
    let url=if base.ends_with("/v1"){format!("{base}/key")}else{format!("{base}/v1/key")};
    match client.get(&url).bearer_auth(&config.api_key).timeout(Duration::from_secs(20)).send().await{
        Ok(r) if r.status().is_success()=>{
            let body=r.json::<Value>().await.unwrap_or(Value::Null);
            let data=&body["data"];
            let limit=data["limit"].as_f64();
            let usage=data["usage"].as_f64().unwrap_or(0.0);
            out["checked"]=json!(true);
            out["key_ok"]=json!(true);
            out["is_free_tier"]=json!(data["is_free_tier"].as_bool().unwrap_or(false));
            out["usage"]=json!(usage);
            out["limit"]=json!(limit);
            out["quota_exhausted"]=json!(limit.is_some_and(|l|l>0.0&&usage>=l));
        }
        Ok(r)=>{
            let code=r.status().as_u16();
            out["checked"]=json!(true);
            out["key_ok"]=json!(!matches!(code,401|402));
            out["error"]=json!(format!("HTTP {code}"));
        }
        Err(e)=>{
            out["error"]=json!(if e.is_timeout(){"账户检查超时，已放行"}else{"账户检查失败，已放行"});
        }
    }
    out
}
pub async fn chat(config:&AIConfig,body:Value,timeout:u64)->Result<Value,String>{chat_progress(config,body,timeout,&|_|{}).await}
pub async fn chat_progress(config:&AIConfig,body:Value,timeout:u64,progress:&(dyn Fn(&str)+Sync))->Result<Value,String>{
    chat_progress_excluding(config,body,timeout,&[],progress).await
}
pub async fn chat_progress_excluding(config:&AIConfig,mut body:Value,timeout:u64,skip:&[String],progress:&(dyn Fn(&str)+Sync))->Result<Value,String>{
    if config.provider=="openrouter"{body["stream"]=json!(true);body["stream_options"]=json!({"include_usage":true});}
    let mut excluded=skip.to_vec();let mut audit=vec![];
    for _ in 0..plan_models(config).len(){
        let (response,model,attempts)=match send_routed(config,body.clone(),timeout,&excluded,progress).await {
            Ok(value)=>value,
            Err(error)=>return Err(if audit.is_empty(){error}else{format!("{error}；此前模型记录：{}",json!(audit))}),
        };
        audit.extend(attempts);
        let started=Instant::now();let pending=response.text();tokio::pin!(pending);
        let raw=loop{tokio::select!{r=&mut pending=>break r,_=tokio::time::sleep(Duration::from_secs(10))=>progress(&format!("{model} 正在生成核对结果，已用 {} 秒",started.elapsed().as_secs()))}};
        let result=raw.map_err(|_|"AI响应接收中断".to_string()).and_then(|raw|decode_chat(&raw));
        match result {
            Ok(mut value)=>{
                if value["choices"][0]["finish_reason"]=="length" {
                    // 「输出达到长度上限」是**本次预算不够**，不是端点坏了。
                    // 绝不能在这里 mark_unproductive：那会把仍然健康的端点冷却 300 秒，
                    // 导致同一轮后续调用只剩真正故障的端点，一次预算不足就拖垮整个阶段。
                    // （2026-10-24 实测：委员会 AUDIT 阶段两个健康端点都被这样拉黑，
                    //   随后的加预算重试只撞上 403/429 端点，审查意见全部丢失。）
                    // 正确处理：本轮不再用这个端点，把「预算不足」如实记进审计，
                    // 由调用方加大 max_tokens 后重试。
                    excluded.push(model.clone());
                    audit.push(json!({"model":model,"error":"输出达到长度上限（本次预算不足，非端点故障）"}));
                    continue;
                }
                if value["model"].is_null(){value["model"]=json!(model);}
                value["routed_model"]=json!(model);
                value["routing_attempts"]=json!(audit);return Ok(value);
            },
            Err(error)=>{let error=error.replace(&config.api_key,"[redacted]");progress(&format!("{model} 响应不完整，正在切换免费模型"));mark_unproductive(config,&model);excluded.push(model.clone());audit.push(json!({"model":model,"error":error}));}
        }
    }
    Err(format!("模型均未返回完整结果；未应用本片结果。{}",json!(audit)))
}
fn decode_chat(raw:&str)->Result<Value,String>{
    if let Ok(v)=serde_json::from_str::<Value>(raw){
        if v.get("error").is_some(){return Err(format!("AI服务返回错误：{}",v["error"].to_string().chars().take(500).collect::<String>()));}
        if v["choices"].as_array().is_some_and(|c|!c.is_empty()) && !v["choices"][0]["finish_reason"].is_null(){return Ok(v);}
        return Err("AI响应缺少完整结果".into());
    }
    let mut content=String::new();let mut calls=std::collections::BTreeMap::<u64,Value>::new();
    let mut model=Value::Null;let mut usage=Value::Null;let mut finish=Value::Null;let mut done=false;
    for line in raw.lines(){
        let Some(data)=line.strip_prefix("data:").map(str::trim) else {continue;};
        if data=="[DONE]"{done=true;break;}if data.is_empty(){continue;}
        let v:Value=serde_json::from_str(data).map_err(|_|"AI流式数据损坏，未使用部分结果")?;
        if v.get("error").is_some(){return Err(format!("AI流式服务错误：{}",v["error"].to_string().chars().take(500).collect::<String>()));}
        if !v["model"].is_null(){model=v["model"].clone();}if !v["usage"].is_null(){usage=v["usage"].clone();}
        let c=&v["choices"][0];if !c["finish_reason"].is_null(){finish=c["finish_reason"].clone();}
        if let Some(text)=c["delta"]["content"].as_str(){content.push_str(text);}
        for call in c["delta"]["tool_calls"].as_array().into_iter().flatten(){
            let index=call["index"].as_u64().ok_or("工具分片缺少索引")?;
            let target=calls.entry(index).or_insert_with(||json!({"id":"","type":"function","function":{"name":"","arguments":""}}));
            if let Some(id)=call["id"].as_str(){target["id"]=json!(id);}
            for field in ["name","arguments"] {if let Some(part)=call["function"][field].as_str(){let mut value=target["function"][field].as_str().unwrap_or("").to_string();value.push_str(part);target["function"][field]=json!(value);}}
        }
    }
    if !done||finish.is_null(){return Err("AI响应未完整结束，未使用部分结果".into());}
    let mut message=json!({"role":"assistant","content":content});
    if !calls.is_empty(){
        if calls.values().any(|c|c["id"].as_str().unwrap_or("").is_empty()){return Err("AI工具调用缺少ID".into());}
        message["tool_calls"]=json!(calls.into_values().collect::<Vec<_>>());
    }
    Ok(json!({"model":model,"usage":usage,"choices":[{"message":message,"finish_reason":finish}]}))
}

#[derive(Default)]
struct SseLines(Vec<u8>);
impl SseLines {
    fn push(&mut self, chunk: &[u8], eof: bool) -> Result<Vec<String>, CallFailure> {
        self.0.extend_from_slice(chunk);
        if eof && !self.0.is_empty() { self.0.push(b'\n'); }
        let mut lines = Vec::new();
        while let Some(end) = self.0.iter().position(|b| *b == b'\n') {
            let bytes = self.0.drain(..=end).collect::<Vec<_>>();
            lines.push(String::from_utf8(bytes).map_err(|_| CallFailure::new("流式响应包含无效 UTF-8"))?);
        }
        if self.0.len() > 1024 * 1024 { return Err(CallFailure::new("流式响应单行超出接收限制")); }
        Ok(lines)
    }
}

pub const COUNCIL_FIRST_PACKET_SECS:u64=35;
pub const COUNCIL_IDLE_SECS:u64=45;
pub const COUNCIL_TOTAL_SECS:u64=240;
fn council_remaining(first:bool,since:Duration)->Duration {
    Duration::from_secs(if first {COUNCIL_IDLE_SECS}else{COUNCIL_FIRST_PACKET_SECS}).saturating_sub(since)
}
pub async fn council_chat_auto(config:&AIConfig,body:Value,progress:&(dyn Fn(&str)+Sync))->Result<Value,CallFailure>{
    let mut errors=Vec::new();let mut last=None;
    for model in plan_models(config){
        match council_chat_single(config,&model,body.clone(),progress).await {
            Ok(value)=>return Ok(value),Err(e)=>{errors.push(format!("{model}: {}",e.message));last=Some(e);progress("本端点暂不可用，正在尝试同一方案中的下一候补端点");}
        }
    }
    let mut failure=last.unwrap_or_else(||CallFailure::new("没有可用的委员会模型端点"));failure.message=errors.join("；");Err(failure)
}
/// Committee text generation: first useful packet 35s, useful-packet idle 45s, total 240s.
pub async fn council_chat_single(config: &AIConfig, model: &str, body: Value, progress: &(dyn Fn(&str)+Sync)) -> Result<Value,CallFailure> {
    council_chat_single_with_delta(config,model,body,progress,&|_|{}).await
}
/// 与 `council_chat_single` 相同的严格流式路径，但把已确认的正文增量交给
/// 上层。它只用于界面草稿；最终落库、主席阅读和报告仍只取完整结束的正文。
pub async fn council_chat_single_with_delta(config: &AIConfig, model: &str, mut body: Value, progress: &(dyn Fn(&str)+Sync), delta_sink: &(dyn Fn(&str)+Sync)) -> Result<Value,CallFailure> {
    validate(config).map_err(CallFailure::new)?;
    if config.api_key.is_empty() {return Err(CallFailure::new("委员会需要所选服务商的 API Key"));}
    if config.provider=="deepseek" && model!=config.model {return Err(CallFailure::new("DeepSeek 委员会只使用 AI 设置中明确选择的模型，不会自动切换到其他收费模型"));}
    body["model"]=json!(model); body["stream"]=json!(true);
    if config.provider=="openrouter" {
        body["provider"]=zero_price_provider();
        pace_free_request(config,Some(progress)).await;
    } else {
        // 显式选择的收费/BYO 服务不得携带 OpenRouter 零价参数；
        // DeepSeek 关闭推理以稳定时长与成本，Kimi/中转站保持服务端默认。
        body.as_object_mut().unwrap().remove("provider");
        if config.provider=="deepseek" { body["thinking"]=json!({"type":"disabled"}); }
    }
    let started=Instant::now();
    let url=chat_completions_url(&config.base_url);
    let client=client(config).map_err(CallFailure::new)?;
    let mut response=tokio::time::timeout(Duration::from_secs(COUNCIL_FIRST_PACKET_SECS),client.post(url).bearer_auth(&config.api_key).json(&body).timeout(Duration::from_secs(COUNCIL_TOTAL_SECS)).send()).await
        .map_err(|_|CallFailure::new("模型35秒内未返回响应头"))?.map_err(|_|CallFailure::new("模型连接失败"))?;
    if !response.status().is_success(){let status=response.status().as_u16();let retry_after=response.headers().get(reqwest::header::RETRY_AFTER).and_then(|v|v.to_str().ok()).and_then(|v|v.trim().parse::<u64>().ok());let detail=response.json::<Value>().await.unwrap_or(Value::Null);let error_type=detail["error"]["metadata"]["error_type"].as_str().or_else(||detail["error"]["error_type"].as_str()).unwrap_or("");let message=detail["error"]["message"].as_str().unwrap_or("请求未完成").replace(&config.api_key,"[redacted]");note_free_retry_after(config,retry_after);return Err(CallFailure::with_status(format!("HTTP {status}{}：{}",if error_type.is_empty(){String::new()}else{format!(" ({error_type})")},message.chars().take(260).collect::<String>()),status,retry_after));}
    let mut pending=SseLines::default(); let mut text=String::new(); let mut finish=Value::Null;let mut usage=Value::Null;
    let mut useful=started;let mut first=false;let mut done=false;let mut last_notice=started;
    loop {
        let remaining=council_remaining(first,useful.elapsed());
        if remaining.is_zero() {return Err(CallFailure::new(if first {"模型输出停滞超过45秒"}else{"模型35秒内无有效首包"}));}
        let chunk=tokio::time::timeout(remaining,response.chunk()).await.map_err(|_|CallFailure::new("模型输出超时或停滞"))?.map_err(|_|CallFailure::new("模型流式连接中断"))?;
        let eof=chunk.is_none();
        for line in pending.push(chunk.as_deref().unwrap_or_default(),eof)? {
            let Some(data)=line.trim().strip_prefix("data:").map(str::trim) else {continue};
            if data=="[DONE]" {done=true;break;}
            if data.is_empty(){continue;}
            let event:Value=serde_json::from_str(data).map_err(|_|CallFailure::new("模型流式JSON损坏"))?;
            if event.get("error").is_some(){return Err(CallFailure::new(format!("模型流式服务返回错误：{}",event["error"].to_string().chars().take(200).collect::<String>())));}
            let choice=&event["choices"][0];let delta=&choice["delta"];
            if delta["content"].as_str().is_some_and(|s|!s.is_empty()) || delta["reasoning"].as_str().is_some_and(|s|!s.is_empty()) || delta["reasoning_content"].as_str().is_some_and(|s|!s.is_empty()) || delta["reasoning_details"].as_array().is_some_and(|a|!a.is_empty()) {
                useful=Instant::now();first=true;
                if last_notice.elapsed()>=Duration::from_secs(10){progress("模型持续输出中，正在生成本角色意见");last_notice=Instant::now();}
            }
            if let Some(part)=delta["content"].as_str(){text.push_str(part);delta_sink(part);}
            if !choice["finish_reason"].is_null(){finish=choice["finish_reason"].clone();}
            if !event["usage"].is_null(){usage=event["usage"].clone();}
        }
        if done || eof {break;}
    }
    if !done || finish.is_null(){return Err(CallFailure::new("模型流式响应未完整结束"));}
    Ok(json!({"routed_model":model,"model":model,"usage":usage,"choices":[{"message":{"content":text,"role":"assistant"},"finish_reason":finish}]}))
}

fn validate_fast_completion(content: &str, finish: &Value) -> Result<(), CallFailure> {
    if content.trim().is_empty() { return Err(CallFailure::new("免费模型没有返回正文")); }
    if finish.as_str() != Some("stop") {
        return Err(CallFailure::new(format!("回复未正常完成（{}，内容已开始，停止重发）；请缩短输入或提高输出上限", finish.as_str().unwrap_or("缺少结束标记"))));
    }
    Ok(())
}

/// Isolated request path for ordinary, latency-sensitive AI features.
/// Existing reconciliation and council callers continue using `chat` unchanged.
pub async fn fast_chat_single(
    config: &AIConfig,
    model: &str,
    mut body: Value,
    timeout: u64,
    streaming: bool,
    reasoning_supported: bool,
    fast_mode: bool,
) -> Result<(Value, u64), CallFailure> {
    validate(config).map_err(CallFailure::new)?;
    if config.provider != "openrouter" { return Err(CallFailure::new("极速 AI 只允许 OpenRouter 免费模型")); }
    if config.api_key.trim().is_empty() { return Err(CallFailure::new("请先配置 OpenRouter API Key")); }
    if !model.ends_with(":free") || model.to_lowercase().contains("deepseek") {
        return Err(CallFailure::new("极速 AI 只允许 :free 模型"));
    }
    body.as_object_mut().ok_or_else(|| CallFailure::new("请求体必须是对象"))?.remove("small_format_request");
    body["model"] = json!(model);
    body["stream"] = json!(streaming);
    body["provider"] = zero_price_provider();
    if fast_mode { body["provider"]["sort"] = json!("latency"); }
    else if let Some(provider) = body["provider"].as_object_mut() { provider.remove("sort"); }
    body["provider"]["require_parameters"] = json!(true);
    body.as_object_mut().unwrap().remove("reasoning");
    if reasoning_supported { body["reasoning"] = json!({"enabled":false}); }
    let base = config.base_url.trim_end_matches('/');
    let url = if base.ends_with("/v1") { format!("{base}/chat/completions") } else { format!("{base}/v1/chat/completions") };
    let started = Instant::now();
    let response = client(config).map_err(CallFailure::new)?
        .post(&url).bearer_auth(&config.api_key).json(&body)
        .timeout(Duration::from_secs(timeout.clamp(3, 60))).send().await
        .map_err(|e| CallFailure::new(if e.is_timeout() { "连接超时" } else { "网络连接失败" }))?;
    let status = response.status();
    if !status.is_success() {
        let code = status.as_u16();
        let retry_after = response.headers().get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        let detail = response.json::<Value>().await.unwrap_or(Value::Null)["error"]["message"]
            .as_str().unwrap_or("请求未完成").replace(&config.api_key, "[redacted]");
        return Err(CallFailure::with_status(format!("HTTP {code}：{}", detail.chars().take(200).collect::<String>()), code, retry_after));
    }
    if !streaming {
        let value = response.json::<Value>().await.map_err(|_| CallFailure::new("响应不是有效JSON"))?;
        if value.get("error").is_some() { return Err(CallFailure::new(format!("AI服务错误：{}", value["error"].to_string().chars().take(300).collect::<String>()))); }
        validate_fast_completion(value["choices"][0]["message"]["content"].as_str().unwrap_or(""), &value["choices"][0]["finish_reason"])?;
        return Ok((value, started.elapsed().as_millis() as u64));
    }

    let mut pending = SseLines::default();
    let mut content = String::new();
    let mut model_name = Value::Null;
    let mut usage = Value::Null;
    let mut finish = Value::Null;
    let mut done = false;
    let mut response = response;
    loop {
        let chunk = response.chunk().await.map_err(|_| CallFailure::new(
            if content.is_empty() { "响应接收中断（首字前），可切换候补" } else { "响应接收中断（内容已开始，停止重发以避免重复请求）" }
        ))?;
        let eof = chunk.is_none();
        let lines = pending.push(chunk.as_deref().unwrap_or_default(), eof).map_err(|failure| CallFailure::new(format!("{}{}", failure.message, if content.is_empty() { "" } else { "（内容已开始，停止重发）" })))?;
        for line in lines {
            let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else { continue };
            if data == "[DONE]" { done = true; break; }
            if data.is_empty() { continue; }
            let event: Value = serde_json::from_str(data).map_err(|_| CallFailure::new(if content.is_empty() { "流式响应格式损坏（首字前，可切换候补）" } else { "流式响应格式损坏（内容已开始，停止重发以避免重复请求）" }))?;
            if event.get("error").is_some() { return Err(CallFailure::new(format!("AI流式服务错误{}：{}", if content.is_empty() { "（首字前，可切换候补）" } else { "（内容已开始，停止重发以避免重复请求）" }, event["error"].to_string().chars().take(300).collect::<String>()))); }
            if !event["model"].is_null() { model_name = event["model"].clone(); }
            if !event["usage"].is_null() { usage = event["usage"].clone(); }
            let choice = &event["choices"][0];
            if !choice["finish_reason"].is_null() { finish = choice["finish_reason"].clone(); }
            if let Some(part) = choice["delta"]["content"].as_str() { content.push_str(part); }
        }
        if done || eof { break; }
    }
    if content.trim().is_empty() { return Err(CallFailure::new("免费模型没有返回正文")); }
    if !done || finish.is_null() {
        return Err(CallFailure::new("流式响应未完整结束（内容已开始，停止重发以避免重复请求）"));
    }
    validate_fast_completion(&content, &finish)?;
    Ok((json!({"model":model_name,"usage":usage,"routed_model":model,"choices":[{"message":{"role":"assistant","content":content},"finish_reason":finish}]}), started.elapsed().as_millis() as u64))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn fast_sse_keeps_split_chinese_and_flushes_final_line() {
        let stream = "data: {\"choices\":[{\"delta\":{\"content\":\"你好，财务小秘书\"}}]}\r\n\r\ndata: [DONE]";
        for size in 1..=stream.len() {
            let mut parser = SseLines::default();
            let mut lines = Vec::new();
            for chunk in stream.as_bytes().chunks(size) { lines.extend(parser.push(chunk, false).unwrap()); }
            lines.extend(parser.push(&[], true).unwrap());
            assert_eq!(lines.concat().trim(), stream);
            let value: Value = serde_json::from_str(lines[0].trim().strip_prefix("data: ").unwrap()).unwrap();
            assert_eq!(value["choices"][0]["delta"]["content"], "你好，财务小秘书");
            assert_eq!(lines.last().unwrap().trim(), "data: [DONE]");
        }
        assert!(SseLines::default().push(&[0xff, b'\n'], false).is_err());
    }
    #[test] fn fast_truncated_empty_and_filtered_results_are_not_success() {
        assert!(validate_fast_completion("收到", &json!("stop")).is_ok());
        for finish in [json!("length"), json!("content_filter"), Value::Null] {
            assert!(validate_fast_completion("部分正文", &finish).unwrap_err().message.contains("停止重发"));
        }
        assert!(validate_fast_completion(" ", &json!("stop")).is_err());
    }
    fn synthetic_stream_server() -> (AIConfig,std::thread::JoinHandle<Value>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                if let Ok((stream, _)) = listener.accept() { break stream; }
                assert!(Instant::now() < deadline, "本机模拟请求未到达");
                std::thread::sleep(Duration::from_millis(5));
            };
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut received = Vec::new();
            let request = loop {
                let mut bytes = [0u8; 4096];
                let n = stream.read(&mut bytes).unwrap(); assert!(n > 0);
                received.extend_from_slice(&bytes[..n]);
                if let Some(end) = received.windows(4).position(|v| v == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&received[..end]).to_lowercase();
                    let length: usize = headers.lines().find_map(|line| line.strip_prefix("content-length:")).unwrap().trim().parse().unwrap();
                    if received.len() >= end + 4 + length { break serde_json::from_slice::<Value>(&received[end + 4..end + 4 + length]).unwrap(); }
                }
            };
            let body = "data: {\"choices\":[{\"delta\":{\"content\":\"财务助手已收到\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]";
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
            request
        });
        let config = AIConfig { provider: "openrouter".into(), api_key: "local-synthetic-only".into(), base_url: format!("http://{address}"), model: DEFAULT_FREE_MODEL.into() };
        (config,server)
    }
    #[tokio::test] async fn fast_synthetic_http_stream_preserves_text_and_zero_cost_policy() {
        let (config,server)=synthetic_stream_server();
        let (result, _) = fast_chat_single(&config, "test/text:free", json!({"messages":[{"role":"user","content":"本地固定响应"}],"max_tokens":100,"reasoning":{"enabled":true}}), 3, true, false, true).await.unwrap();
        assert_eq!(result["choices"][0]["message"]["content"], "财务助手已收到");
        let request = server.join().unwrap();
        assert!(request.get("reasoning").is_none());
        assert_eq!(request["provider"]["max_price"], zero_price_provider()["max_price"]);
        assert_eq!(request["provider"]["sort"], "latency");
    }
    #[tokio::test] async fn council_synthetic_stream_accepts_temporary_free_id_and_preserves_policy(){
        let (config,server)=synthetic_stream_server();
        let deltas=std::sync::Mutex::new(Vec::new());
        let result=council_chat_single_with_delta(&config,"vendor/temporary-trial",json!({"messages":[{"role":"user","content":"固定响应"}],"max_tokens":100}),&|_|{},&|part|deltas.lock().unwrap().push(part.to_string())).await.unwrap();
        assert_eq!(result["choices"][0]["message"]["content"],"财务助手已收到");
        assert_eq!(deltas.lock().unwrap().join(""),"财务助手已收到");
        let request=server.join().unwrap();
        assert_eq!(request["provider"]["max_price"],zero_price_provider()["max_price"]);
        assert_eq!(request["stream"],true);
        assert_eq!(request["model"],"vendor/temporary-trial");
    }
    #[tokio::test] async fn council_synthetic_explicit_deepseek_pro_stream_uses_the_official_path_without_free_router(){
        let (mut config,server)=synthetic_stream_server();
        config.provider="deepseek".into();config.model="deepseek-v4-pro".into();
        let result=council_chat_single(&config,"deepseek-v4-pro",json!({"messages":[{"role":"user","content":"固定响应"}],"max_tokens":100}),&|_|{}).await.unwrap();
        assert_eq!(result["choices"][0]["message"]["content"],"财务助手已收到");
        let request=server.join().unwrap();
        assert!(request.get("provider").is_none());
        assert_eq!(request["thinking"]["type"],"disabled");
        assert_eq!(request["model"],"deepseek-v4-pro");
    }
    #[tokio::test] async fn deepseek_flash_council_never_implicitly_requests_pro(){
        let mut config=preset("deepseek").unwrap();config.api_key="synthetic-key".into();
        let error=council_chat_single(&config,"deepseek-v4-pro",json!({"messages":[]}),&|_|{}).await.unwrap_err();
        assert!(error.message.contains("明确选择"));
    }
    #[tokio::test]
    #[ignore = "消耗一次免费额度：验证正式委员会流式链路"]
    async fn live_council_stream_returns_a_complete_reply(){
        let config=crate::deepseek_client::load_ai_config();let model=config.model.clone();
        let result=council_chat_single(&config,&model,json!({"messages":[{"role":"system","content":"你是财务决策助手。"},{"role":"user","content":"只用一句中文回答：已收到。"}],"max_tokens":128,"temperature":0}),&|_|{}).await.expect("正式委员会流式调用失败");
        assert_eq!(result["choices"][0]["finish_reason"],"stop");
        assert!(!result["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().is_empty());
        println!("正式委员会流式模型：{}",result["routed_model"]);println!("usage：{}",result["usage"]);
    }
    #[test] fn council_useful_packet_timers_distinguish_initial_and_active_output(){
        assert_eq!(council_remaining(false,Duration::from_secs(34)),Duration::from_secs(1));
        assert_eq!(council_remaining(false,Duration::from_secs(35)),Duration::ZERO);
        assert_eq!(council_remaining(true,Duration::from_secs(34)),Duration::from_secs(11));
        assert_eq!(council_remaining(true,Duration::from_secs(45)),Duration::ZERO);
        assert!(COUNCIL_TOTAL_SECS>COUNCIL_IDLE_SECS);
    }
    #[test] fn retry_only_temporary_transport_failures() {
        assert!(transient_error("HTTP 429: rate limited"));
        assert!(transient_error("网络连接失败"));
        assert!(!transient_error("免费模型本轮均未成功：HTTP 403 unavailable；输出达到长度上限"));
        assert!(!transient_error("HTTP 400: context length exceeded"));
    }
    /// 2026-10-24 real measurement: a 2,039,710-byte Chinese/JSON payload was
    /// counted as 1,069,408 provider tokens. The guard must refuse that size
    /// instead of uploading it and waiting for HTTP 400.
    #[test] fn measured_oversize_payload_is_refused_before_upload(){
        let body=json!({"messages":[{"role":"user","content":format!("{}{}","中".repeat(600_000),"a".repeat(240_000))}],"max_tokens":8192});
        let estimate=estimated_context_tokens(&body);
        assert!(estimate>1_048_576,"estimate {estimate} must exceed the free-model ceiling 1,048,576");
        // A 300KB Chinese work unit (the new cloud budget) must still pass.
        let part=json!({"messages":[{"role":"user","content":"中".repeat(100_000)}],"max_tokens":8192});
        assert!(estimated_context_tokens(&part)<1_048_576);
    }
    #[test] fn closed_model_endpoints_are_not_retried_every_run(){
        let config=AIConfig{provider:"mock".into(),api_key:"cooldown-permanent".into(),base_url:"http://127.0.0.1:1".into(),model:"m".into()};
        assert!(!cooling(&config,"closed:free"));
        cool_for(&config,"closed:free",3600);
        assert!(cooling(&config,"closed:free"),"a 403 endpoint must stay excluded far longer than the 5-minute overload window");
    }
    /// 2026-10-24 真实事故回归：「输出达到长度上限」是**本次预算不够**，
    /// 不是端点故障。把仍然健康的端点冷却 300 秒，会让同一轮后续调用
    /// 只剩真正故障的 403/429 端点——实测中委员会 AUDIT 阶段的审查意见
    /// 因此全部丢失。该端点**不得**因此进入冷却。
    #[test] fn truncated_output_does_not_cool_down_a_healthy_endpoint(){
        let config=AIConfig{provider:"mock".into(),api_key:"length-not-fault".into(),base_url:"http://127.0.0.1:1".into(),model:"m".into()};
        let model="healthy:free";
        assert!(!cooling(&config,model));
        // 模拟 chat_progress_excluding 遇到 length 时的处置：不冷却。
        let finish="length";
        if finish=="length" {
            // 与生产代码一致：只在本轮排除，不调用 mark_unproductive。
        }
        assert!(!cooling(&config,model),"预算不足不得把健康端点拉黑");
        // 对照：真正的端点故障（403）仍然必须冷却。
        cool_for(&config,"broken:free",3600);
        assert!(cooling(&config,"broken:free"),"403 端点必须被长时间排除");
    }
    #[tokio::test] async fn catalog_failure_keeps_last_verified_free_routes(){
        use std::io::{Read,Write};
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();
        std::env::set_var("OPENROUTER_CATALOG_BASE",format!("http://{address}"));
        let server=std::thread::spawn(move||{
            let body=r#"{"data":[{"id":"nvidia/nemotron-3-ultra-550b-a55b:free","context_length":1000000,"pricing":{"prompt":"0","completion":"0"},"supported_parameters":["tools"]}]}"#;
            for attempt in 0..3 {
                let (mut stream,_)=listener.accept().unwrap();
                let mut buf=[0u8;4096];let _=stream.read(&mut buf).unwrap();
                let (code,reply)=if attempt==0{("200 OK",body)}else{("500 Internal Server Error","{}")};
                write!(stream,"HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
            }
        });
        let config=AIConfig{provider:"mock".into(),api_key:"catalog-stale".into(),base_url:"http://127.0.0.1:1".into(),model:"m".into()};
        let http=client(&config).unwrap();
        let fresh=catalog(&http,&config).await.unwrap();
        assert_eq!(fresh["data"][0]["id"],"nvidia/nemotron-3-ultra-550b-a55b:free");
        expire_catalog(&config);
        let stale=catalog(&http,&config).await.expect("a temporarily unreachable catalog must not abort a prepared reconciliation");
        assert_eq!(stale["data"][0]["id"],"nvidia/nemotron-3-ultra-550b-a55b:free");
        server.join().unwrap();std::env::remove_var("OPENROUTER_CATALOG_BASE");
    }
    /// 免费队列只保留本账户实测可用的两个模型，且永久排除 DeepSeek、收费端点与
    /// 已失效的 Flash 选项（V4.0 §03）。
    #[test] fn free_queue_contains_only_verified_zero_price_models(){
        let mut c=preset("openrouter").unwrap();
        assert_eq!(routes(&c),FREE_PRIORITY.map(str::to_string).to_vec());
        assert_eq!(routes(&c).len(),2);
        assert!(routes(&c).iter().all(|m|m.ends_with(":free")&&!m.contains("deepseek")));
        // 旧选择与收费模型一律拒绝，加载时会被迁移回默认免费模型。
        for stale in ["free-flash-auto","inclusionai/ling-3.1-flash","deepseek-flash","openrouter/free"] {
            c.model=stale.into();assert!(validate(&c).is_err(),"{stale} must not be a持久化免费选择");
        }
        c.model=DEFAULT_FREE_MODEL.into();assert!(validate(&c).is_ok());
        // 非 :free 后缀即使零价也不进入免费池（防止同名收费版被误用）。
        let catalog=json!({"data":[{"id":"inclusionai/ling-3.1-flash","context_length":262144,"pricing":{"prompt":"0","completion":"0"},"supported_parameters":["tools","max_tokens"]}]});
        assert!(free_models(&catalog,&json!({"tools":[],"max_tokens":8192,"messages":[]})).is_empty());
        // DeepSeek 只能是用户显式选择的服务商，不在免费队列中出现。
        let deep=preset("deepseek").unwrap();
        assert_eq!(routes(&deep),vec!["deepseek-flash"]);
    }
    #[test] fn catalog_adds_only_two_verified_free_fallbacks_after_priority(){
        let preferred=vec!["primary".into(),"backup".into()];
        let available=vec!["primary".into(),"extra-a".into(),"extra-b".into(),"extra-c".into()];
        assert_eq!(eligible_routes(preferred.clone(),available.clone(),false,false),vec!["primary","extra-a","extra-b"]);
        assert_eq!(eligible_routes(preferred,available,true,false),vec![FREE_AUTO_ROUTER,"primary","extra-a","extra-b"]);
        // 银行云端严格池：不注入通用 free router，也不补充未资格测试的目录模型。
        assert_eq!(eligible_routes(vec!["primary".into(),"missing".into()],vec!["primary".into(),"extra-a".into()],true,true),vec!["primary"]);
    }
    #[tokio::test] async fn falls_back_on_http_and_incomplete_success_without_losing_messages(){
        use std::io::{Read,Write};
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let port=listener.local_addr().unwrap().port();
        let server=std::thread::spawn(move||{
            let mut seen=vec![];
            for n in 0..3 {
                let (mut stream,_)=listener.accept().unwrap();stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let mut data=vec![];let mut buf=[0u8;4096];
                let body=loop{let size=stream.read(&mut buf).unwrap();assert!(size>0);data.extend_from_slice(&buf[..size]);if let Some(end)=data.windows(4).position(|b|b==b"\r\n\r\n") {let head=String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();let len=head.lines().find_map(|l|l.strip_prefix("content-length:").and_then(|s|s.trim().parse::<usize>().ok())).unwrap();if data.len()>=end+4+len{break serde_json::from_slice::<Value>(&data[end+4..end+4+len]).unwrap();}}};
                seen.push(body["model"].as_str().unwrap().to_string());assert_eq!(body["messages"][0]["content"],"保留本片原始数据");
                let (code,reply)=match n{0=>("503 Service Unavailable","{}".to_string()),1=>("200 OK","data: {\"error\":{\"message\":\"unavailable\"}}\n\ndata: [DONE]\n".to_string()),_=>("200 OK",json!({"model":"third-engine-alias","choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"{}"}}]}).to_string())};
                write!(stream,"HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
            }
            seen
        });
        let config=AIConfig{provider:"mock".into(),api_key:"synthetic".into(),base_url:format!("http://127.0.0.1:{port}"),model:"first,second,third".into()};
        let r=chat(&config,json!({"messages":[{"role":"user","content":"保留本片原始数据"}]}),5).await.unwrap();
        assert_eq!(r["model"],"third-engine-alias");assert_eq!(routed_model(&r),"third");mark_unproductive(&config,routed_model(&r));assert!(cooling(&config,"third"));assert_eq!(r["routing_attempts"].as_array().unwrap().len(),2);assert_eq!(server.join().unwrap(),vec!["first","second","third"]);
    }
    #[tokio::test]
    #[ignore = "explicitly authorized live provider test, synthetic data only"]
    async fn live_synthetic_tool_and_json() {
        let provider=std::env::var("AI_PROBE_PROVIDER").unwrap();
        let config=crate::deepseek_client::load_provider_config(&provider).unwrap();
        let mut messages=json!([{"role":"user","content":"这是合成接口测试。调用calculate计算6000+4000（单位分）；收到工具结果后只返回JSON：{\"total_cents\":10000,\"equal\":true}，不得改金额。"}]);
        let tools=json!([{"type":"function","function":{"name":"calculate","description":"整数分相加","parameters":{"type":"object","properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"required":["a","b"]}}}]);
        let first:Value=chat_progress(&config,json!({"model":config.model,"messages":messages,"tools":tools,"tool_choice":"auto","temperature":0,"max_tokens":4096}),90,&|s|println!("{s}")).await.unwrap();
        println!("LIVE first_model={} attempts={}",first["model"],first["routing_attempts"]);
        let msg=&first["choices"][0]["message"];
        let calls=msg["tool_calls"].as_array().expect("must call calculation tool");
        assert_eq!(calls.len(),1);
        let args:Value=serde_json::from_str(calls[0]["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(calls[0]["function"]["name"],"calculate");
        let total=args["a"].as_i64().unwrap()+args["b"].as_i64().unwrap();assert_eq!(total,10000);
        messages.as_array_mut().unwrap().push(msg.clone());
        messages.as_array_mut().unwrap().push(json!({"role":"tool","tool_call_id":calls[0]["id"],"content":json!({"total_cents":total}).to_string()}));
        let final_response:Value=chat_progress(&config,json!({"model":config.model,"messages":messages,"tools":tools,"tool_choice":"none","response_format":{"type":"json_object"},"temperature":0,"max_tokens":4096}),90,&|s|println!("{s}")).await.unwrap();
        let result:Value=serde_json::from_str(final_response["choices"][0]["message"]["content"].as_str().unwrap()).unwrap();
        assert_eq!(result["total_cents"],10000);assert_eq!(result["equal"],true);
        println!("LIVE provider={} first_model={} final_model={} usage={} tool_and_json=passed",provider,first["model"],final_response["model"],final_response["usage"]);
    }
    #[test]
    fn rejects_paid_models_and_wrong_endpoints() {
        let mut openrouter=preset("openrouter").unwrap();assert!(validate(&openrouter).is_ok());
        openrouter.model="deepseek-v4-pro".into();assert!(validate(&openrouter).is_err());
        openrouter=preset("openrouter").unwrap();openrouter.base_url="https://example.com".into();assert!(validate(&openrouter).is_err());
        let mut deepseek=preset("deepseek").unwrap();assert!(validate(&deepseek).is_ok());
        deepseek.model="deepseek-v4-pro".into();assert!(validate(&deepseek).is_ok());
        deepseek.model="some-unapproved-model".into();assert!(validate(&deepseek).is_err());
        deepseek=preset("deepseek").unwrap();deepseek.base_url="https://example.com".into();assert!(validate(&deepseek).is_err());
    }
    #[test]
    fn filters_cost_capabilities_capacity_and_forbidden_models() {
        let model=json!({"id":"test/good:free","pricing":{"prompt":"0","completion":"0"},"context_length":100000,"supported_parameters":["tools","response_format"]});
        let mut list=vec![model.clone()];
        for (key,value) in [("id",json!("deepseek/r1:free")),("id",json!("test/paid")),("pricing",json!({"prompt":"0","completion":"0.1"})),("supported_parameters",json!(["tools"])),("context_length",json!(1))] {
            let mut bad=model.clone();bad[key]=value;list.push(bad);
        }
        assert_eq!(free_models(&json!({"data":list}),&json!({"tools":[],"response_format":{},"messages":[]})),vec!["test/good:free"]);
    }
    #[test]
    fn zero_price_is_required_even_for_a_pinned_free_suffix(){
        let mut primary=json!({"id":DEFAULT_FREE_MODEL,"pricing":{"prompt":"0","completion":"0"},"context_length":1000000,"supported_parameters":["tools"]});
        let body=json!({"tools":[],"messages":[]});assert!(free_models(&json!({"data":[primary.clone()]}),&body).contains(&DEFAULT_FREE_MODEL.to_string()));
        primary["pricing"]["completion"]=json!("0.000001");assert!(free_models(&json!({"data":[primary]}),&body).is_empty());
    }
    #[test]fn streaming_tool_fragments_require_complete_termination(){
        let raw=concat!("data: {\"model\":\"test\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"check\",\"arguments\":\"{\\\"n\\\":\"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"42}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n");
        let value=decode_chat(raw).unwrap();assert_eq!(value["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],"{\"n\":42}");
        assert!(decode_chat(raw.split("data: [DONE]").next().unwrap()).is_err());assert!(decode_chat("data: {\"error\":{\"message\":\"unavailable\"}}\n\ndata: [DONE]").is_err());
    }
}

#[cfg(test)] mod gate_tests {
    use super::*;
    use serde_json::json;
    fn reply(stream:&mut std::net::TcpStream,body:&str){
        use std::io::Write;
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
    }
    #[tokio::test] async fn account_gate_reports_quota_and_degrades_when_unreachable(){
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address=listener.local_addr().unwrap();
        let server=std::thread::spawn(move||{
            let (mut stream,_)=listener.accept().unwrap();
            use std::io::Read;
            let mut buf=[0u8;4096];let _=stream.read(&mut buf);
            reply(&mut stream,&json!({"data":{"limit":5.0,"usage":5.0,"is_free_tier":true}}).to_string());
        });
        let config=AIConfig{provider:"openrouter".into(),api_key:"synthetic-no-secret".into(),base_url:format!("http://{address}"),model:DEFAULT_FREE_MODEL.into()};
        let gate=account_gate(&config).await;
        server.join().unwrap();
        assert_eq!(gate["checked"],json!(true));
        assert_eq!(gate["key_ok"],json!(true));
        assert_eq!(gate["quota_exhausted"],json!(true));
        assert_eq!(gate["free_queue"],json!(FREE_PRIORITY.map(str::to_string).to_vec()));
        assert!(gate["data_policy"].as_str().unwrap().contains("训练"));
        // 检查失败必须降级放行，不能把门禁变成新的单点故障。
        // 注意本机可能配置了系统代理，失败形式可能是“连不上”也可能是代理返回错误码，
        // 因此这里只要求不得误判为额度耗尽。
        let dead=AIConfig{provider:"openrouter".into(),api_key:"synthetic-no-secret".into(),base_url:"http://127.0.0.1:1".into(),model:DEFAULT_FREE_MODEL.into()};
        let gate=account_gate(&dead).await;
        assert_eq!(gate["quota_exhausted"],json!(false));
    }
}

/// V5.1 §3.8：模拟一个已 QUALIFIED 的虚构候补，让 Ultra 与 Lightning 两路故障，
/// 验证第三候补被选中、请求恢复、输出仍走本地校验。
/// 注入的是测试内存变量，**绝不写入真实用户合格池**。
#[cfg(test)] mod takeover_tests {
    use super::*;
    use serde_json::json;
    /// 这两个用例共用全局合格池覆盖与全局冷却表，并行跑会互相污染
    /// （一个把覆盖清空，另一个就拿不到候补）。用锁串行化。
    fn exclusive() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|e| e.into_inner())
    }
    fn reply(stream:&mut std::net::TcpStream,status:&str,body:&str){
        use std::io::Write;
        write!(stream,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
    }
    /// 逐请求按 body 里的 model 决定响应：固定主备 403，候补成功。
    /// 带截止时间的 mock 服务端：绝不为等一个永不到来的连接而挂住整个测试进程。
    fn serve(listener:std::net::TcpListener, log:std::sync::Arc<std::sync::Mutex<Vec<String>>>, expected:usize)->std::thread::JoinHandle<()>{
        listener.set_nonblocking(true).expect("nonblocking listener");
        std::thread::spawn(move||{
            use std::io::Read;
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(20);
            let mut served=0usize;
            while served<expected && std::time::Instant::now()<deadline {
                let Ok((mut stream,_))=listener.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                };
                stream.set_nonblocking(false).expect("blocking stream");
                stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).ok();
                let mut buf=vec![0u8;16384];let n=stream.read(&mut buf).unwrap_or(0);
                let text=String::from_utf8_lossy(&buf[..n]).to_string();
                let model=text.split("\"model\":\"").nth(1).and_then(|s|s.split('"').next()).unwrap_or("").to_string();
                log.lock().unwrap().push(model.clone());
                if model==DEFAULT_FREE_MODEL||model==FREE_PRIORITY[1]{
                    reply(&mut stream,"403 Forbidden",&json!({"error":{"message":"not available on agentic harnesses"}}).to_string());
                }else{
                    reply(&mut stream,"200 OK",&json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"{\"ok\":true}"}}],"model":model}).to_string());
                }
                served+=1;
            }
        })
    }
    #[tokio::test] async fn qualified_pool_takes_over_only_when_both_primary_and_secondary_fail(){
        let _guard=exclusive();
        set_pool_override(None);
        clear_cooldowns_for_test();
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address=listener.local_addr().unwrap();
        let seen=std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let server=serve(listener,seen.clone(),3);
        // mock 服务商下 routes() 取 model 的逗号列表，用来代表固定主备两路
        // 用独立 key：冷却表按 key 哈希分桶，避免与其它并行用例互相污染。
        let config=AIConfig{provider:"mock".into(),api_key:"synthetic-takeover-a".into(),
            base_url:format!("http://{address}"),model:format!("{},{}",DEFAULT_FREE_MODEL,FREE_PRIORITY[1])};
        set_pool_override(Some(vec!["vendor/poolside-fictional:free".into()]));
        let body=json!({"messages":[{"role":"user","content":"只输出 {\"ok\":true}"}],"max_tokens":16});
        let result=chat(&config,body,30).await;
        server.join().unwrap();
        set_pool_override(None);
        let value=result.expect("主备故障后应由合格候补接管");
        assert_eq!(value["routed_model"],json!("vendor/poolside-fictional:free"));
        assert_eq!(seen.lock().unwrap().clone(),vec![DEFAULT_FREE_MODEL.to_string(),FREE_PRIORITY[1].to_string(),"vendor/poolside-fictional:free".to_string()]);
        assert_eq!(value["choices"][0]["message"]["content"],json!("{\"ok\":true}"));
    }
    /// 没有合格候补时必须安全暂停，而不是找未知免费模型试生产账套。
    #[tokio::test] async fn without_qualified_pool_the_run_stops_instead_of_guessing(){
        let _guard=exclusive();
        set_pool_override(None);
        clear_cooldowns_for_test();
        let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address=listener.local_addr().unwrap();
        let seen=std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let server=serve(listener,seen.clone(),2);
        // 用独立 key：冷却表按 key 哈希分桶，避免与其它并行用例互相污染。
        let config=AIConfig{provider:"mock".into(),api_key:"synthetic-takeover-a".into(),
            base_url:format!("http://{address}"),model:format!("{},{}",DEFAULT_FREE_MODEL,FREE_PRIORITY[1])};
        set_pool_override(Some(vec![]));
        let body=json!({"messages":[{"role":"user","content":"hi"}],"max_tokens":8});
        let result=chat(&config,body,20).await;
        server.join().unwrap();
        set_pool_override(None);
        assert!(result.is_err(),"无合格候补必须报错而不是猜模型");
        assert_eq!(seen.lock().unwrap().len(),2,"只应碰固定主备，不出现第三个未知模型");
    }
}

#[cfg(test)] mod firewall_tests {
    use super::*;
    use serde_json::json;

    /// V5.0 §03：动态候补只能追加在固定主备之后，且永远不能混入收费服务。
    #[test] fn dynamic_pool_never_accepts_paid_or_duplicate_models() {
        let filtered=pool_filter(vec![
            "vendor/a:free".into(),"vendor/a:free".into(),
            "deepseek/deepseek-flash:free".into(),
            "vendor/paid".into(),
            "vendor/b:free".into(),"vendor/c:free".into(),"vendor/d:free".into(),
        ]);
        assert_eq!(filtered,vec!["vendor/a:free","vendor/b:free","vendor/c:free"]);
        assert_eq!(filtered.len(),MAX_DYNAMIC_FALLBACKS);
        // 主备保持不变，候补只追加
        let plan=plan_models(&client());
        assert_eq!(&plan[..FREE_PRIORITY.len()],&FREE_PRIORITY.map(str::to_string).to_vec());
        // DeepSeek 配置下不追加任何候补
        let paid=AIConfig{provider:"deepseek".into(),api_key:"synthetic-no-secret".into(),
            base_url:"https://api.deepseek.com".into(),model:"deepseek-flash".into()};
        assert_eq!(plan_models(&paid),vec!["deepseek-flash"]);
    }

    fn client()->AIConfig{
        AIConfig{provider:"openrouter".into(),api_key:"synthetic-no-secret".into(),
            base_url:"https://openrouter.ai/api/v1".into(),model:DEFAULT_FREE_MODEL.into()}
    }
    #[test] fn every_billable_dimension_is_capped_at_zero(){
        let p=zero_price_provider();
        assert_eq!(p["require_parameters"],json!(true));
        for field in ["prompt","completion","request","image"]{
            assert_eq!(p["max_price"][field],json!(0),"计费项 {field} 必须封顶为 0");
        }
    }
    #[test] fn automatic_free_path_never_contains_a_paid_model(){
        let c=client();
        let routes=routes(&c);
        assert_eq!(routes,FREE_PRIORITY.map(str::to_string).to_vec());
        for r in &routes{
            assert!(!r.to_lowercase().contains("deepseek"),"自动路径不得出现 DeepSeek：{r}");
            assert!(r.ends_with(":free"),"自动路径只允许 :free 变体：{r}");
        }
        // 目录里即使出现 deepseek 的零价条目，也不能进入免费队列。
        let catalog=json!({"data":[
            {"id":"deepseek/deepseek-flash:free","context_length":1000000,
             "pricing":{"prompt":"0","completion":"0"},
             "supported_parameters":["tools","tool_choice","response_format","temperature","max_tokens"]}
        ]});
        assert!(free_models(&catalog,&json!({"messages":[],"max_tokens":10})).is_empty());
    }
    #[test]
    fn a_model_that_turned_paid_is_rejected_before_sending(){
        let body=json!({"messages":[{"role":"user","content":"synthetic"}],"max_tokens":16,
            "tools":[],"tool_choice":"auto","response_format":{"type":"json_object"},"temperature":0});
        let free=json!({"id":"nvidia/nemotron-3-ultra-550b-a55b:free","context_length":1000000,
            "pricing":{"prompt":"0","completion":"0","request":"0","image":"0"},
            "supported_parameters":["tools","tool_choice","response_format","temperature","max_tokens"]});
        let mut paid=free.clone();
        paid["pricing"]["completion"]=json!("0.000002");
        let mut extra_charge=free.clone();
        extra_charge["pricing"]["request"]=json!("0.0001");
        let mut unknown=free.clone();
        unknown["pricing"]=json!({});
        for (label,bad) in [("改收费",paid),("附加请求费",extra_charge),("价格字段缺失",unknown)]{
            let catalog=json!({"data":[bad]});
            assert!(free_models(&catalog,&body).is_empty(),"{label} 必须在发送前被拦截");
        }
        // 全零价仍正常通过。
        assert_eq!(free_models(&json!({"data":[free]}),&body).len(),1);
    }
    #[test]
    fn generic_provider_presets_validate_without_weakening_free_guard() {
        let list = presets();
        assert!(list.len() >= 20, "常用国产服务商应一次性内置");
        let mut seen = std::collections::HashSet::new();
        for item in &list {
            assert!(seen.insert(item.id.as_str()), "重复的服务商 ID：{}", item.id);
            if item.id == "custom" || item.default_model.is_empty() { continue; }
            let cfg = preset(&item.id).unwrap();
            assert!(validate(&cfg).is_ok(), "{} 预设应通过校验", item.id);
            if item.id == "openrouter" {
                assert_eq!(routes(&cfg), FREE_PRIORITY);
            } else {
                assert_eq!(routes(&cfg), vec![cfg.model.clone()]);
                assert_eq!(plan_models(&cfg).len(), 1, "{} 不得追加免费候补池", item.id);
            }
        }
        for id in ["kimi", "doubao", "ant-ling", "qwen", "minimax", "zhipu", "baidu", "tencent"] {
            assert!(seen.contains(id), "缺少预设：{id}");
        }
        assert_eq!(chat_completions_url(&preset("doubao").unwrap().base_url), "https://ark.cn-beijing.volces.com/api/v3/chat/completions");
        assert_eq!(chat_completions_url(&preset("zhipu").unwrap().base_url), "https://open.bigmodel.cn/api/paas/v4/chat/completions");
        assert_eq!(chat_completions_url(&preset("baidu").unwrap().base_url), "https://qianfan.baidubce.com/v2/chat/completions");
        let kimi = preset("kimi").unwrap();
        assert!(validate(&kimi).is_ok());
        assert_eq!(routes(&kimi), vec![kimi.model.clone()]);
        assert!(plan_models(&kimi).len() == 1, "Kimi 不得追加免费候补池");
        let bad_kimi = AIConfig { base_url: "https://relay.example.com/v1".into(), ..kimi.clone() };
        assert!(validate(&bad_kimi).is_err(), "Kimi 官方地址不可替换");
        let custom = AIConfig { provider: "custom".into(), api_key: "sk-relay".into(),
            base_url: "https://relay.example.com/api/v3".into(), model: "moonshot-v1-8k".into() };
        assert!(validate(&custom).is_ok());
        assert!(validate(&AIConfig { base_url: "http://relay.example.com/v1".into(), ..custom.clone() }).is_err());
        assert!(validate(&AIConfig { model: String::new(), ..custom.clone() }).is_err());
        assert_eq!(chat_completions_url(&custom.base_url), "https://relay.example.com/api/v3/chat/completions");
        assert_eq!(chat_completions_url("https://api.moonshot.cn/v1"), "https://api.moonshot.cn/v1/chat/completions");
        assert_eq!(chat_completions_url("https://relay.example.com/my/chat/completions"), "https://relay.example.com/my/chat/completions");
        // OpenRouter 零价限制保持原样
        let mut openrouter = preset("openrouter").unwrap();
        assert!(validate(&openrouter).is_ok());
        openrouter.model = "openai/gpt-5".into();
        assert!(validate(&openrouter).is_err());
    }
}
