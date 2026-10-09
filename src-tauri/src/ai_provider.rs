//! Shared cost/model policy for every AI entry point. Never falls back to paid service.
use crate::deepseek_client::AIConfig;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
pub const DEFAULT_FREE_MODEL:&str="inclusionai/ling-3.1-flash";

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
    if config.base_url.trim_end_matches('/') != expected.base_url || config.model != expected.model {
        return Err("AI配置不符合费用限制：OpenRouter固定已验收免费模型，DeepSeek仅deepseek-flash，地址不可替换".into());
    }
    Ok(())
}

fn zero(v: &Value) -> bool { v.as_f64().or_else(||v.as_str().and_then(|s|s.parse::<f64>().ok())).is_some_and(|n|n==0.0) }

pub fn free_models(catalog: &Value, body: &Value) -> Vec<String> {
    let required: Vec<_> = ["tools", "tool_choice", "response_format", "temperature", "max_tokens"]
        .into_iter().filter(|k|body.get(*k).is_some()).collect();
    // Routing estimate, not a tokenizer. The provider enforces its real limit;
    // never shorten or drop the original messages to fit it.
    let text = body["messages"].to_string();
    let estimated = text.chars().map(|c|if c.is_ascii(){1usize}else{4}).sum::<usize>()/4
        + body["max_tokens"].as_u64().unwrap_or(4096) as usize + 4096;
    let mut candidates: Vec<_> = catalog["data"].as_array().into_iter().flatten().filter(|m| {
        let id=m["id"].as_str().unwrap_or("");
        (id.ends_with(":free") || id==DEFAULT_FREE_MODEL) && !id.to_lowercase().contains("deepseek")
            && zero(&m["pricing"]["prompt"]) && zero(&m["pricing"]["completion"])
            && m["pricing"].as_object().is_some_and(|p|p.values().all(zero))
            && m["context_length"].as_u64().unwrap_or(0) >= estimated as u64
            && required.iter().all(|k|m["supported_parameters"].as_array().is_some_and(|a|a.iter().any(|v|v==*k)))
    }).collect();
    candidates.sort_by(|a,b|(a["id"]!=DEFAULT_FREE_MODEL).cmp(&(b["id"]!=DEFAULT_FREE_MODEL)).then_with(||b["context_length"].as_u64().cmp(&a["context_length"].as_u64())).then_with(||a["id"].as_str().cmp(&b["id"].as_str())));
    let mut ids=Vec::new();
    for m in candidates {if let Some(id)=m["id"].as_str(){if !ids.iter().any(|x|x==id){ids.push(id.to_string());}if ids.len()==3{break;}}}
    ids
}

async fn catalog(client: &reqwest::Client) -> Result<Value,String> {
    static CACHE: OnceLock<Mutex<Option<(Instant,Value)>>> = OnceLock::new();
    let cache=CACHE.get_or_init(||Mutex::new(None));
    if let Some((at,v))=cache.lock().map_err(|_|"模型缓存不可用")?.as_ref() {
        if at.elapsed()<Duration::from_secs(300) {return Ok(v.clone());}
    }
    // The user controls privacy/provider permissions in their OpenRouter account.
    // Let the router enforce those settings instead of imposing an extra ZDR filter.
    let response=client.get("https://openrouter.ai/api/v1/models").timeout(Duration::from_secs(20)).send().await.map_err(|_e|{
        #[cfg(test)]
        eprintln!("Model catalog connection: {_e:?}");
        "无法刷新免费模型列表，请稍后重试；未切换收费服务"
    })?;
    if !response.status().is_success() {return Err("免费模型列表不可用；未切换收费服务".into());}
    let v:Value=response.json().await.map_err(|_|"免费模型列表无效")?;
    *cache.lock().map_err(|_|"模型缓存不可用")?=Some((Instant::now(),v.clone()));
    Ok(v)
}

