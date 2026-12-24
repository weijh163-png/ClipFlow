use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, RwLock,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

mod czsc_engine;
mod v2_indicators;
mod v2_signal;
mod v2_backtest;
mod v2_data;
mod model_matching;
mod market_index;
mod market_odds;
mod steady;
mod structure;
mod structure_index;
mod report_reuse;
pub(super) mod mobile;

const WINDOW: &str = "stock-research";
static STOCK_WINDOW_ACCESS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const AGENTS: &str = "3a9171182304e87042743dde245c64922e04ed96";
const DATA: &str = "0121f1ed0fa44025c13f96cb8b03062b31fc3938";
const MAX_COMPONENT: u64 = 1024 * 1024 * 1024;
const STOCK_MODELS: [(&str, &str); 9] = [
    (
        "nvidia/nemotron-3.5-lightning:free",
        "NVIDIA Nemotron 3.5 Lightning",
    ),
    (
        "nvidia/nemotron-3-ultra-550b-a55b:free",
        "NVIDIA Nemotron 3 Ultra",
    ),
    (
        "baidu/ernie-5.5-flash-preview:free",
        "百度 ERNIE 5.5 Flash Preview",
    ),
    ("google/gemma-4-26b-a4b-it:free", "Google Gemma 4 26B A4B"),
    ("google/gemma-4-31b-it:free", "Google Gemma 4 31B"),
    (
        "nvidia/nemotron-3.5-super-vl:free",
        "NVIDIA Nemotron 3.5 Super VL",
    ),
    ("recursive/flint-v1.1:free", "Recursive Flint 1.1"),
    ("particle-ai/particle-1:free", "Particle AI Particle-1"),
    (
        "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning:free",
        "NVIDIA Nemotron 3 Nano Omni",
    ),
];
const QUICK_MODEL: &str = STOCK_MODELS[0].0;
const DEEP_MODEL: &str = STOCK_MODELS[1].0;
const ANALYSTS: [&str; 7] = [
    "market",
    "social",
    "news",
    "fundamentals",
    "policy",
    "hot_money",
    "lockup",
];
const GRAPH_ROLES: [&str; 9] = [
    "quality_gate",
    "bull",
    "bear",
    "research_manager",
    "trader",
    "risk_aggressive",
    "risk_neutral",
    "risk_conservative",
    "portfolio_manager",
];
static RESEARCH_WORKER: Worker = Worker::new();
static SCREEN_WORKER: Worker = Worker::new();
static MINUTE_WORKER: Worker = Worker::new();
static QUOTE_WORKER: Worker = Worker::new();
static CATALOG_WORKER: Worker = Worker::new();
static MARKET_WORKER: Worker = Worker::new();
static ETF_WORKER: Worker = Worker::new();
static COMPONENT_FILES: RwLock<()> = RwLock::new(());
static MODEL_CATALOG: Mutex<Option<ModelCatalog>> = Mutex::new(None);
static MODEL_EVALUATION: Mutex<Option<ModelEvaluation>> = Mutex::new(None);

struct ModelCatalog {
    account: [u8; 32],
    checked: Instant,
    eligible: Vec<String>,
}

struct ModelEvaluation {
    account: [u8; 32],
    checked: Instant,
    eligible: Vec<String>,
    report: Value,
}

fn cached_evaluation(account: [u8; 32], eligible: &[String]) -> Option<Value> {
    let locked = MODEL_EVALUATION.lock().ok()?;
    let saved = locked.as_ref().filter(|saved| saved.account == account
        && saved.eligible == eligible && saved.checked.elapsed() < Duration::from_secs(300))?;
    let mut report = saved.report.clone();
    report["cached"] = json!(true);
    Some(report)
}

struct Worker {
    active: Mutex<Option<Arc<AtomicBool>>>,
    child: Mutex<Option<Child>>,
}

impl Worker {
    const fn new() -> Self {
        Self { active: Mutex::new(None), child: Mutex::new(None) }
    }

    fn cancel(&self) {
        let Ok(active) = self.active.lock() else { return };
        let Some(signal) = active.as_ref() else { return };
        signal.store(true, Ordering::Relaxed);
        if let Ok(mut child) = self.child.lock() {
            if let Some(child) = child.as_mut() {
                let _ = child.kill();
            }
        }
    }
}

struct Operation {
    signal: Arc<AtomicBool>,
    worker: &'static Worker,
}

impl Operation {
    fn start() -> Result<Self, String> {
        Self::start_in(&RESEARCH_WORKER)
    }

    fn start_in(worker: &'static Worker) -> Result<Self, String> {
        let mut active = worker.active.lock().map_err(err)?;
        if active.is_some() {
            return Err("已有股票组件任务正在进行".into());
        }
        let signal = Arc::new(AtomicBool::new(false));
        *active = Some(signal.clone());
        Ok(Self { signal, worker })
    }

    fn check(&self) -> Result<(), String> {
        if self.signal.load(Ordering::Relaxed) {
            return Err("任务已取消".into());
        }
        Ok(())
    }
}

impl Drop for Operation {
    fn drop(&mut self) {
        if let Ok(mut active) = self.worker.active.lock() {
            active.take();
        }
    }
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(err)?.join(WINDOW))
}

fn require_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == WINDOW {
        Ok(())
    } else {
        Err("请从股票研判窗口操作".into())
    }
}

pub fn cancel() {
    RESEARCH_WORKER.cancel();
    SCREEN_WORKER.cancel();
    MINUTE_WORKER.cancel();
    QUOTE_WORKER.cancel();
    CATALOG_WORKER.cancel();
    MARKET_WORKER.cancel();
    ETF_WORKER.cancel();
}

fn entry_flag_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_config_dir().map_err(err)?.join("stock-entry-enabled"))
}

fn entry_enabled(app: &AppHandle) -> Result<bool, String> {
    match fs::metadata(entry_flag_path(app)?) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(err(error)),
    }
}

#[tauri::command]
pub fn stock_entry_visible(app: AppHandle) -> Result<bool, String> {
    entry_enabled(&app)
}

#[tauri::command]
pub async fn stock_set_entry_visible(window: WebviewWindow, visible: bool) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("请从主界面的常规设置修改。".into());
    }
    let _access = STOCK_WINDOW_ACCESS.lock().await;
    let app = window.app_handle();
    let flag = entry_flag_path(app)?;
    if visible {
        if let Some(directory) = flag.parent() {
            fs::create_dir_all(directory).map_err(err)?;
        }
        File::create(flag).map_err(err)?;
    } else {
        if let Some(research) = app.get_webview_window(WINDOW) {
            research.hide().map_err(err)?;
        }
        match fs::remove_file(flag) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(err(error)),
        }
    }
    Ok(visible)
}

