//! Explicit, persistent committee model testing and user-applied role plans.
use super::{models, store};
use serde_json::{json, Value};
use std::{collections::HashSet, sync::atomic::{AtomicBool, Ordering}};
static RUNNING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);
const REPORT: &str = "council_model_scan_v1";
const SELECTED: &str = "council_selected_plan_v1";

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
    read(SELECTED).filter(|v| v["account"].as_str() == Some(account(config).as_str()))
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
    json!({"running":RUNNING.load(Ordering::SeqCst),"report":read(REPORT).filter(|v|v["account"].as_str()==Some(account(&config).as_str())),"selected":selected(&config)})
}
pub fn cancel() { CANCEL.store(true, Ordering::SeqCst); }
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
fn fixed_candidate(model:&Value)->bool { model["id"].as_str()!=Some("openrouter/free") }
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
    if RUNNING.swap(true, Ordering::SeqCst) { return Err("已有免费模型批量测试正在进行".into()); }
    struct Reset;
    impl Drop for Reset { fn drop(&mut self) { RUNNING.store(false, Ordering::SeqCst); } }
    let _reset = Reset;
    CANCEL.store(false, Ordering::SeqCst);
    let config = crate::deepseek_client::load_ai_config();
    if config.provider != "openrouter" || config.api_key.is_empty() { return Err("请先配置 OpenRouter 服务与密钥".into()); }
    // 委员会专用公开目录，不替换普通 AI 功能的账户范围目录。
    crate::ai_provider::invalidate_public_catalog(&config);
    let cancelled=async {loop {if CANCEL.load(Ordering::SeqCst){break;}tokio::time::sleep(std::time::Duration::from_millis(100)).await;}};
    let catalog = tokio::select! {
        result=crate::ai_provider::public_catalog_snapshot(&config)=>result?,
        _=cancelled=>return Err("已停止读取模型目录，原有测试结果与固定方案保留".into())
    };
    let mut seen=HashSet::new();
    let mut models: Vec<Value> = catalog["data"].as_array().into_iter().flatten()
        .filter(|m|free(m)).filter(|m|seen.insert(m["id"].as_str().unwrap_or("").to_string())).cloned().collect();
    models.sort_by_key(|m|m["id"].as_str().unwrap_or("").to_string());
    let mut report = json!({"id":store::uid("scan"),"account":account(&config),"source":"openrouter_public_catalog","started_at":store::now(),"complete":false,"total":models.len(),"results":[]});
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
                json!({"model":id,"name":model["name"],"ok":ok,"fixed":fixed_candidate(&model),"detail":detail,"suitability":suitability,"latency_ms":start.elapsed().as_millis() as u64,"context_length":model["context_length"],"expiration_date":model["expiration_date"],"parameters":model["supported_parameters"],"disable_reasoning":supports("reasoning")&&!mandatory})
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
    let report=read(REPORT).ok_or("请先测试免费模型")?;
    if report["id"]!=scan_id || report["account"]!=account(&config) { return Err("测试结果已更换或属于其他账户，请刷新".into()); }
    if report["complete"]!=true || report["cancelled"]==true { return Err("请完成本轮全部模型测试后再应用固定方案，避免把半份结果误当作完整推荐".into()); }
    let plan=recommend(&report,&super::dc_list_roles()?,&config,&strategy)?;
    write(SELECTED,&plan)?;
    Ok(plan)
}
fn recommend(report:&Value,role_list:&[Value],config:&crate::deepseek_client::AIConfig,strategy:&str)->Result<Value,String>{
    let mut usable:Vec<Value>=report["results"].as_array().into_iter().flatten().filter(|m|m["ok"]==true&&m["fixed"]!=false).cloned().collect();
    if !["speed","balanced"].contains(&strategy) {return Err("未知分配方案".into());}
    usable.sort_by_key(|m|(m["latency_ms"].as_u64().unwrap_or(u64::MAX),m["model"].as_str().unwrap_or("").to_string()));
    if usable.is_empty() {return Err("没有通过测试的模型，不应用空方案".into());}
    let verified:Vec<String>=usable.iter().filter_map(|m|m["model"].as_str().map(str::to_string)).collect();
    let model_options:serde_json::Map<String,Value>=usable.iter().filter_map(|m|Some((m["model"].as_str()?.to_string(),json!({"disable_reasoning":m["disable_reasoning"].as_bool().unwrap_or(false)})))).collect();
    let mut roles=serde_json::Map::new();let mut role_options=serde_json::Map::new();
    for (i,role) in role_list.iter().enumerate() {
        let Some(id)=role["id"].as_str() else {continue};
        let category=category_for(role);
        let mut ranked=usable.clone();ranked.sort_by_key(|m|score_for(m,category));
        let chosen=if strategy=="speed" {0} else {i%ranked.len()};
        let primary=ranked[chosen]["model"].as_str().unwrap_or("").to_string();
        let candidates:Vec<String>=ranked.iter().filter_map(|m|m["model"].as_str().map(str::to_string)).collect();
        roles.insert(id.into(),json!(primary));
        role_options.insert(id.into(),json!({"category":category,"candidates":candidates,"reason":format!("按{}样例完成度与本轮响应时间排序",match category {"audit"=>"审查", "synthesis"=>"综合", _=>"分析"})}));
    }
    Ok(json!({"id":store::uid("plan"),"scan_id":report["id"],"account":account(config),"strategy":strategy,"applied_at":store::now(),"roles":roles,"role_options":role_options,"verified":verified,"model_options":model_options,"note":"已测试全部公开零价文本候选。推荐依据为合成分析、审查、综合样例和本轮耗时；不是复杂业务质量排名。运行失败时本角色按候补顺序续答，首选不被临时回退覆盖。"}))
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn temporary_zero_price_models_need_no_free_suffix_but_all_prices_must_be_known_zero() {
        let mut model=json!({"id":"vendor/trial","architecture":{"output_modalities":["text"]},"pricing":{"prompt":"0","completion":"0","request":"0"}});
        assert!(free(&model)); model["pricing"]["request"]=json!("0.001"); assert!(!free(&model));
        model["pricing"]=json!({"request":"0"}); assert!(!free(&model));
        model["pricing"]=json!({"prompt":"0","completion":"0"});model["id"]=json!("openrouter/free");assert!(free(&model));assert!(!fixed_candidate(&model));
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
}