pub async fn send_chat(config: &AIConfig, mut body: Value, timeout: u64) -> Result<reqwest::Response,String> {
    validate(config)?;
    if config.api_key.trim().is_empty() {return Err("请先配置所选服务的API Key".into());}
    // The system-proxy feature honors the user's Windows proxy settings.
    // Certificate and hostname verification stay enabled.
    let builder=reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
    #[cfg(test)]
    let builder=if config.provider=="mock" {builder.no_proxy()} else {builder};
    let client=builder.build().map_err(|_|"无法初始化AI连接")?;
    if config.provider=="openrouter" {
        body["reasoning"]=json!({"enabled":true,"max_tokens":2048});
        // Some endpoints accept auto tool calls but reject tool_choice=none.
        // Omitting the definitions ends tool use while preserving full history.
        let finishing=body["tool_choice"]=="none";
        if finishing {body.as_object_mut().unwrap().remove("tools");body.as_object_mut().unwrap().remove("tool_choice");}
        // Some free endpoints advertise JSON mode but reject it together with
        // tools. The caller still strictly parses and validates the final JSON.
        if body.as_object_mut().unwrap().remove("response_format").is_some() {
            if let Some(messages)=body["messages"].as_array_mut(){messages.push(json!({"role":"user","content":"最终答复必须是前述协议要求的纯JSON，不要Markdown。仍可先调用工具核对；不要省略必填字段或宣称未完成的工作已完成。"}));}
        }
        let models=free_models(&catalog(&client).await?,&body);
        #[cfg(test)]
        println!("OPENROUTER candidates={:?} request_bytes={}",models,body.to_string().len());
        if !models.iter().any(|m|m==DEFAULT_FREE_MODEL) {return Err("默认免费模型目前不满足零价格、工具能力或完整数据容量要求。请稍后重试，或手动选择DeepSeek Flash备用；未截断数据或随机换模型".into());}
        body["model"]=json!(DEFAULT_FREE_MODEL);
        body.as_object_mut().unwrap().remove("models");body.as_object_mut().unwrap().remove("route");
        body["provider"]=json!({"require_parameters":true,"allow_fallbacks":true,"max_price":{"prompt":0,"completion":0}});
        body.as_object_mut().unwrap().remove("plugins");
    } else if config.provider=="deepseek" {
        body["model"]=json!("deepseek-flash");
        body["thinking"]=json!({"type":"disabled"});
    }
    let base=config.base_url.trim_end_matches('/');
    let url=if base.ends_with("/chat/completions") {base.to_string()} else if base.ends_with("/v1") {format!("{base}/chat/completions")} else {format!("{base}/v1/chat/completions")};
    let mut response=client.post(&url).bearer_auth(&config.api_key).json(&body).timeout(Duration::from_secs(timeout)).send().await.map_err(|_|"AI网络连接失败或超时；未切换收费服务")?;
    // Bounded retry on the same pinned model only. Never silently downgrade to
    // an unrelated model to turn a provider failure into an inaccurate result.
    for pause in [3,8] {
        if !matches!(response.status().as_u16(),429|502|503|504){break;}
        tokio::time::sleep(Duration::from_secs(pause)).await;
        response=client.post(&url).bearer_auth(&config.api_key).json(&body).timeout(Duration::from_secs(timeout)).send().await.map_err(|_|"AI重试连接失败；未更换模型或收费服务")?;
    }
    if !response.status().is_success() {
        let code=response.status().as_u16();
        let error=response.json::<Value>().await.unwrap_or(Value::Null);
        let detail=format!("{} {}",error["error"]["message"].as_str().unwrap_or(""),error["error"]["metadata"]["raw"].as_str().unwrap_or(""));
        let detail=detail.replace(&config.api_key,"[redacted]").chars().take(600).collect::<String>();
        let hint=match code {401|403=>"密钥无效或访问权限受限",402=>"账户额度或余额限制",429=>"请求限流或当日免费额度已用完",400|404=>"模型不支持本次请求或完整数据超过容量",_=>"服务暂时不可用"};
        return Err(format!("{} HTTP {code}：{hint}。{detail}。请稍后重试或在AI设置选择备用；未自动切换收费模型",config.provider));
    }
    Ok(response)
}

