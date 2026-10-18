//! Shared cost/model policy for every AI entry point. Never falls back to paid service.
use crate::deepseek_client::AIConfig;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
pub const DEFAULT_FREE_MODEL:&str="nvidia/nemotron-3-ultra-550b-a55b:free";
pub const FLASH_OPTION:&str="free-flash-auto";
pub const FLASH_MODEL:&str="inclusionai/ling-3.1-flash";
const FREE_AUTO_ROUTER:&str="openrouter/free";
pub const FREE_PRIORITY:[&str;3]=[DEFAULT_FREE_MODEL,"nvidia/nemotron-3.5-lightning:free","thinkingmachines/inkling:free"];
pub fn valid_selection(model:&str)->bool { model==DEFAULT_FREE_MODEL || model==FLASH_OPTION }
pub fn routes(config:&AIConfig)->Vec<String>{
    #[cfg(test)] if config.provider=="mock" {return config.model.split(',').map(str::to_string).collect();}
    if config.provider!="openrouter" {return vec![config.model.clone()];}
    let mut models=FREE_PRIORITY.iter().map(|s|s.to_string()).collect::<Vec<_>>();
    if config.model==FLASH_OPTION{models.insert(0,FLASH_MODEL.into());}else{models.push(FLASH_MODEL.into());}
    models
}


pub fn preset(provider: &str) -> Result<AIConfig, String> {
    let (base, model) = match provider {
        "openrouter" => ("https://openrouter.ai/api/v1", DEFAULT_FREE_MODEL),
        "deepseek" => ("https://api.deepseek.com", "deepseek-flash"),
        _ => return Err("仅支持OpenRouter免费模型或DeepSeek Flash备用".into()),
    };
    Ok(AIConfig { provider: provider.into(), api_key: String::new(), base_url: base.into(), model: model.into() })
}

pub fn validate(config: &AIConfig) -> Result<(), String> {
    #[cfg(test)]
    if config.provider == "mock" && config.base_url.starts_with("http://127.0.0.1:") { return Ok(()); }
    let expected = preset(&config.provider)?;
    if config.base_url.trim_end_matches('/') != expected.base_url || (config.provider=="openrouter" && !valid_selection(&config.model) || config.provider!="openrouter" && config.model != expected.model) {
        return Err("AI配置不符合费用限制：OpenRouter仅允许免费优先队列或Flash小数据模式，DeepSeek仅deepseek-flash，地址不可替换".into());
    }
    Ok(())
}

fn zero(v: &Value) -> bool { v.as_f64().or_else(||v.as_str().and_then(|s|s.parse::<f64>().ok())).is_some_and(|n|n==0.0) }
fn estimated_context_tokens(body:&Value)->usize {
    let text=body["messages"].to_string();let mut ascii=0usize;let mut unicode=0usize;
    for c in text.chars(){if c.is_ascii(){ascii+=1}else{unicode+=1}}
    // Conservative routing estimate, not an exact tokenizer. The provider is
    // authoritative; an actual capacity error triggers smaller work units.
    ascii.div_ceil(3)+(unicode*3).div_ceil(2)+body["max_tokens"].as_u64().unwrap_or(4096) as usize+16384
}