#[tauri::command]
pub async fn stock_open(app: AppHandle) -> Result<(), String> {
    let _access = STOCK_WINDOW_ACCESS.lock().await;
    if !entry_enabled(&app)? {
        return Err("请先在设置的常规设置中开启 AI 股票研判。".into());
    }
    if let Some(window) = app.get_webview_window(WINDOW) {
        window.unminimize().map_err(err)?;
        window.show().map_err(err)?;
        return window.set_focus().map_err(err);
    }
    tauri::WebviewWindowBuilder::new(
        &app,
        WINDOW,
        tauri::WebviewUrl::App("stock-research.html".into()),
    )
    .title("AI 股票研判")
    .transparent(true)
    .inner_size(1100.0, 790.0)
    .min_inner_size(700.0, 540.0)
    .center()
    .build()
    .map_err(err)?;
    Ok(())
}

pub(super) async fn toggle_stock_window(app: &AppHandle) -> Result<(), String> {
    let _access = STOCK_WINDOW_ACCESS.lock().await;
    let Some(window) = app.get_webview_window(WINDOW) else { return Ok(()) };
    if !entry_enabled(app)? { return Ok(()); }
    if window.is_visible().map_err(err)? && !window.is_minimized().map_err(err)? {
        window.hide().map_err(err)
    } else {
        window.unminimize().map_err(err)?;
        window.show().map_err(err)?;
        window.set_focus().map_err(err)
    }
}

#[tauri::command]
pub async fn stock_set_opacity(window: WebviewWindow, percent: u8) -> Result<(), String> {
    if window.label() != WINDOW { return Err("请从股票研判窗口设置透明度。".into()); }
    if !(50..=100).contains(&percent) { return Err("不透明度应为 50% 至 100%。".into()); }
    super::notes::apply_window_opacity(window, f64::from(percent) / 100.0).await
}

fn validate_component(dir: &Path) -> Result<(), String> {
    let manifest: Value =
        serde_json::from_reader(File::open(dir.join("manifest.json")).map_err(|_| "缺少组件清单")?)
            .map_err(err)?;
    if manifest["schema"] != 1
        || manifest["agents"] != AGENTS
        || manifest["data"] != DATA
        || !dir.join("python/python.exe").is_file()
        || !dir
            .join("python/vendor/tradingagents/graph/trading_graph.py")
            .is_file()
        || !dir.join("python/vendor/a-stock-data/LICENSE").is_file()
        || !dir.join("python/vendor/stock_native_report.py").is_file()
        || !dir.join("licenses/TradingAgents-astock.txt").is_file()
        || !dir.join("requirements.lock").is_file()
    {
        return Err("组件不完整，或上游版本与程序不匹配".into());
    }
    Ok(())
}

fn component(root: &Path) -> PathBuf {
    let current = root.join("component");
    let previous = root.join("previous");
    if !current.exists() && previous.exists() {
        previous
    } else {
        current
    }
}

#[tauri::command]
pub fn stock_status(window: WebviewWindow) -> Result<Value, String> {
    require_window(&window)?;
    let path = component(&root(window.app_handle())?);
    let status = validate_component(&path);
    let config = openrouter_config()?;
    Ok(json!({
        "installed": status.is_ok(),
        "problem": if path.exists() { status.err() } else { None },
        "configured": !config.api_key.trim().is_empty(),
        "models": STOCK_MODELS.map(|(id, label)| json!({"id": id, "label": label})),
        "quick_default": QUICK_MODEL,
        "deep_default": DEEP_MODEL,
    }))
}

fn openrouter_config() -> Result<crate::deepseek_client::AIConfig, String> {
    let mut config = crate::deepseek_client::load_provider_config("openrouter")?;
    if config.api_key.trim().is_empty() {
        let current = crate::deepseek_client::load_ai_config();
        if current.provider == "openrouter" {
            config.api_key = current.api_key;
        }
    }
    Ok(config)
}

fn approved_model(id: &str) -> bool {
    STOCK_MODELS.iter().any(|(model, _)| *model == id)
}

fn cached_models(account: [u8; 32]) -> Option<Vec<String>> {
    MODEL_CATALOG
        .lock()
        .ok()?
        .as_ref()
        .filter(|catalog| {
            catalog.account == account && catalog.checked.elapsed() < Duration::from_secs(300)
        })
        .map(|catalog| catalog.eligible.clone())
}

#[tauri::command]
pub async fn stock_check_models(window: WebviewWindow, force_refresh: Option<bool>) -> Result<Vec<String>, String> {
    require_window(&window)?;
    let config = openrouter_config()?;
    if !force_refresh.unwrap_or(false) {
        if let Some(models) = cached_models(Sha256::digest(config.api_key.as_bytes()).into()) {
            return Ok(models);
        }
    }
    refresh_account_models(&window, &config).await
}

async fn refresh_account_models(
    window: &WebviewWindow,
    config: &crate::deepseek_client::AIConfig,
) -> Result<Vec<String>, String> {
    if config.api_key.trim().is_empty() {
        return Err("请先在全局 AI 设置保存 OpenRouter API Key".into());
    }
    let account = Sha256::digest(config.api_key.as_bytes()).into();
    let dir = root(window.app_handle())?;
    let operation = Operation::start_in(&CATALOG_WORKER)?;
    let catalog = if validate_component(&component(&dir)).is_ok() {
        let window = window.clone();
        let input = json!({"model_catalog":true,"quote_only":true,"api_key":config.api_key.trim()});
        tauri::async_runtime::spawn_blocking(move || research(window, dir, input, operation))
            .await
            .map_err(err)??
    } else {
        let catalog = read_catalog_before_component_install(config).await?;
        operation.check()?;
        catalog
    };
    if !catalog["data"].is_array() {
        return Err("OpenRouter 账号模型目录缺少模型列表。".into());
    }
    let mut eligible =
        crate::ai_provider::free_models(&catalog, &json!({"tools": [], "max_tokens": 4096}));
    eligible.retain(|model| approved_model(model));
    *MODEL_CATALOG.lock().map_err(err)? = Some(ModelCatalog {
        account,
        checked: Instant::now(),
        eligible: eligible.clone(),
    });
    Ok(eligible)
}