// Large full-workbook jobs need streaming keep-alives to avoid an upstream
// idle timeout. Assemble a complete envelope before exposing any results.
pub async fn chat(config:&AIConfig,mut body:Value,timeout:u64)->Result<Value,String>{
    if config.provider=="openrouter" {body["stream"]=json!(true);body["stream_options"]=json!({"include_usage":true});}
    let response=send_chat(config,body,timeout).await?;
    let raw=response.text().await.map_err(|_|"AI响应接收中断，未使用部分结果")?;
    decode_chat(&raw).map_err(|e|e.replace(&config.api_key,"[redacted]"))
}
fn decode_chat(raw:&str)->Result<Value,String>{
    if let Ok(v)=serde_json::from_str::<Value>(raw){
        if v.get("error").is_some(){return Err(format!("AI服务返回错误：{}",v["error"].to_string().chars().take(500).collect::<String>()));}
        if v["choices"].is_array(){return Ok(v);}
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
    #[tokio::test]
    #[ignore = "explicitly authorized live provider test, synthetic data only"]
    async fn live_synthetic_tool_and_json() {
        let provider=std::env::var("AI_PROBE_PROVIDER").unwrap();
        let config=crate::deepseek_client::load_provider_config(&provider).unwrap();
        let mut messages=json!([{"role":"user","content":"这是合成接口测试。调用calculate计算6000+4000（单位分）；收到工具结果后只返回JSON：{\"total_cents\":10000,\"equal\":true}，不得改金额。"}]);
        let tools=json!([{"type":"function","function":{"name":"calculate","description":"整数分相加","parameters":{"type":"object","properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"required":["a","b"]}}}]);
        let first:Value=send_chat(&config,json!({"model":config.model,"messages":messages,"tools":tools,"tool_choice":{"type":"function","function":{"name":"calculate"}},"temperature":0,"max_tokens":1024}),90).await.unwrap().json().await.unwrap();
        let msg=&first["choices"][0]["message"];
        let calls=msg["tool_calls"].as_array().expect("must call calculation tool");
        assert_eq!(calls.len(),1);
        let args:Value=serde_json::from_str(calls[0]["function"]["arguments"].as_str().unwrap()).unwrap();
        assert_eq!(calls[0]["function"]["name"],"calculate");
        let total=args["a"].as_i64().unwrap()+args["b"].as_i64().unwrap();assert_eq!(total,10000);
        messages.as_array_mut().unwrap().push(msg.clone());
        messages.as_array_mut().unwrap().push(json!({"role":"tool","tool_call_id":calls[0]["id"],"content":json!({"total_cents":total}).to_string()}));
        let final_response:Value=send_chat(&config,json!({"model":config.model,"messages":messages,"tools":tools,"tool_choice":"none","response_format":{"type":"json_object"},"temperature":0,"max_tokens":1024}),90).await.unwrap().json().await.unwrap();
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
        let mut primary=json!({"id":DEFAULT_FREE_MODEL,"pricing":{"prompt":"0","completion":"0"},"context_length":262144,"supported_parameters":["tools"]});
        let larger=json!({"id":"other/large:free","pricing":{"prompt":"0","completion":"0"},"context_length":1000000,"supported_parameters":["tools"]});
        let body=json!({"tools":[],"messages":[]});assert_eq!(free_models(&json!({"data":[larger,primary.clone()]}),&body)[0],DEFAULT_FREE_MODEL);
        primary["pricing"]["completion"]=json!("0.000001");assert!(free_models(&json!({"data":[primary]}),&body).is_empty());
    }
    #[test]fn streaming_tool_fragments_require_complete_termination(){
        let raw=concat!("data: {\"model\":\"test\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"check\",\"arguments\":\"{\\\"n\\\":\"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"42}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\ndata: [DONE]\n");
        let value=decode_chat(raw).unwrap();assert_eq!(value["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"],"{\"n\":42}");
        assert!(decode_chat(raw.split("data: [DONE]").next().unwrap()).is_err());assert!(decode_chat("data: {\"error\":{\"message\":\"unavailable\"}}\n\ndata: [DONE]").is_err());
    }
}