pub fn free_models(catalog: &Value, body: &Value) -> Vec<String> {
    let required: Vec<_> = ["tools", "tool_choice", "response_format", "temperature", "max_tokens"]
        .into_iter().filter(|k|body.get(*k).is_some()).collect();
    // Routing estimate, not a tokenizer. The provider enforces its real limit;
    // never shorten or drop the original messages to fit it.
    let estimated = estimated_context_tokens(body);
    let mut candidates: Vec<_> = catalog["data"].as_array().into_iter().flatten().filter(|m| {
        let id=m["id"].as_str().unwrap_or("");
        (id.ends_with(":free") || id==FLASH_MODEL) && !id.to_lowercase().contains("deepseek")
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

fn eligible_routes(mut preferred: Vec<String>, available: Vec<String>, small_format_request: bool) -> Vec<String> {
    preferred.retain(|model| available.contains(model));
    if small_format_request {preferred.insert(0,FREE_AUTO_ROUTER.into());}
    let extra = available.into_iter().filter(|model| !preferred.contains(model)).take(2).collect::<Vec<_>>();
    preferred.extend(extra);
    preferred
}

async fn catalog(client: &reqwest::Client,config:&AIConfig) -> Result<Value,String> {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<u64,(Instant,Value)>>> = OnceLock::new();
    let cache=CACHE.get_or_init(||Mutex::new(std::collections::HashMap::new()));
    let key=account(config);
    if let Some((at,v))=cache.lock().map_err(|_|"模型缓存不可用")?.get(&key) {
        if at.elapsed()<Duration::from_secs(300) {return Ok(v.clone());}
    }
    // The user controls privacy/provider permissions in their OpenRouter account.
    // Prefer the catalog filtered by that account's privacy settings and guardrails.
    if let Ok(response)=client.get("https://openrouter.ai/api/v1/models/user")
        .bearer_auth(&config.api_key).timeout(Duration::from_secs(20)).send().await {
        if response.status().is_success() {
            if let Ok(v)=response.json::<Value>().await {
                cache.lock().map_err(|_|"模型缓存不可用")?.insert(key,(Instant::now(),v.clone()));
                return Ok(v);
            }
        }
    }
    // The public catalog is a fallback when an account-scoped read is unavailable.
    let response=client.get("https://openrouter.ai/api/v1/models").timeout(Duration::from_secs(20)).send().await.map_err(|_e|{
        #[cfg(test)]
        eprintln!("Model catalog connection: {_e:?}");
        "无法刷新免费模型列表，请稍后重试；未切换收费服务"
    })?;
    if !response.status().is_success() {return Err("免费模型列表不可用；未切换收费服务".into());}
    let v:Value=response.json().await.map_err(|_|"免费模型列表无效")?;
    cache.lock().map_err(|_|"模型缓存不可用")?.insert(key,(Instant::now(),v.clone()));
    Ok(v)
}

// Failure cooldown prevents each tool round retrying a currently unavailable endpoint.
fn cooldowns()-> &'static Mutex<std::collections::HashMap<(u64,String),Instant>> {
    static C:OnceLock<Mutex<std::collections::HashMap<(u64,String),Instant>>>=OnceLock::new();
    C.get_or_init(||Mutex::new(std::collections::HashMap::new()))
}
fn account(config:&AIConfig)->u64 {use std::hash::{Hash,Hasher};let mut h=std::collections::hash_map::DefaultHasher::new();config.api_key.hash(&mut h);h.finish()}
pub fn mark_unproductive(config:&AIConfig,model:&str){if config.provider!="deepseek"{if let Ok(mut c)=cooldowns().lock(){c.insert((account(config),model.into()),Instant::now());}}}
pub fn transient_error(error:&str)->bool {
    if error.contains("HTTP 400") || error.contains("HTTP 403") {return false;}
    ["HTTP 429","HTTP 500","HTTP 502","HTTP 503","HTTP 504","连接超时","网络连接失败","响应接收中断"].iter().any(|s|error.contains(s))
}
pub fn routed_model(response:&Value)->&str {response["routed_model"].as_str().or_else(||response["model"].as_str()).unwrap_or("")}
fn cooling(config:&AIConfig,model:&str)->bool {cooldowns().lock().ok().and_then(|c|c.get(&(account(config),model.into())).copied()).is_some_and(|t|t.elapsed()<Duration::from_secs(300))}

fn client(config:&AIConfig)->Result<reqwest::Client,String>{
    let builder=reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
    #[cfg(test)] if config.provider=="mock" {return builder.no_proxy().build().map_err(|_|"无法初始化测试连接".into());}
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
    if body["messages"].to_string().len()>crate::ai_batch::context_limit(config) {
        return Err("AI_CONTEXT_LIMIT：本片上下文超过客户端容量，将缩小分片；原始数据保留".into());
    }
    let client=client(config)?;
    let mut models=routes(config);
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
        models=eligible_routes(models,available,small_format_request);
        body["provider"]=json!({"require_parameters":true,"allow_fallbacks":true,"max_price":{"prompt":0,"completion":0}});
    }else if config.provider=="deepseek" {body["thinking"]=json!({"type":"disabled"});}
    models.retain(|m|!excluded.contains(m));
    let active:Vec<_>=models.iter().filter(|m|!cooling(config,m)).cloned().collect();
    if !active.is_empty(){models=active;}
    if models.is_empty(){return Err("配置的免费模型当前均未满足零价格、工具能力或容量要求；未调用收费服务".into());}
    let base=config.base_url.trim_end_matches('/');
    let url=if base.ends_with("/v1"){format!("{base}/chat/completions")}else{format!("{base}/v1/chat/completions")};
    let mut attempts=vec![];
    for model in models {
        body["model"]=json!(model);
        progress(&format!("正在调用 {model}；本片 {} KB",body["messages"].to_string().len()/1024));
        let started=Instant::now();
        let pending=client.post(&url).bearer_auth(&config.api_key).json(&body).timeout(Duration::from_secs(timeout)).send();
        tokio::pin!(pending);
        let response=loop {tokio::select!{r=&mut pending=>break r,_=tokio::time::sleep(Duration::from_secs(10))=>progress(&format!("等待 {model} 响应，已用 {} 秒",started.elapsed().as_secs()))}};
        let error=match response {
            Ok(response) if response.status().is_success()=>return Ok((response,model,attempts)),
            Ok(response)=>{
                let code=response.status().as_u16();let err=response.json::<Value>().await.unwrap_or(Value::Null);
                let detail=format!("{} {}",err["error"]["message"].as_str().unwrap_or(""),err["error"]["metadata"]["raw"].as_str().unwrap_or(""));
                let detail=detail.replace(&config.api_key,"[redacted]").chars().take(350).collect::<String>();
                if code==401 || code==402{return Err(format!("{} HTTP {code}：账户密钥或额度不可用。{detail}",config.provider));}
                format!("HTTP {code}：{detail}")
            },
            Err(e)=>if e.is_timeout(){"连接超时".into()}else{"网络连接失败".into()},
        };
        mark_unproductive(config,&model);
        progress(&format!("{model} 未完成：{error}；自动尝试下一个免费模型"));
        attempts.push(json!({"model":model,"error":error}));
    }
    if attempts.iter().any(|a|a["error"].as_str().is_some_and(|e|e.contains("context length") || e.contains("maximum context"))) {
        return Err(format!("AI_CONTEXT_LIMIT：服务端报告本片超过模型上下文容量，将按最多3片重新核对。{}",json!(attempts)));
    }
    Err(format!("免费模型本轮均未成功，已停止重复请求；已完成分片保留。{}",json!(attempts)))
}
pub async fn send_chat(config:&AIConfig,body:Value,timeout:u64)->Result<reqwest::Response,String>{
    send_routed(config,body,timeout,&[],&|_|{}).await.map(|x|x.0)
}
pub async fn chat(config:&AIConfig,body:Value,timeout:u64)->Result<Value,String>{chat_progress(config,body,timeout,&|_|{}).await}
pub async fn chat_progress(config:&AIConfig,body:Value,timeout:u64,progress:&(dyn Fn(&str)+Sync))->Result<Value,String>{
    chat_progress_excluding(config,body,timeout,&[],progress).await
}
pub async fn chat_progress_excluding(config:&AIConfig,mut body:Value,timeout:u64,skip:&[String],progress:&(dyn Fn(&str)+Sync))->Result<Value,String>{
    if config.provider=="openrouter"{body["stream"]=json!(true);body["stream_options"]=json!({"include_usage":true});}
    let mut excluded=skip.to_vec();let mut audit=vec![];
    for _ in 0..routes(config).len(){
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
                if value["choices"][0]["finish_reason"]=="length" {mark_unproductive(config,&model);excluded.push(model.clone());audit.push(json!({"model":model,"error":"输出达到长度上限"}));continue;}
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn retry_only_temporary_transport_failures() {
        assert!(transient_error("HTTP 429: rate limited"));
        assert!(transient_error("网络连接失败"));
        assert!(!transient_error("免费模型本轮均未成功：HTTP 403 unavailable；输出达到长度上限"));
        assert!(!transient_error("HTTP 400: context length exceeded"));
    }
    #[test] fn requested_priority_and_flash_option_are_stable(){
        let mut c=preset("openrouter").unwrap();
        assert_eq!(&routes(&c)[..3],&FREE_PRIORITY.map(str::to_string));
        c.model=FLASH_OPTION.into();assert!(validate(&c).is_ok());assert_eq!(routes(&c)[0],FLASH_MODEL);
        let catalog=json!({"data":FREE_PRIORITY.into_iter().chain([FLASH_MODEL]).map(|id|json!({"id":id,"context_length":1000000,"pricing":{"prompt":"0","completion":"0"},"supported_parameters":["tools","max_tokens"]})).collect::<Vec<_>>()});
        assert_eq!(free_models(&catalog,&json!({"tools":[],"max_tokens":8192,"messages":[]})).len(),4);
    }
    #[test] fn catalog_adds_only_two_verified_free_fallbacks_after_priority(){
        let preferred=vec!["primary".into(),"backup".into()];
        let available=vec!["primary".into(),"extra-a".into(),"extra-b".into(),"extra-c".into()];
        assert_eq!(eligible_routes(preferred.clone(),available.clone(),false),vec!["primary","extra-a","extra-b"]);
        assert_eq!(eligible_routes(preferred,available,true),vec![FREE_AUTO_ROUTER,"primary","extra-a","extra-b"]);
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
        for provider in ["openrouter","deepseek"] {
            let mut c=preset(provider).unwrap();assert!(validate(&c).is_ok());
            c.model="deepseek-v4-pro".into();assert!(validate(&c).is_err());
            c=preset(provider).unwrap();c.base_url="https://example.com".into();assert!(validate(&c).is_err());
        }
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
    fn pinned_model_is_selected_by_zero_price_not_a_free_suffix(){
        let mut primary=json!({"id":FLASH_MODEL,"pricing":{"prompt":"0","completion":"0"},"context_length":262144,"supported_parameters":["tools"]});
        let larger=json!({"id":"other/large:free","pricing":{"prompt":"0","completion":"0"},"context_length":1000000,"supported_parameters":["tools"]});
        let body=json!({"tools":[],"messages":[]});assert!(free_models(&json!({"data":[larger,primary.clone()]}),&body).contains(&FLASH_MODEL.to_string()));
        primary["pricing"]["completion"]=json!("0.000001");assert!(free_models(&json!({"data":[primary]}),&body).is_empty());
    }
    #[test]fn streaming_tool_fragments_require_complete_termination(){
        let raw=concat!("data: {\"model\":\"test\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"check\",\"arguments\":\"{\\\"n\\\":\"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"42}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n");
        let value=decode_chat(raw).unwrap();assert_eq!(value["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],"{\"n\":42}");
        assert!(decode_chat(raw.split("data: [DONE]").next().unwrap()).is_err());assert!(decode_chat("data: {\"error\":{\"message\":\"unavailable\"}}\n\ndata: [DONE]").is_err());
    }
}