async fn read_catalog_before_component_install(
    config: &crate::deepseek_client::AIConfig,
) -> Result<Value, String> {
    let mut response = crate::ai_provider::client(config)?
        .get("https://openrouter.ai/api/v1/models/user")
        .header(reqwest::header::ACCEPT, "application/json")
        .bearer_auth(config.api_key.trim())
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "连接 OpenRouter 模型目录超时，请稍后重试。"
            } else {
                "连接 OpenRouter 模型目录失败，请检查网络或代理。"
            }
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 | 403 => format!("OpenRouter 拒绝访问账号模型目录（HTTP {status}），请检查密钥和工作区权限。"),
            429 => "OpenRouter 模型目录查询过于频繁，请稍后重试。".into(),
            _ => format!("OpenRouter 模型目录请求失败（HTTP {status}）。"),
        });
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| {
        if e.is_timeout() {
            "读取 OpenRouter 模型目录超时，请稍后重试。"
        } else {
            "OpenRouter 模型目录响应读取中断，请稍后重试。"
        }
    })? {
        if body.len() + chunk.len() > 4 * 1024 * 1024 {
            return Err("OpenRouter 模型目录响应过大。".into());
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| "OpenRouter 模型目录返回了无法识别的 JSON。".into())
}

#[tauri::command]
pub async fn stock_test_models(window: WebviewWindow, force_refresh: Option<bool>) -> Result<Value, String> {
    require_window(&window)?;
    let operation = Operation::start()?;
    let config = openrouter_config()?;
    let force_refresh = force_refresh.unwrap_or(false);
    let account = Sha256::digest(config.api_key.as_bytes()).into();
    let eligible = match (!force_refresh).then(|| cached_models(account)).flatten() {
        Some(cached) => cached,
        None => refresh_account_models(&window, &config).await?,
    };
    operation.check()?;
    if !force_refresh {
        if let Some(report) = cached_evaluation(account, &eligible) {
            return Ok(report);
        }
    }
    let report = model_matching::test_models(&window, &operation, &config, &eligible).await?;
    if report["complete"] == true {
        *MODEL_EVALUATION.lock().map_err(err)? = Some(ModelEvaluation {
            account, checked: Instant::now(), eligible, report: report.clone(),
        });
    }
    Ok(report)
}

#[tauri::command]
pub fn stock_archive_size(window: WebviewWindow, archive: PathBuf) -> Result<u64, String> {
    require_window(&window)?;
    let metadata = fs::metadata(archive).map_err(err)?;
    if !metadata.is_file() {
        return Err("请选择组件 ZIP 文件".into());
    }
    Ok(metadata.len())
}

fn progress(window: &WebviewWindow, message: Value) {
    let _ = window.emit_to(WINDOW, "stock-research-event", message);
}

#[tauri::command]
pub async fn stock_history(
    window: WebviewWindow,
    report_id: Option<String>,
) -> Result<Value, String> {
    require_window(&window)?;
    let dir = root(window.app_handle())?.join("reports");
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(report_id) = report_id {
            let id = uuid::Uuid::parse_str(&report_id).map_err(err)?;
            let file = File::open(dir.join(format!("{id}.jsonl"))).map_err(err)?;
            let events = BufReader::new(file).lines()
                .map_while(Result::ok)
                .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
                .filter(|event| event["kind"] != "progress").collect::<Vec<_>>();
            return Ok(json!(events));
        }
        if !dir.exists() { return Ok(json!([])); }
        let mut entries = fs::read_dir(dir).map_err(err)?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let id = uuid::Uuid::parse_str(path.file_stem()?.to_str()?).ok()?;
                if path.extension()?.to_str()? != "jsonl" { return None; }
                Some((entry.metadata().ok()?.modified().ok()?, id, path))
            }).collect::<Vec<_>>();
        entries.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        let entries = entries.into_iter().take(40).filter_map(|(stamp, id, path)| {
            let file = File::open(path).ok()?;
            let data = BufReader::new(file).lines().take(20).map_while(Result::ok)
                .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
                .find(|event| event["kind"] == "snapshot")?;
            let date: chrono::DateTime<chrono::Utc> = stamp.into();
            Some(json!({"id":id.to_string(),"date":date.to_rfc3339(),"name":data["data"]["name"],"code":data["data"]["code"]}))
        }).collect::<Vec<_>>();
        Ok(json!(entries))
    }).await.map_err(err)?
}

#[tauri::command]
pub async fn stock_install(
    window: WebviewWindow,
    archive: PathBuf,
    sha256: String,
) -> Result<(), String> {
    require_window(&window)?;
    let dir = root(window.app_handle())?;
    let operation = Operation::start()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _files = COMPONENT_FILES.write().map_err(err)?;
        fs::create_dir_all(&dir).map_err(err)?;
        let staging = dir.join(format!("install-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&staging).map_err(err)?;
        let result = install(&window, &operation, &archive, &sha256, &dir, &staging);
        let _ = fs::remove_dir_all(&staging);
        result
    })
    .await
    .map_err(err)?
}

fn install(
    window: &WebviewWindow,
    operation: &Operation,
    path: &Path,
    expected: &str,
    dir: &Path,
    staging: &Path,
) -> Result<(), String> {
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("请输入组件发布方提供的 SHA-256".into());
    }
    let mut file = File::open(path).map_err(err)?;
    let bytes = file.metadata().map_err(err)?.len();
    if bytes > MAX_COMPONENT {
        return Err("组件压缩包超过 1 GiB 安装上限".into());
    }
    progress(
        window,
        json!({"kind":"progress", "text":"校验安装包", "bytes":bytes}),
    );
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    loop {
        operation.check()?;
        let count = file.read(&mut buffer).map_err(err)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if !format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(expected) {
        return Err("安装包 SHA-256 不匹配".into());
    }
    file.rewind().map_err(err)?;
    let mut archive = zip::ZipArchive::new(file).map_err(err)?;
    let total = archive.len();
    if total > 50_000 {
        return Err("安装包文件数量超出限制".into());
    }
    let mut expanded = 0u64;
    for index in 0..total {
        operation.check()?;
        let mut entry = archive.by_index(index).map_err(err)?;
        let relative = entry.enclosed_name().filter(|path| path.components().all(|part| {
            matches!(part, std::path::Component::Normal(name) if name.to_str().is_some_and(|s| !s.contains(':') && !s.ends_with(['.', ' '])))
        })).ok_or("安装包含无效路径")?;
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err("安装包含符号链接".into());
        }
        expanded = expanded
            .checked_add(entry.size())
            .filter(|size| *size <= MAX_COMPONENT)
            .ok_or("组件解压体积超过 1 GiB 安装上限")?;
        let target = staging.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(target).map_err(err)?;
        } else {
            fs::create_dir_all(target.parent().ok_or("安装路径无效")?).map_err(err)?;
            let mut out = File::create_new(target).map_err(err)?;
            let declared = entry.size();
            let mut written = 0u64;
            loop {
                operation.check()?;
                let count = entry.read(&mut buffer).map_err(err)?;
                if count == 0 {
                    break;
                }
                written += count as u64;
                if written > declared {
                    return Err("安装包文件体积与清单不符".into());
                }
                out.write_all(&buffer[..count]).map_err(err)?;
            }
            if written != declared {
                return Err("安装包文件不完整".into());
            }
        }
        if index % 50 == 0 || index + 1 == total {
            progress(
                window,
                json!({"kind":"progress","text":"解压组件","completed":index + 1,"total":total,"bytes":bytes}),
            );
        }
    }
    validate_component(staging)?;
    operation.check()?;
    let current = dir.join("component");
    let previous = dir.join("previous");
    if current.exists() {
        if previous.exists() {
            fs::remove_dir_all(&previous).map_err(err)?;
        }
        fs::rename(&current, &previous).map_err(err)?;
    }
    if let Err(error) = fs::rename(staging, &current) {
        if previous.exists() {
            let _ = fs::rename(&previous, &current);
        }
        return Err(err(error));
    }
    if previous.exists() {
        let _ = fs::remove_dir_all(previous);
    }
    Ok(())
}

