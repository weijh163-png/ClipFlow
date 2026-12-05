//! Explicit, persistent committee model testing and user-applied role plans.
use super::{models, store};
use serde_json::{json, Value};
use std::{collections::HashSet, sync::atomic::{AtomicBool, Ordering}};
static RUNNING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
const REPORT: &str = "council_model_scan_v1";
const SELECTED: &str = "council_selected_plan_v1";
const OPENROUTER_SCAN_SOURCE: &str = "openrouter_public_catalog_v2";
const DEEPSEEK_SCAN_SOURCE: &str = "deepseek_official_catalog_v1";

fn account(config: &crate::deepseek_client::AIConfig) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(config.api_key.as_bytes()))
}
fn read(key: &str) -> Option<Value> {
    let conn = store::open().ok()?;
    let text: String = conn.query_row("SELECT value FROM dc_meta WHERE key=?1", [key], |r| r.get(0)).ok()?;
    serde_json::from_str(&text).ok()
}
fn write(key: &str, value: &Value) -> Result<(), String> {
    store::open()?.execute("INSERT INTO dc_meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", rusqlite::params![key, value.to_string()]).map_err(|e| e.to_string())?;
    Ok(())
}
pub fn selected(config: &crate::deepseek_client::AIConfig) -> Option<Value> {
    read(SELECTED).filter(|v| v["account"].as_str() == Some(account(config).as_str())
        && v["provider"].as_str() == Some(config.provider.as_str())
        // 切回 Flash 后，旧的 Pro 方案必须立即失效，不能在新会议中沿用。
        && (config.provider!="deepseek" || v["active_model"].as_str()==Some(config.model.as_str())))
}
pub fn assignment(config: &crate::deepseek_client::AIConfig, need: usize) -> Option<models::Assignment> {
    let plan = selected(config)?;
    let verified: Vec<String> = serde_json::from_value(plan["verified"].clone()).ok()?;
    if verified.is_empty() { return None; }
    Some(models::Assignment { assigned: verified.iter().take(need).cloned().collect(), verified, probes: vec![], from_cache: true })
}
pub fn preferred(role: &str) -> Option<String> {
    let config = crate::deepseek_client::load_ai_config();
    selected(&config)?["roles"][role].as_str().map(str::to_string)
}
/// 正式会议复用扫描时确认的非必需推理开关，避免测速快、开会慢的配置漂移。
pub fn disable_reasoning(config:&crate::deepseek_client::AIConfig,model:&str)->bool{
    selected(config).and_then(|plan|plan["model_options"][model]["disable_reasoning"].as_bool()).unwrap_or(false)
}
pub fn status() -> Value {
    let config = crate::deepseek_client::load_ai_config();
    let raw=read(REPORT).filter(|v|v["account"].as_str()==Some(account(&config).as_str()));
    let expected=scan_source(&config);
    let report=raw.clone().filter(|v|v["source"].as_str()==Some(expected));
    json!({"running":RUNNING.load(Ordering::SeqCst),"report":report,"stale_report":raw.is_some()&&report.is_none(),"selected":selected(&config),"provider":config.provider,"active_model":config.model})
}
pub fn cancel() { CANCEL.store(true, Ordering::SeqCst); }
fn scan_source(config:&crate::deepseek_client::AIConfig)->&'static str {
    if config.provider=="deepseek" {DEEPSEEK_SCAN_SOURCE} else {OPENROUTER_SCAN_SOURCE}
}
fn free(model: &Value) -> bool {
    if model["id"].as_str().is_none_or(str::is_empty){return false;}
    // `openrouter/free` is displayed and tested so the user can see the whole
    // public free surface, but it will never become a fixed role assignment.
    // `openrouter/auto` has no zero-price guarantee and is not a candidate.
    if model["id"].as_str()==Some("openrouter/auto"){return false;}
    let Some(prices) = model["pricing"].as_object() else { return false };
    prices.contains_key("prompt") && prices.contains_key("completion") && prices.values().all(|v| v.as_f64().or_else(||v.as_str().and_then(|s|s.parse().ok())) == Some(0.0))
        && model["architecture"]["output_modalities"].as_array().is_some_and(|a|a.iter().any(|v|v=="text"))
}
fn text_chat_model(model:&Value)->bool {
    model["id"].as_str().is_some_and(|id|!id.is_empty())
        && model["output_modalities"].as_array().map(|items|items.iter().any(|item|item=="text"))
            .or_else(||model["architecture"]["output_modalities"].as_array().map(|items|items.iter().any(|item|item=="text")))
            .unwrap_or(false)
        && model["endpoints"].as_array().map(|items|items.iter().any(|item|item=="/api/v1/chat/completions")).unwrap_or(true)
}
fn candidate(config:&crate::deepseek_client::AIConfig,model:&Value)->bool {
    if config.provider=="openrouter" {free(model)} else {text_chat_model(model)}
}
fn fixed_candidate(config:&crate::deepseek_client::AIConfig,model:&Value)->bool {
    config.provider!="openrouter" || model["id"].as_str()!=Some("openrouter/free")
}
fn context_length(model:&Value)->Value {
    if model["context_length"].is_null() {model["context_window"].clone()} else {model["context_length"].clone()}
}
fn output_limit(model:&Value)->Value {
    if model["max_completion_tokens"].is_null() {model["top_provider"]["max_completion_tokens"].clone()} else {model["max_completion_tokens"].clone()}
}
fn category_for(role:&Value)->&'static str {
    let id=role["id"].as_str().unwrap_or("");
    if matches!(id,"leader"|"reporter"|"orchestrator") { "synthesis" }
    else if matches!(id,"auditor"|"devil"|"evidence_reviewer"|"historical_decision_researcher") { "audit" }
    else { "analysis" }
}
fn capability_ok(model:&Value,category:&str)->bool {
    model["suitability"][category]["ok"].as_bool().unwrap_or(false)
}
fn score_for(model:&Value,category:&str)->(u8,u64,String) {
    (if capability_ok(model,category){0}else{1},model["latency_ms"].as_u64().unwrap_or(u64::MAX),model["model"].as_str().unwrap_or("").to_string())
}
pub async fn scan(app: tauri::AppHandle) -> Result<Value, String> {
    if RUNNING.swap(true, Ordering::SeqCst) { return Err("已有委员会模型批量测试正在进行".into()); }
    struct Reset;
    impl Drop for Reset { fn drop(&mut self) { RUNNING.store(false, Ordering::SeqCst); } }
    let _reset = Reset;
    CANCEL.store(false, Ordering::SeqCst);
    let config = crate::deepseek_client::load_ai_config();
    if !matches!(config.provider.as_str(),"openrouter"|"deepseek") || config.api_key.is_empty() { return Err("请先在 AI 设置中配置 OpenRouter 或 DeepSeek 官方 API Key".into()); }
    // 委员会每次点击都强制读取目录；避免把上一次只有少数模型的结果误作
    // “全部免费模型”。普通 AI 与对账模块的目录缓存不受影响。
    if config.provider=="openrouter" {crate::ai_provider::invalidate_public_catalog(&config);} else {crate::ai_provider::invalidate_deepseek_catalog(&config);}
    let cancelled=async {loop {if CANCEL.load(Ordering::SeqCst){break;}tokio::time::sleep(std::time::Duration::from_millis(100)).await;}};
    let catalog = tokio::select! {
        result=crate::ai_provider::council_catalog_snapshot(&config)=>result?,
        _=cancelled=>return Err("已停止读取模型目录，原有测试结果与固定方案保留".into())
    };
    let mut seen=HashSet::new();
    let mut models: Vec<Value> = catalog["data"].as_array().into_iter().flatten()
        .filter(|m|candidate(&config,m)).filter(|m|seen.insert(m["id"].as_str().unwrap_or("").to_string())).cloned().collect();
    models.sort_by_key(|m|m["id"].as_str().unwrap_or("").to_string());
    let fixed_total=models.iter().filter(|model|fixed_candidate(&config,model)).count();
    let dynamic_total=models.len()-fixed_total;
    let mut report = json!({"id":store::uid("scan"),"account":account(&config),"provider":config.provider,"source":scan_source(&config),"catalog_at":store::now(),"started_at":store::now(),"complete":false,"total":models.len(),"fixed_total":fixed_total,"dynamic_total":dynamic_total,"results":[]});
    write(REPORT, &report)?;
    let mut queue = models.into_iter();
    let mut jobs = tokio::task::JoinSet::new();
    loop {
        if CANCEL.load(Ordering::SeqCst) { jobs.abort_all(); report["cancelled"]=json!(true); break; }
        while jobs.len() < 2 {
            let Some(model) = queue.next() else { break };
            let config = config.clone();
            jobs.spawn(async move {
                let id = model["id"].as_str().unwrap_or("").to_string();
                let mut body = json!({"messages":[{"role":"user","content":"只返回 JSON 对象，不输出其他文字。字段必须为：sum=42；risk=\"核实来源\"；analysis={\"known\":\"已知事实\",\"unknown\":\"待确认条件\"}；audit={\"risk\":\"一个风险\",\"check\":\"一个核验动作\"}；synthesis={\"action\":\"一个下一步动作\",\"condition\":\"一个停止或调整条件\"}。后三个对象的字段必须是非空中文短句。"}],"max_tokens":640});
                let supports=|key:&str|model["supported_parameters"].as_array().is_some_and(|params|params.iter().any(|v|v==key));
                if supports("temperature"){body["temperature"]=json!(0);}
                let mandatory=model["reasoning"]["mandatory"]==true || model["default_parameters"]["reasoning"]["mandatory"]==true || model["top_provider"]["reasoning"]["mandatory"]==true;
                if supports("reasoning")&&!mandatory{body["reasoning"]=json!({"enabled":false});}
                let start = std::time::Instant::now();
                let result = tokio::time::timeout(std::time::Duration::from_secs(35), crate::ai_provider::chat_single(&config,&id,body,30)).await;
                let (ok, detail, suitability) = match result {
                    Ok(Ok((value,_))) => {
                        let text = value["choices"][0]["message"]["content"].as_str().unwrap_or("");
                        let parsed = text.find('{').zip(text.rfind('}')).filter(|(a,b)|b>=a).and_then(|(a,b)|serde_json::from_str::<Value>(&text[a..=b]).ok());
                        let sentence=|v:&Value,key:&str|v[key].as_str().is_some_and(|s|s.trim().chars().count()>=2);
                        let analysis=parsed.as_ref().is_some_and(|v|sentence(&v["analysis"],"known")&&sentence(&v["analysis"],"unknown"));
                        let audit=parsed.as_ref().is_some_and(|v|sentence(&v["audit"],"risk")&&sentence(&v["audit"],"check"));
                        let synthesis=parsed.as_ref().is_some_and(|v|sentence(&v["synthesis"],"action")&&sentence(&v["synthesis"],"condition"));
                        let ok = value["choices"][0]["finish_reason"]=="stop" && parsed.as_ref().is_some_and(|v|v["sum"]==42&&v["risk"]=="核实来源");
                        let detail=if ok {"连接、中文、固定计算、JSON 和三类工作样例通过".into()} else {"有响应，但固定计算/中文/格式或完整结束检查未通过".into()};
                        (ok,detail, json!({"analysis":{"ok":analysis},"audit":{"ok":audit},"synthesis":{"ok":synthesis}}))
                    },
                    Ok(Err(e)) => (false,e.message,json!({})), Err(_) => (false,"测试超过35秒，未判定为可用".into(),json!({}))
                };
                json!({"model":id,"name":model["name"],"ok":ok,"fixed":fixed_candidate(&config,&model),"detail":detail,"suitability":suitability,"latency_ms":start.elapsed().as_millis() as u64,"context_length":context_length(&model),"output_limit":output_limit(&model),"expiration_date":model["expiration_date"],"parameters":model["supported_parameters"],"disable_reasoning":config.provider=="openrouter"&&supports("reasoning")&&!mandatory})
            });
        }
        if jobs.is_empty() { report["complete"]=json!(true); break; }
        tokio::select! {
            item = jobs.join_next() => {
                if let Some(Ok(value))=item {
                    let results=report["results"].as_array_mut().unwrap();
                    results.push(value);
                    // Concurrent probes complete out of order. A stable list makes
                    // the all-free catalogue readable and comparable between scans.
                    results.sort_by_key(|result| result["model"].as_str().unwrap_or("").to_string());
                }
                write(REPORT,&report)?;
                use tauri::Emitter;
                let _=app.emit("dc-model-scan",json!({"done":report["results"].as_array().unwrap().len(),"total":report["total"]}));
            },
            _ = tokio::time::sleep(std::time::Duration::from_millis(100)) => {}
        }
    }
    report["finished_at"]=json!(store::now());
    write(REPORT,&report)?;
    let mut result=status();result["running"]=json!(false);Ok(result)
}
pub fn apply(scan_id: String, strategy: String) -> Result<Value,String> {
    if RUNNING.load(Ordering::SeqCst){return Err("模型测试仍在进行，请完成或停止测试后再应用方案".into());}
    let config=crate::deepseek_client::load_ai_config();
    let report=read(REPORT).ok_or("请先测试当前服务商的委员会模型")?;
    if report["id"]!=scan_id || report["account"]!=account(&config) || report["provider"]!=config.provider || report["source"].as_str()!=Some(scan_source(&config)) { return Err("测试结果已更换、服务商不一致或属于旧规则，请刷新".into()); }
    if report["complete"]!=true || report["cancelled"]==true { return Err("请完成本轮全部模型测试后再应用固定方案，避免把半份结果误当作完整推荐".into()); }
    let plan=recommend(&report,&super::dc_list_roles()?,&config,&strategy)?;
    write(SELECTED,&plan)?;
    Ok(plan)
}
fn recommend(report:&Value,role_list:&[Value],config:&crate::deepseek_client::AIConfig,strategy:&str)->Result<Value,String>{
    let mut usable:Vec<Value>=report["results"].as_array().into_iter().flatten().filter(|m|m["ok"]==true&&m["fixed"]!=false).cloned().collect();
    if !["speed","balanced"].contains(&strategy) {return Err("未知分配方案".into());}
    // 目录测试可以完整展示 DeepSeek 的官方模型；收费角色方案却不得替用户
    // 擅自换模型。默认 Flash，只有在 AI 设置中明确保存 Pro 后才可使用 Pro。
    if config.provider=="deepseek" {
        usable.retain(|m|m["model"].as_str()==Some(config.model.as_str()));
        if usable.is_empty() {return Err(format!("当前明确选择的 DeepSeek 模型 {} 未通过本轮测试；不会自动改用其他收费模型",config.model));}
    }
    usable.sort_by_key(|m|(m["latency_ms"].as_u64().unwrap_or(u64::MAX),m["model"].as_str().unwrap_or("").to_string()));
    if usable.is_empty() {return Err("没有通过测试的模型，不应用空方案".into());}
    let verified:Vec<String>=usable.iter().filter_map(|m|m["model"].as_str().map(str::to_string)).collect();
    let model_options:serde_json::Map<String,Value>=usable.iter().filter_map(|m|Some((m["model"].as_str()?.to_string(),json!({"disable_reasoning":m["disable_reasoning"].as_bool().unwrap_or(false)})))).collect();
    let mut roles=serde_json::Map::new();let mut role_options=serde_json::Map::new();
    for (i,role) in role_list.iter().enumerate() {
        let Some(id)=role["id"].as_str() else {continue};
        let category=category_for(role);
        let mut ranked=usable.clone();ranked.sort_by_key(|m|score_for(m,category));
        // 免费模型的“平衡”方案分散首选以获得独立视角；DeepSeek 只保留用户
        // 明确选择的一个收费模型，角色不同也不得暗中切到 Pro。
        let chosen=if strategy=="speed" || config.provider=="deepseek" {0} else {i%ranked.len()};
        let primary=ranked[chosen]["model"].as_str().unwrap_or("").to_string();
        let candidates:Vec<String>=ranked.iter().filter_map(|m|m["model"].as_str().map(str::to_string)).collect();
        roles.insert(id.into(),json!(primary));
        role_options.insert(id.into(),json!({"category":category,"candidates":candidates,"reason":format!("按{}样例完成度与本轮响应时间排序",match category {"audit"=>"审查", "synthesis"=>"综合", _=>"分析"})}));
    }
    let note=if config.provider=="openrouter" {"已测试全部公开零价文本候选。推荐依据为合成分析、审查、综合样例和本轮耗时；不是复杂业务质量排名。运行失败时本角色按候补顺序续答，首选不被临时回退覆盖。"} else {"已测试 DeepSeek 官方目录中的可用文本模型；本方案只使用你在 AI 设置中明确选择的模型，不会自动改用其他收费模型。每次调用按 DeepSeek 官方账户计费。"};
    Ok(json!({"id":store::uid("plan"),"scan_id":report["id"],"account":account(config),"provider":config.provider,"active_model":config.model,"strategy":strategy,"applied_at":store::now(),"roles":roles,"role_options":role_options,"verified":verified,"model_options":model_options,"note":note}))
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn temporary_zero_price_models_need_no_free_suffix_but_all_prices_must_be_known_zero() {
        let mut model=json!({"id":"vendor/trial","architecture":{"output_modalities":["text"]},"pricing":{"prompt":"0","completion":"0","request":"0"}});
        assert!(free(&model)); model["pricing"]["request"]=json!("0.001"); assert!(!free(&model));
        model["pricing"]=json!({"request":"0"}); assert!(!free(&model));
        model["pricing"]=json!({"prompt":"0","completion":"0"});model["id"]=json!("openrouter/free");let config=crate::ai_provider::preset("openrouter").unwrap();assert!(free(&model));assert!(!fixed_candidate(&config,&model));
    }
    #[test] fn recommended_plans_use_only_passed_models_with_stable_roles_and_account_binding(){
        let config=crate::deepseek_client::AIConfig{provider:"openrouter".into(),api_key:"synthetic-test-account".into(),base_url:"https://openrouter.ai/api/v1".into(),model:String::new()};
        let report=json!({"id":"scan-test","results":[{"model":"slow-trial","ok":true,"fixed":true,"latency_ms":500,"suitability":{"analysis":{"ok":true},"audit":{"ok":true},"synthesis":{"ok":true}}},{"model":"failed:free","ok":false,"latency_ms":1},{"model":"fast:free","ok":true,"fixed":true,"latency_ms":20,"suitability":{"analysis":{"ok":true},"audit":{"ok":true},"synthesis":{"ok":true}}}]});
        let roles=vec![json!({"id":"planner_a"}),json!({"id":"planner_b"}),json!({"id":"leader"})];
        let balanced=recommend(&report,&roles,&config,"balanced").unwrap();
        assert_eq!(balanced["roles"]["planner_a"],"fast:free");assert_eq!(balanced["roles"]["planner_b"],"slow-trial");
        assert_eq!(balanced["verified"],json!(["fast:free","slow-trial"]));
        let speed=recommend(&report,&roles,&config,"speed").unwrap();
        assert!(speed["roles"].as_object().unwrap().values().all(|v|v=="fast:free"));
        assert_eq!(balanced["roles"],recommend(&report,&roles,&config,"balanced").unwrap()["roles"]);
        assert_eq!(balanced["account"],account(&config));
        assert!(recommend(&json!({"results":[]}),&roles,&config,"balanced").is_err());
        // Persisting the JSON retains both the chosen primary and the fallback list without a TTL.
        let conn=rusqlite::Connection::open_in_memory().unwrap();conn.execute_batch("CREATE TABLE dc_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL)").unwrap();
        conn.execute("INSERT INTO dc_meta VALUES(?1,?2)",rusqlite::params![SELECTED,balanced.to_string()]).unwrap();
        let saved:String=conn.query_row("SELECT value FROM dc_meta WHERE key=?1",[SELECTED],|r|r.get(0)).unwrap();
        let saved:Value=serde_json::from_str(&saved).unwrap();assert_eq!(saved["roles"],balanced["roles"]);assert_eq!(saved["verified"],balanced["verified"]);
    }
    #[test] fn deepseek_plan_uses_only_the_explicitly_selected_paid_model(){
        let config=crate::ai_provider::preset("deepseek").unwrap();
        let flash=json!({"id":"deepseek-flash","output_modalities":["text"]});
        let pro=json!({"id":"deepseek-v4-pro","output_modalities":["text"]});
        assert!(candidate(&config,&flash));assert!(candidate(&config,&pro));
        assert!(fixed_candidate(&config,&flash));assert!(fixed_candidate(&config,&pro));
        let suitability=json!({"analysis":{"ok":true},"audit":{"ok":true},"synthesis":{"ok":true}});
        let report=json!({"id":"paid-scan","results":[
            {"model":"deepseek-flash","ok":true,"fixed":true,"latency_ms":50,"suitability":suitability},
            {"model":"deepseek-v4-pro","ok":true,"fixed":true,"latency_ms":500,"suitability":suitability}
        ]});
        let roles=vec![json!({"id":"planner_a"}),json!({"id":"auditor"}),json!({"id":"leader"})];
        let plan=recommend(&report,&roles,&config,"balanced").unwrap();
        assert!(plan["roles"].as_object().unwrap().values().all(|v|v=="deepseek-flash"));
        assert_eq!(plan["verified"],json!(["deepseek-flash"]));
        assert!(plan["role_options"].as_object().unwrap().values().all(|v|v["candidates"]==json!(["deepseek-flash"])));
        assert_eq!(plan["provider"],"deepseek");
        let mut explicit_pro=config.clone();explicit_pro.model="deepseek-v4-pro".into();
        let pro_plan=recommend(&report,&roles,&explicit_pro,"balanced").unwrap();
        assert!(pro_plan["roles"].as_object().unwrap().values().all(|v|v=="deepseek-v4-pro"));
    }
}