#[tauri::command]
pub async fn stock_remove(window: WebviewWindow, cache_only: bool) -> Result<(), String> {
    require_window(&window)?;
    let dir = root(window.app_handle())?;
    let operation = Operation::start()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _operation = operation;
        let _files = COMPONENT_FILES.write().map_err(err)?;
        let names: &[&str] = if cache_only {
            &["cache"]
        } else {
            &["component", "previous"]
        };
        for name in names {
            let path = dir.join(name);
            if path.exists() {
                fs::remove_dir_all(path).map_err(err)?;
            }
        }
        Ok(())
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub fn stock_cancel(window: WebviewWindow, market: Option<bool>, screen: Option<bool>) -> Result<(), String> {
    require_window(&window)?;
    if market.unwrap_or(false) {
        MARKET_WORKER.cancel();
    } else if screen.unwrap_or(false) {
        SCREEN_WORKER.cancel();
    } else {
        RESEARCH_WORKER.cancel();
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct ResearchRequest {
    symbol: String,
    period: String,
    deep: bool,
    quick_model: String,
    deep_model: String,
    quote_only: bool,
    #[serde(default)]
    local_only: bool,
    #[serde(default)]
    refresh_ai: bool,
    #[serde(default)]
    threshold: Option<f64>,
    #[serde(default)]
    peak_window: Option<u16>,
    debate_rounds: u8,
    risk_rounds: u8,
    call_budget: u8,
    analysts: Vec<String>,
    role_models: BTreeMap<String, String>,
}

fn resolve_stock_symbol(symbol: &str) -> Result<&str, String> {
    if !symbol
        .chars()
        .any(|ch| ('\u{3400}'..='\u{9fff}').contains(&ch))
    {
        return Ok(symbol);
    }
    let normalize = |value: &str| {
        value
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .flat_map(char::to_uppercase)
            .collect::<String>()
    };
    let query = normalize(symbol);
    let mut exact = Vec::new();
    let mut partial = Vec::new();
    for (code, name) in include_str!("../../stock-component/symbols.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
    {
        let normalized = normalize(name);
        if normalized == query {
            exact.push((code, name));
        } else if normalized.contains(&query) {
            partial.push((code, name));
        }
    }
    let matches = if exact.is_empty() { partial } else { exact };
    match matches.as_slice() {
        [(code, _)] => Ok(code),
        [] => Err("本地沪深京名录里未找到这个股票简称，请检查名称或直接输入 6 位代码。".into()),
        _ => {
            let candidates = matches
                .into_iter()
                .take(5)
                .map(|(code, name)| format!("{name} {code}"))
                .collect::<Vec<_>>()
                .join("、");
            Err(format!(
                "匹配到多只股票，请输入完整简称或代码。候选包括 {candidates}。"
            ))
        }
    }
}

fn show_saved_snapshot(window: &WebviewWindow, root: &Path, code: &str, period: &str) {
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return;
    }
    let Ok(entries) = fs::read_dir(root.join("reports")) else {
        return;
    };
    let mut reports = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()?.to_str()? != "jsonl" || !entry.file_type().ok()?.is_file() {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, path))
        })
        .collect::<Vec<_>>();
    reports.sort_unstable_by(|left, right| right.0.cmp(&left.0));
    for (_, path) in reports.into_iter().take(20) {
        let Ok(file) = File::open(path) else { continue };
        let report = BufReader::new(file)
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
            .find(|event| {
                event["kind"] == "report"
                    && event["data"]["code"] == code
                    && event["run"]["period"] == period
            });
        let Some(report) = report else { continue };
        let Some(observed) = report["data"]["observed"]
            .as_str()
            .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
        else {
            continue;
        };
        if !(0..=7).contains(&(chrono::Utc::now() - observed.to_utc()).num_days()) {
            continue;
        }
        let mut snapshot = report["data"].clone();
        snapshot["live"] = json!(false);
        snapshot["quote_delay"] = json!("上次保存的行情，正在刷新");
        if let Some(intraday) = snapshot.get_mut("intraday").and_then(Value::as_object_mut) {
            intraday.insert("live".into(), json!(false));
        }
        progress(
            window,
            json!({
                "kind":"snapshot", "data":snapshot,
                "cards":if period == "intraday" { json!({}) } else { report["cards"].clone() }
            }),
        );
        if let Some(value) = report["value"].as_object() {
            let mut value = value.clone();
            let local = value
                .get("localPlans")
                .cloned()
                .unwrap_or_else(|| json!({}));
            value.insert("plans".into(), local);
            value.insert("priceIssue".into(), json!("上次保存的行情，正在刷新"));
            progress(window, json!({"kind":"value","data":value,"period":period}));
        }
        if let Some(metrics) = report["screening"].as_object() {
            let mut metrics = metrics.clone();
            metrics.insert("cached".into(), json!(true));
            metrics.insert("stale".into(), json!(true));
            progress(window, json!({"kind":"screen","data":metrics}));
        }
        return;
    }
}

#[tauri::command]
pub async fn stock_run(window: WebviewWindow, request: ResearchRequest) -> Result<Value, String> {
    require_window(&window)?;
    let symbol = request.symbol.trim();
    if symbol.is_empty()
        || symbol.chars().count() > 32
        || symbol.chars().any(char::is_control)
        || !matches!(
            request.period.as_str(),
            "intraday"
                | "short"
                | "swing"
                | "long"
                | "ultra"
                | "shortTrade"
                | "swingTrade"
                | "midTrade"
                | "longTrade"
        )
    {
        return Err("请输入有效的 A 股代码或完整名称及研判周期".into());
    }
    let symbol = resolve_stock_symbol(symbol)?;
    let use_ai = !request.quote_only && !request.local_only;
    if use_ai && (!approved_model(&request.quick_model) || !approved_model(&request.deep_model)) {
        return Err("请选择股票研判支持的免费模型".into());
    }
    if !(1..=3).contains(&request.debate_rounds)
        || !(1..=3).contains(&request.risk_rounds)
        || (request.deep && !(10..=120).contains(&request.call_budget))
    {
        return Err("讨论轮次或模型调用预算超出可用范围".into());
    }
    if request.analysts.len() > ANALYSTS.len()
        || !request.analysts.iter().any(|role| role == "market")
        || request
            .analysts
            .iter()
            .any(|role| !ANALYSTS.contains(&role.as_str()))
        || request.role_models.iter().any(|(role, model)| {
            !(ANALYSTS.contains(&role.as_str()) || GRAPH_ROLES.contains(&role.as_str()))
                || !approved_model(model)
        })
    {
        return Err("请选择有效的原生专家与免费模型，市场分析师必须保留".into());
    }
    let dir = root(window.app_handle())?;
    validate_component(&component(&dir))?;
    let operation = Operation::start()?;
    let config = use_ai.then(openrouter_config).transpose()?;
    let api_key = config.map(|config| config.api_key).unwrap_or_default();
    if use_ai && api_key.trim().is_empty() {
        return Err("请先在全局 AI 设置保存 OpenRouter API Key".into());
    }
    let mut choices = STOCK_MODELS.map(|(id, _)| id).to_vec();
    if use_ai {
        if let Some(eligible) = cached_models(Sha256::digest(api_key.as_bytes()).into()) {
            choices.sort_by_key(|model| !eligible.iter().any(|id| id.as_str() == *model));
        }
    }
    let (threshold, peak_window) = screen_thresholds(request.threshold, request.peak_window)?;
    operation.check()?;
    let input = json!({
        "symbol": symbol, "period": request.period, "deep": use_ai && request.deep,
        "quick_model": request.quick_model, "deep_model": request.deep_model,
        "api_key": api_key, "free_models": choices, "quote_only": request.quote_only,
        "local_only": request.local_only, "refresh_ai": request.refresh_ai,
        "threshold": threshold, "peak_window": peak_window,
        "debate_rounds": request.debate_rounds, "risk_rounds": request.risk_rounds,
        "call_budget": request.call_budget,
        "analysts": request.analysts, "role_models": request.role_models,
        "provider": crate::ai_provider::zero_price_provider(),
    });
    tauri::async_runtime::spawn_blocking(move || {
        let reuse = report_reuse::key(&input, chrono::Utc::now());
        if let Some((key, day)) = reuse {
            let _files = COMPONENT_FILES.read().map_err(err)?;
            validate_component(&component(&dir))?;
            if let Some((experts, cached)) = report_reuse::find(key, day, &dir) {
                operation.check()?;
                for expert in experts {
                    progress(&window, expert);
                }
                return Ok(cached);
            }
        }
        report_reuse::clear();
        let result = research(window, dir.clone(), input, operation)?;
        if let Some((key, day)) = reuse {
            report_reuse::store(key, day, &dir, &result);
        }
        Ok(result)
    })
        .await
        .map_err(err)?
}

fn screen_thresholds(
    threshold: Option<f64>,
    peak_window: Option<u16>,
) -> Result<(f64, u16), String> {
    let rate = threshold.unwrap_or(0.30);
    let window = peak_window.unwrap_or(120);
    if !rate.is_finite() || !(0.01..=0.95).contains(&rate) || !matches!(window, 120 | 250) {
        return Err("请选择 120 或 250 日窗口，并输入 1% 至 95% 的回撤阈值".into());
    }
    Ok((rate, window))
}

#[tauri::command]
pub async fn stock_update_history(window: WebviewWindow, symbol: String) -> Result<Value, String> {
    require_window(&window)?;
    if symbol.len() != 6 || !symbol.bytes().all(|value| value.is_ascii_digit()) {
        return Err("请先打开一只普通 A 股。".into());
    }
    let dir = root(window.app_handle())?;
    let operation = Operation::start()?;
    report_reuse::clear();
    let input = json!({"symbol":symbol,"history_only":true,"quote_only":true,"api_key":""});
    tauri::async_runtime::spawn_blocking(move || research(window, dir, input, operation))
        .await
        .map_err(err)?
}

#[tauri::command]
pub async fn stock_etf_watch(window: WebviewWindow, refresh: bool, force: bool) -> Result<Value, String> {
    require_window(&window)?;
    let dir = root(window.app_handle())?;
    let operation = Operation::start_in(&ETF_WORKER)?;
    let input = json!({"etf_watch":true, "quote_only":true, "refresh":refresh, "force":force});
    tauri::async_runtime::spawn_blocking(move || research(window, dir, input, operation))
        .await
        .map_err(err)?
}

#[tauri::command]
pub async fn stock_intraday_refresh(window: WebviewWindow, symbol: String, minutes: Option<bool>) -> Result<Value, String> {
    require_window(&window)?;
    if symbol.len() != 6 || !symbol.bytes().all(|value| value.is_ascii_digit()) || symbol.starts_with("92") {
        return Err("当前分时刷新支持沪深普通 A 股。".into());
    }
    let dir = root(window.app_handle())?;
    let minutes = minutes.unwrap_or(true);
    let operation = Operation::start_in(if minutes { &MINUTE_WORKER } else { &QUOTE_WORKER })?;
    let input = json!({"symbol":symbol,"intraday_only":minutes,"fast_quote":!minutes,"quote_only":true,"api_key":""});
    tauri::async_runtime::spawn_blocking(move || research(window, dir, input, operation))
        .await
        .map_err(err)?
}

#[tauri::command]
pub async fn stock_screen(
    window: WebviewWindow,
    symbols: Vec<String>,
    hot: Option<bool>,
    refresh: bool,
    threshold: f64,
    peak_window: u16,
) -> Result<Value, String> {
    require_window(&window)?;
    let (threshold, peak_window) = screen_thresholds(Some(threshold), Some(peak_window))?;
    let hot = hot.unwrap_or(false);
    if hot && !symbols.is_empty() {
        return Err("市场热门扫描直接从人气榜取得股票列表。".into());
    }
    if !hot && (symbols.is_empty() || symbols.len() > 24) {
        return Err("每批请选择 1 至 24 只股票，可分批继续扫描。".into());
    }
    let mut codes = Vec::new();
    let mut skipped = Vec::new();
    for symbol in &symbols {
        let query = symbol.trim();
        if query.chars().count() > 32 || query.chars().any(char::is_control) {
            return Err("股票名称或代码过长或包含不可用字符。".into());
        }
        let Ok(resolved) = resolve_stock_symbol(query) else {
            skipped.push(query);
            continue;
        };
        let code = resolved.split('.').next().unwrap_or(resolved);
        if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            skipped.push(query);
            continue;
        }
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    if !hot && codes.is_empty() {
        return Err("列表里没有可识别的普通 A 股代码或简称。".into());
    }
    let dir = root(window.app_handle())?;
    let operation = Operation::start_in(&SCREEN_WORKER)?;
    let input = json!({"symbols":codes,"hot":hot,"skipped":skipped,"quote_only":true,"local_only":true,"refresh":refresh,
        "threshold":threshold,"peak_window":peak_window,"api_key":""});
    tauri::async_runtime::spawn_blocking(move || research(window, dir, input, operation))
        .await
        .map_err(err)?
}

#[tauri::command]
pub async fn stock_market_screen(
    window: WebviewWindow,
    mode: String,
    minimum: f64,
    scope: Option<String>,
) -> Result<Value, String> {
    require_window(&window)?;
    let scope = scope.as_deref().unwrap_or("market");
    if !matches!(mode.as_str(), "saved" | "local" | "update" | "reference" | "evidence" | "archive")
        || !matches!(scope, "market" | "decline")
        || !minimum.is_finite()
        || minimum <= 0.0
    {
        return Err("请检查全市场扫描方式和净值博率门槛。".into());
    }
    const ROSTER: &str = include_str!("../../stock-component/symbols.tsv");
    let dir = root(window.app_handle())?;
    let operation = Operation::start_in(&MARKET_WORKER)?;
    let scope = scope.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        let version = format!("{:x}", Sha256::digest(ROSTER));
        if mode=="evidence" {
            let request=structure_index::prepare_evidence(&dir,&operation).map_err(err)?;
            let session=request["session"].as_str().ok_or("无收盘行情")?.to_owned();
            operation.check()?;
            let result=research(window,dir.clone(),request,operation);
            structure_index::finish_evidence(&dir,&session).map_err(err)?;
            return result;
        }
        if matches!(mode.as_str(), "saved" | "local") {
            let _files = COMPONENT_FILES.read().map_err(err)?;
            validate_component(&component(&dir))?;
            if let Ok(Some(result)) = market_index::lookup(&dir, &scope, &mode, minimum, &version) {
                operation.check()?;
                return Ok(result);
            }
        }
        let input = json!({
            "market": mode, "minimum": minimum, "market_scope": scope, "quote_only": true, "api_key": "",
            "market_roster": ROSTER, "market_roster_version": version,
            "odds_version":market_odds::version(),
        });
        research(window, dir, input, operation)
    })
        .await
        .map_err(err)?
}

#[tauri::command]
pub async fn stock_odds_reference(
    window: WebviewWindow, codes: Vec<String>, prepare: bool, as_of: Option<String>,
) -> Result<Value, String> {
    require_window(&window)?;
    if codes.len()>6500 || codes.iter().any(|code|code.len()!=6 || !code.bytes().all(|b|b.is_ascii_digit())) {
        return Err("基准查询的证券代码无效".into());
    }
    let dir = root(window.app_handle())?;
    if let Some(observed)=as_of {
        if codes.len()!=1 || prepare {return Err("历史回看只读取单股历史基准".into());}
        return tauri::async_runtime::spawn_blocking(move ||market_odds::historical(&dir,&codes[0],&observed).map_err(err)).await.map_err(err)?;
    }
    if prepare {
        let check=dir.clone();
        let needs_input=tauri::async_runtime::spawn_blocking(move || {
            if !market_odds::needs_input(&check).map_err(err)? { return Ok::<_,String>(false); }
            // An explicit update can already have produced all inputs in the download worker.
            market_odds::publish(&check).map_err(err)?;
            market_odds::needs_input(&check).map_err(err)
        }).await.map_err(err)??;
        if needs_input {
            stock_market_screen(window, "reference".into(), 1.2, Some("market".into())).await?;
            let target = dir.clone();
            tauri::async_runtime::spawn_blocking(move ||market_odds::publish(&target).map_err(err)).await.map_err(err)??;
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        market_odds::read(&dir,&codes).map_err(err)
    }).await.map_err(err)?
}

#[tauri::command]
pub async fn stock_structure_chart(
    window: WebviewWindow, input: structure_index::ChartInput,
) -> Result<structure::Study, String> {
    require_window(&window)?;
    let dir = root(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || structure_index::chart(&dir, input).map_err(err))
        .await.map_err(err)?
}

#[tauri::command]
pub async fn stock_structure_update(
    window: WebviewWindow, pool: structure_index::Pool, cursor: usize,
) -> Result<Value, String> {
    require_window(&window)?;
    let dir = root(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || structure_index::update(&dir, pool, cursor).map_err(err))
        .await.map_err(err)?
}

#[tauri::command]
pub async fn stock_structure_candidates(
    window: WebviewWindow, pool: structure_index::Pool, filter: structure_index::Filter, reviewed: usize,
) -> Result<Value, String> {
    require_window(&window)?;
    let dir = root(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || structure_index::candidates(&dir, pool, filter, reviewed).map_err(err))
        .await.map_err(err)?
}

#[tauri::command]
pub async fn stock_quick_selection(
    window: WebviewWindow, pool: structure_index::Pool, known_generation: Option<String>, prices_only: Option<bool>,
) -> Result<Value, String> {
    require_window(&window)?;
    let dir = root(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || structure_index::selection_refresh(&dir, pool, known_generation.as_deref(), prices_only.unwrap_or(false)).map_err(err))
        .await.map_err(err)?
}

const V2_WINDOW: &str = "stock-v2";

#[tauri::command]
pub async fn stock_v2_open(app: AppHandle) -> Result<(), String> {
    let _access = STOCK_WINDOW_ACCESS.lock().await;
    if let Some(window) = app.get_webview_window(V2_WINDOW) {
        window.unminimize().map_err(err)?;
        window.show().map_err(err)?;
        return window.set_focus().map_err(err);
    }
    tauri::WebviewWindowBuilder::new(
        &app,
        V2_WINDOW,
        tauri::WebviewUrl::App("stock-v2.html".into()),
    )
    .title("智能买卖点 V2")
    .inner_size(1180.0, 860.0)
    .min_inner_size(860.0, 600.0)
    .center()
    .build()
    .map_err(err)?;
    Ok(())
}

fn require_v2_window(window: &WebviewWindow) -> Result<(), String> {
    if matches!(window.label(), WINDOW | V2_WINDOW) {
        Ok(())
    } else {
        Err("请在股票研判窗口使用。".into())
    }
}

#[tauri::command]
pub async fn stock_v2_validation(window: WebviewWindow, force: Option<bool>) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || {
        v2_backtest::validate(&dir, force.unwrap_or(false)).map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn stock_v2_analysis(
    window: WebviewWindow,
    code: String,
    variant: Option<String>,
) -> Result<Value, String> {
    require_v2_window(&window)?;
    let code = code.trim().to_string();
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("请输入 6 位 A 股代码。".into());
    }
    let dir = root(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || {
        v2_backtest::stock_analysis(&dir, &code, variant.as_deref()).map_err(err)
    })
    .await
    .map_err(err)?
}

#[tauri::command]
pub async fn stock_v2_select(
    window: WebviewWindow,
    options: Option<v2_backtest::SelectOptions>,
) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    let options = options.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || v2_backtest::select(&dir, &options).map_err(err))
        .await
        .map_err(err)?
}

#[tauri::command]
pub async fn stock_v2_report(window: WebviewWindow, code: String) -> Result<Value, String> {
    require_v2_window(&window)?;
    let code = code.trim().to_string();
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("请输入 6 位 A 股代码。".into());
    }
    let dir = root(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || v2_backtest::latest_report(&dir, &code))
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn stock_v2_data_status(window: WebviewWindow) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    Ok(v2_data::data_status(&dir))
}

#[tauri::command]
pub async fn stock_v2_refresh_industry(window: WebviewWindow) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    v2_data::refresh_industry(&dir).await
}

#[tauri::command]
pub async fn stock_v2_refresh_valuation(window: WebviewWindow, limit: Option<usize>) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    v2_data::refresh_valuation(&dir, limit).await
}

#[tauri::command]
pub async fn stock_v2_intraday(window: WebviewWindow, code: String, force: Option<bool>) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    v2_data::intraday(&dir, &code, force.unwrap_or(false)).await
}

#[tauri::command]
pub async fn stock_v2_refresh_history(window: WebviewWindow, code: String, force_full: Option<bool>) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    v2_data::refresh_history(&dir, &code, force_full.unwrap_or(false)).await
}

#[tauri::command]
pub async fn stock_v2_check_notices(window: WebviewWindow, codes: Vec<String>) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    v2_data::check_notices(&dir, &codes).await
}

#[tauri::command]
pub async fn stock_v2_refresh_notice_index(window: WebviewWindow, days: Option<u32>) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    v2_data::refresh_notice_index(&dir, days).await
}

#[tauri::command]
pub async fn stock_v2_deep_research(window: WebviewWindow, code: String) -> Result<Value, String> {
    require_v2_window(&window)?;
    let code = code.trim().to_string();
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("请输入 6 位 A 股代码。".into());
    }
    let dir = root(window.app_handle())?;
    v2_data::deep_research(&dir, &code).await
}

#[tauri::command]
pub async fn stock_v2_saved_research(window: WebviewWindow, code: String) -> Result<Value, String> {
    require_v2_window(&window)?;
    let dir = root(window.app_handle())?;
    Ok(v2_data::saved_research(&dir, &code))
}

#[tauri::command]
pub async fn stock_screen_export(
    window: WebviewWindow,
    path: PathBuf,
    rows: Vec<Vec<String>>,
    quick: Option<bool>,
) -> Result<(), String> {
    let quick = quick.unwrap_or(false);
    require_window(&window)?;
    if rows.len() > 6500
        || rows
            .iter()
            .any(|row| row.len() != screen_headings(quick).len() || row.iter().any(|cell| cell.chars().count() > 512))
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
    {
        return Err("请选择有效的 Excel 导出路径或缩小结果范围。".into());
    }
    tauri::async_runtime::spawn_blocking(move || spreadsheet(&path, rows, quick))
        .await
        .map_err(err)?
}

fn screen_headings(quick: bool) -> &'static [&'static str] {
    if quick {
        &["代码","名称","收盘价","净值博率","3日回撤%","5日回撤%","10日回撤%","30日回撤%","120日回撤%","250日回撤%","技术盈亏比","技术失效价","日K信号","说明","行情日期"]
    } else { &[
        "代码",
        "名称",
        "参考价",
        "买入上限",
        "参考价减上限",
        "净值博率",
        "目标价",
        "下行参考价",
        "风险状态",
        "当前纪律",
        "行情时间",
    ] }
}

fn spreadsheet(path: &Path, rows: Vec<Vec<String>>, quick: bool) -> Result<(), String> {
    use crate::xlsx_export::{write_number, write_text, zip_workbook};
    let heading = screen_headings(quick);
    let mut sheet = String::from(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
    );
    let heading: Vec<_> = heading.iter().map(|s| (*s).to_owned()).collect();
    for (index, row) in std::iter::once(heading.as_slice())
        .chain(rows.iter().map(Vec::as_slice))
        .enumerate()
    {
        sheet.push_str(&format!(r#"<row r="{}">"#, index + 1));
        for (column, cell) in row.iter().enumerate() {
            if index > 0 && (2..heading.len()-3).contains(&column) {
                if let Ok(number) = cell.parse::<f64>() {
                    if number.is_finite() {
                        write_number(&mut sheet, column + 1, index + 1, 0, number);
                        continue;
                    }
                }
            }
            write_text(&mut sheet, column + 1, index + 1, 0, cell);
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");
    let bytes = zip_workbook([
        ("[Content_Types].xml",r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#.into()),
        ("_rels/.rels",r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.into()),
        ("xl/workbook.xml",r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="筛选结果" sheetId="1" r:id="rId1"/></sheets></workbook>"#.into()),
        ("xl/_rels/workbook.xml.rels",r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.into()),
        ("xl/worksheets/sheet1.xml",sheet)
    ])?;
    fs::write(path, bytes).map_err(err)
}

fn research(
    window: WebviewWindow,
    dir: PathBuf,
    mut input: Value,
    operation: Operation,
) -> Result<Value, String> {
    let _files = COMPONENT_FILES.read().map_err(err)?;
    operation.check()?;
    let path = component(&dir);
    validate_component(&path)?;
    if let (Some(code), Some(period)) = (input["symbol"].as_str(), input["period"].as_str()) {
        show_saved_snapshot(&window, &dir, code, period);
    }
    let reports = dir.join("reports");
    let id = uuid::Uuid::new_v4().to_string();
    input["id"] = json!(id);
    let etf_watch = input["etf_watch"] == true;
    if etf_watch {
        input["adapter_source"] = json!(include_str!("../../stock-component/etf_watch.py"));
    } else {
        input["adapter_source"] = json!(include_str!("../../stock-component/research.py"));
        input["value_source"] = json!(include_str!("../../stock-component/value_research.py"));
        input["screen_source"] = json!(include_str!("../../stock-component/screening.py"));
    }
    let model_catalog = input["model_catalog"] == true;
    let market_scan = input["market"].is_string();
    if !etf_watch && (market_scan || !model_catalog && (input["intraday_only"]!=true || input["symbol"].as_str().is_some_and(|s|s.starts_with("92")))) {
        input["market_source"] = json!(include_str!("../../stock-component/market_scan.py"));
    }
    let limit = Duration::from_secs(if etf_watch {
        55
    } else if model_catalog {
        25
    } else if input["market"]=="archive" {
        24 * 3600
    } else if input["market"] == "update" || input["market"] == "evidence" {
        5400
    } else if market_scan {
        90
    } else if input["fast_quote"] == true {
        7
    } else if input["intraday_only"] == true {
        22
    } else if input["symbols"].is_array() {
        900
    } else if input["deep"] == true && input["quote_only"] != true {
        1200
    } else {
        120
    });
    let history = if input["quote_only"] == true {
        None
    } else {
        fs::create_dir_all(&reports).map_err(err)?;
        Some(File::create_new(reports.join(format!("{id}.jsonl"))).map_err(err)?)
    };
    let mut command = Command::new(path.join("python/python.exe"));
    command
        .args([
            "-I",
            "-B",
            "-u",
            "-X",
            "utf8",
            "-c",
            r#"import io, json, sys, types
request = json.load(sys.stdin)
adapter = request.pop("adapter_source")
for name, key in (("stock_value_research", "value_source"), ("stock_screening", "screen_source"), ("stock_market_scan", "market_source")):
    if key not in request:
        continue
    module = types.ModuleType(name)
    sys.modules[name] = module
    exec(compile(request.pop(key), name, "exec"), module.__dict__)
sys.stdin = io.StringIO(json.dumps(request))
exec(compile(adapter, "stock_research", "exec"))"#,
        ])
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("USERPROFILE", &dir)
        .env("HOME", &dir)
        .env("LANGSMITH_TRACING", "false")
        .env("LANGCHAIN_TRACING_V2", "false");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut slot = operation.worker.child.lock().map_err(err)?;
    operation.check()?;
    let mut child = command
        .spawn()
        .map_err(|_| "无法启动股票组件，请重新安装匹配的 Windows 组件")?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    *slot = Some(child);
    drop(slot);
    let input = serde_json::to_vec(&input).map_err(err)?;
    let write = stdin
        .ok_or("无法打开组件输入")
        .and_then(|mut stdin| stdin.write_all(&input).map_err(|_| "无法发送研判参数"));
    let is_screen = std::ptr::eq(operation.worker, &SCREEN_WORKER);
    let conclusion_started = Arc::new(Mutex::new(None::<Instant>));
    let conclusion_clock = conclusion_started.clone();
    let reader = std::thread::spawn(move || -> Result<Option<Value>, String> {
        let mut stdout = BufReader::new(stdout.ok_or("无法读取组件输出")?);
        let mut history = history.map(io::BufWriter::new);
        let mut report = None;
        loop {
            let mut line = String::new();
            let count = (&mut stdout)
                .take(16 * 1024 * 1024)
                .read_line(&mut line)
                .map_err(err)?;
            if count == 0 {
                break;
            }
            if !line.ends_with('\n') {
                return Err("组件输出不完整或超过单条记录大小上限".into());
            }
            let message: Value = serde_json::from_str(&line).map_err(|_| "组件输出格式不受支持")?;
            if message["kind"] == "expert_stage" && message["phase"] == "conclusion" {
                if let Ok(mut started) = conclusion_clock.lock() {
                    started.get_or_insert_with(Instant::now);
                }
            }
            if let Some(history) = history.as_mut().filter(|_| {
                !matches!(
                    message["kind"].as_str(),
                    Some("value" | "screen" | "expert_stage")
                )
            }) {
                history
                    .write_all(line.as_bytes())
                    .and_then(|_| history.flush())
                    .map_err(err)?;
            }
            if matches!(message["kind"].as_str(), Some("report" | "error")) {
                report = Some(message);
            } else if is_screen {
                let _ = window.emit_to(WINDOW, "stock-screen-event", message);
            } else {
                progress(&window, message);
            }
        }
        Ok(report)
    });
    let started = Instant::now();
    let exit = loop {
        let mut slot = operation.worker.child.lock().map_err(err)?;
        let child = slot.as_mut().ok_or("组件进程已退出")?;
        let failure = operation
            .check()
            .err()
            .or_else(|| write.as_ref().err().map(|e| e.to_string()))
            .or_else(|| {
                conclusion_started.lock().ok()
                    .and_then(|started| *started)
                    .filter(|started| started.elapsed() > Duration::from_secs(65))
                    .map(|_| "专家综合或报告收尾超时，已保留收到的意见和结论。".to_owned())
            })
            .or_else(|| {
                (started.elapsed() > limit).then(|| {
                    if etf_watch {
                        "ETF 行情更新超时，请稍后刷新。".to_string()
                    } else if model_catalog {
                        "读取 OpenRouter 模型目录超时，请稍后重试。".to_string()
                    } else if market_scan {
                        "全市场扫描已到运行时限，已保存下载进度，可继续更新。".to_string()
                    } else {
                        "股票研判超时，已保留已收到的记录".to_string()
                    }
                })
            });
        if let Some(failure) = failure {
            let _ = child.kill();
            let _ = child.wait();
            slot.take();
            break Err(failure);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                slot.take();
                break Ok(status);
            }
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                slot.take();
                break Err(err(error));
            }
        }
        drop(slot);
        std::thread::sleep(Duration::from_millis(120));
    };
    let result = reader.join().map_err(|_| "组件输出读取失败")?;
    let status = exit?;
    let mut result =
        result?.ok_or_else(|| "股票组件未返回报告，请检查运行依赖或数据源".to_string())?;
    if result["kind"] == "error" {
        return Err(result["text"]
            .as_str()
            .unwrap_or("股票组件研判失败")
            .to_string());
    }
    if !status.success() {
        return Err("股票组件异常退出，已保留收到的记录".into());
    }
    result["id"] = json!(id);
    Ok(result)
}

#[cfg(test)]
mod name_tests {
    use super::resolve_stock_symbol;

    #[test]
    fn resolves_chinese_stock_names_without_network() {
        assert_eq!(resolve_stock_symbol("凤凰光学").unwrap(), "600071");
        assert_eq!(resolve_stock_symbol("凤凰　光学").unwrap(), "600071");
        assert_eq!(resolve_stock_symbol("平安银行").unwrap(), "000001");
        assert_eq!(resolve_stock_symbol("600071.SH").unwrap(), "600071.SH");
        assert!(resolve_stock_symbol("光学").unwrap_err().contains("多只"));
        assert!(resolve_stock_symbol("无此股票名称")
            .unwrap_err()
            .contains("未找到"));
    }
}
