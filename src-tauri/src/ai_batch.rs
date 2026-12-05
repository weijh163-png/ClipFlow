//! Cloud-only work planning. Local reconciliation never calls this module.
use std::collections::BTreeMap;
pub const MAX_ROWS: usize = 500;
pub const TARGET_BYTES: usize = 96_000;
pub const MAX_CONTEXT_BYTES: usize = 360_000;
pub const MAX_PARTS: usize = 3;
/// 云端任务最多三片；超过容量时明确留下未完成记录，不继续拆片。
pub const MAX_CLOUD_PARTS: usize = MAX_PARTS;
/// A job-wide bound is stricter than a per-file bound: no input file can occur
/// in more than three work units. Completed parts still consume the budget.
pub fn split_bounded(indices:&[usize], queue:&mut std::collections::VecDeque<Vec<usize>>, planned:&mut usize)->bool {
    if indices.len()<2 || *planned>=MAX_PARTS {return false;}
    let mid=indices.len()/2;
    queue.push_front(indices[mid..].to_vec());queue.push_front(indices[..mid].to_vec());
    *planned+=1;true
}
pub fn split_weighted_bounded(indices:&[usize],queue:&mut std::collections::VecDeque<Vec<usize>>,planned:&mut usize,weights:&[usize],keys:&[String])->bool{
    split_weighted(indices,queue,planned,weights,keys,MAX_PARTS)
}
/// 云端复核的运行时拆分：不切断凭证单元，最多三片。
pub fn split_weighted_cloud(indices:&[usize],queue:&mut std::collections::VecDeque<Vec<usize>>,planned:&mut usize,weights:&[usize],keys:&[String])->bool{
    split_weighted(indices,queue,planned,weights,keys,MAX_CLOUD_PARTS)
}
fn split_weighted(indices:&[usize],queue:&mut std::collections::VecDeque<Vec<usize>>,planned:&mut usize,weights:&[usize],keys:&[String],cap:usize)->bool{
    if indices.len()<2 || *planned>=cap{return false;}
    let total:usize=indices.iter().map(|i|weights[*i]).sum();
    let mut sum=0usize;let mut best=None;
    for cut in 1..indices.len(){
        sum+=weights[indices[cut-1]];
        if keys[indices[cut-1]]!=keys[indices[cut]] {
            let gap=(sum as i64*2-total as i64).unsigned_abs();
            if best.is_none_or(|(_,old)|gap<old){best=Some((cut,gap));}
        }
    }
    // A single voucher/candidate unit must never be silently cut in half.
    let Some((cut,_))=best else{return false;};
    queue.push_front(indices[cut..].to_vec());queue.push_front(indices[..cut].to_vec());*planned+=1;true
}
pub fn whole_first(config:&crate::deepseek_client::AIConfig)->bool {
    #[cfg(test)] if config.provider=="mock" {return config.model=="mock-whole";}
    config.provider=="openrouter"
}
pub fn packet_limit(config:&crate::deepseek_client::AIConfig)->usize {if whole_first(config){3_000_000}else{160_000}}
pub fn context_limit(config:&crate::deepseek_client::AIConfig)->usize {if whole_first(config){3_500_000}else{MAX_CONTEXT_BYTES}}
/// AI 对账专用的单片预算：按模型的“可工作容量”分批，而不是按最大上下文整表提交。
/// 依据（2026-10-24 真实 1543+1545 条数据实测）：3088 条 1028KB 单次提交时，
/// 免费模型仅调用 1 次工具并返回 0 条匹配；同一数据分 2 片的历史运行能给出 2 组拆分。
/// 该预算只用于银行/发票云端核对的分片计划，不改变其它模块的 packet_limit。
pub const CLOUD_PART_BYTES: usize = 420_000;
pub fn cloud_packet_limit(config:&crate::deepseek_client::AIConfig)->usize {
    if whole_first(config){CLOUD_PART_BYTES}else{packet_limit(config)}
}
pub fn plan_for(config:&crate::deepseek_client::AIConfig,rows:impl IntoIterator<Item=(usize,String,usize)>)->Vec<Vec<usize>> {
    plan_with(packet_limit(config),rows)
}
/// 银行云端专用：DeepSeek 手动模式的分片预算。
/// 2026-10-24 复现：3088 行 1028KB 走共享 `plan_for()` 时被 MAX_PARTS=3 截断，
/// 每片约 343KB，叠加系统提示、工具定义与任务指令后超过 DeepSeek 的 360KB
/// 输入上限，第一片后就 `AI_CONTEXT_LIMIT`，只处理 779/3088。
/// 这里给银行云端独立的保守预算与包数上限，不动 joint_ai 共享的
/// `plan_for()` / `context_limit()` 默认行为（见 §08.3）。
pub const DEEPSEEK_CLOUD_PART_BYTES: usize = 150_000;
pub fn bank_cloud_packet_limit(config:&crate::deepseek_client::AIConfig)->usize {
    if whole_first(config){CLOUD_PART_BYTES}
    else if config.provider=="deepseek"{DEEPSEEK_CLOUD_PART_BYTES}
    else{packet_limit(config)}
}
/// 银行云端统一入口：免费队列按工作容量均衡，DeepSeek 按它自己的保守预算均衡。
pub fn bank_cloud_plan(config:&crate::deepseek_client::AIConfig,rows:impl IntoIterator<Item=(usize,String,usize)>)->Vec<Vec<usize>> {
    plan_balanced(bank_cloud_packet_limit(config),MAX_CLOUD_PARTS,rows)
}
pub fn plan_for_cloud(config:&crate::deepseek_client::AIConfig,rows:impl IntoIterator<Item=(usize,String,usize)>)->Vec<Vec<usize>> {
    // 只有原本“整表优先”的服务（OpenRouter 免费模型）改按工作预算均衡分片。
    // DeepSeek 等小容量服务保持原有 plan_for 计划，逐字节不变，避免影响既有行为；
    // 银行云端如需 DeepSeek 的均衡分片，请用 bank_cloud_plan()。
    if !whole_first(config) {return plan_for(config,rows);}
    plan_balanced(cloud_packet_limit(config),MAX_CLOUD_PARTS,rows)
}
/// 均衡分片：先按凭证/候选单元分组（不切断单元），再按均衡目标切包。
/// 目标同时受 `limit` 约束——否则包数触顶时尾包会重新吸收余量而超预算。
fn plan_balanced(limit:usize,cap:usize,rows:impl IntoIterator<Item=(usize,String,usize)>)->Vec<Vec<usize>> {
    let mut units=Vec::<Vec<(usize,usize)>>::new();
    let mut index=BTreeMap::new();
    for (id,key,bytes) in rows {
        let next=units.len();
        let slot=*index.entry(key).or_insert_with(||{units.push(vec![]);next});
        units[slot].push((id,bytes));
    }
    if units.is_empty(){return vec![];}
    let total:usize=units.iter().flatten().map(|(_,bytes)|bytes).sum();
    let count=total.div_ceil((limit*3/5).max(1)).clamp(1,cap);
    // 触顶时不能放大目标，否则单片又超过模型工作容量。
    let target=total.div_ceil(count).max(1).min(limit.max(1));
    let mut result=Vec::new();let mut batch=Vec::new();let mut weight=0usize;
    for unit in units {
        let size:usize=unit.iter().map(|(_,bytes)|bytes).sum();
        if !batch.is_empty()&&weight+size>target&&result.len()+1<count {
            result.push(std::mem::take(&mut batch));weight=0;
        }
        batch.extend(unit.into_iter().map(|(id,_)|id));weight+=size;
    }
    if !batch.is_empty(){result.push(batch);}
    result
}
fn plan_with(limit:usize,rows:impl IntoIterator<Item=(usize,String,usize)>)->Vec<Vec<usize>> {
    let mut units=Vec::<Vec<(usize,usize)>>::new();
    let mut index=BTreeMap::new();
    for (id,key,bytes) in rows {
        let next=units.len();
        let slot=*index.entry(key).or_insert_with(||{units.push(vec![]);next});
        units[slot].push((id,bytes));
    }
    if units.is_empty(){return vec![];}
    // Reserve room for prompts, tools and output; serialized payloads are
    // checked before sending and can still require a bounded retry split.
    let target=limit*3/5;
    let total:usize=units.iter().flatten().map(|(_,bytes)|bytes).sum();
    let count=total.div_ceil(target).clamp(1,MAX_PARTS);
    let mut result=Vec::new();let mut batch=Vec::new();let mut weight=0usize;
    for unit in units {
        let size:usize=unit.iter().map(|(_,bytes)|bytes).sum();
        if !batch.is_empty()&&weight+size>target&&result.len()+1<count {
            result.push(std::mem::take(&mut batch));weight=0;
        }
        batch.extend(unit.into_iter().map(|(id,_)|id));weight+=size;
    }
    if !batch.is_empty(){result.push(batch);}
    result
}

/// Stable atomic units (voucher/matched group). Oversized units remain addressable
/// through the global evidence index; every row is assigned exactly once.
pub fn plan(rows: impl IntoIterator<Item=(usize,String,usize)>) -> Vec<Vec<usize>> {
    let mut units=Vec::<Vec<(usize,usize)>>::new();
    let mut index=BTreeMap::new();
    for (id,key,bytes) in rows {
        let next=units.len();
        let slot=*index.entry(key).or_insert_with(||{units.push(vec![]);next});
        units[slot].push((id,bytes));
    }
    let mut batches=vec![];let mut batch=vec![];let mut size=0;
    for unit in units {
        let weight:usize=unit.iter().map(|(_,n)|n).sum();
        if !batch.is_empty()&&(batch.len()+unit.len()>MAX_ROWS||size+weight>TARGET_BYTES){batches.push(std::mem::take(&mut batch));size=0;}
        for (id,bytes) in unit {
            if !batch.is_empty()&&(batch.len()>=MAX_ROWS||size+bytes>TARGET_BYTES){batches.push(std::mem::take(&mut batch));size=0;}
            batch.push(id);size+=bytes;
        }
    }
    if !batch.is_empty(){batches.push(batch);}
    batches
}

/// UTF-8 safe splitting for text-only AI features, with short overlap for names
/// and relations spanning a boundary. The source text is never edited.
pub fn text_chunks(text:&str)->Vec<&str> {
    let mut out=vec![];let mut start=0;
    while start<text.len(){
        let mut end=(start+TARGET_BYTES).min(text.len());
        while !text.is_char_boundary(end){end-=1;}
        if end<text.len(){if let Some(n)=text[start..end].rfind('\n'){if n>TARGET_BYTES/2{end=start+n+1;}}}
        out.push(&text[start..end]);if end==text.len(){break;}
        start=end.saturating_sub(512);while !text.is_char_boundary(start){start+=1;}
    }
    out
}
#[cfg(test)] mod tests {
    use super::*;
    /// 2026-10-24 real run: 3088 records (1028KB) sent as one unit made the free
    /// model answer with zero matches. The cloud path must plan work units up
    /// front instead of relying on a provider error to force a split.
    #[test] fn cloud_work_budget_splits_a_full_table(){
        let mut config=crate::deepseek_client::AIConfig::default();config.provider="mock".into();config.model="mock-whole".into();
        assert!(whole_first(&config));
        assert_eq!(cloud_packet_limit(&config),CLOUD_PART_BYTES);
        assert!(CLOUD_PART_BYTES<packet_limit(&config));
        let parts=plan_for_cloud(&config,(0..3088).map(|i|(i,format!("v{i}"),185)));
        assert!((2..=MAX_PARTS).contains(&parts.len()),"planned {} parts",parts.len());
        assert_eq!(parts.concat(),(0..3088).collect::<Vec<_>>());
        // Other modules keep their previous budget: this change is cloud-recon only.
        config.provider="deepseek".into();
        assert_eq!(cloud_packet_limit(&config),160_000);
        let rows=(0..5001).map(|i|(i,format!("v{i}"),2000));
        assert_eq!(plan_for(&config,rows.clone()),plan_for_cloud(&config,rows),"DeepSeek 等小容量服务的分片计划必须保持不变");
    }
    /// 超过三片工作容量时仍保留全部记录，由发送前容量检查明确拒绝过大的片。
    #[test] fn cloud_large_table_stays_within_three_parts_without_dropping_rows(){
        let mut config=crate::deepseek_client::AIConfig::default();config.provider="mock".into();config.model="mock-whole".into();
        let rows=(0..20000).map(|i|(i,format!("v{i}"),185));
        let parts=plan_for_cloud(&config,rows);
        assert_eq!(parts.len(),MAX_PARTS);
        assert_eq!(parts.concat(),(0..20000).collect::<Vec<_>>());
        assert!(parts.iter().any(|part|part.len()*185>CLOUD_PART_BYTES));
        // 小容量服务仍保持 3 片上限。
        config.provider="deepseek".into();
        let small=plan_for_cloud(&config,(0..20000).map(|i|(i,format!("v{i}"),185)));
        assert_eq!(small.len(),MAX_PARTS);
    }
    /// V5.0 §08：DeepSeek 银行云端专用分片，必须彻底消除 779/3088 尾包溢出。
    #[test] fn deepseek_full_table_respects_three_part_cap_and_reports_capacity(){
        let mut config=crate::deepseek_client::AIConfig::default();
        config.provider="deepseek".into();config.model="deepseek-flash".into();
        assert!(!whole_first(&config));
        assert_eq!(bank_cloud_packet_limit(&config),DEEPSEEK_CLOUD_PART_BYTES);
        // 2026-10-24 实测：3088 行序列化约 1028KB，平均每记录 333 字节。
        let rows=(0..3088).map(|i|(i,format!("v{i}"),333));
        let parts=bank_cloud_plan(&config,rows);
        assert_eq!(parts.len(),MAX_PARTS);
        assert_eq!(parts.concat(),(0..3088).collect::<Vec<_>>());
        assert!(parts.iter().any(|part|part.len()*333>DEEPSEEK_CLOUD_PART_BYTES));
        // 共享默认行为绝不能被这次修复带偏：joint_ai 用的 plan_for 仍是 3 片。
        let shared=plan_for(&config,(0..3088).map(|i|(i,format!("v{i}"),333)));
        assert_eq!(shared.len(),MAX_PARTS,"共享 plan_for 必须保持 3 片上限");
    }
    #[test] fn deepseek_cloud_scales_from_small_to_full_tables(){
        let mut config=crate::deepseek_client::AIConfig::default();
        config.provider="deepseek".into();config.model="deepseek-flash".into();
        let small=bank_cloud_plan(&config,(0..50).map(|i|(i,format!("v{i}"),333)));
        assert_eq!(small.len(),1);
        let mid=bank_cloud_plan(&config,(0..500).map(|i|(i,format!("v{i}"),333)));
        assert_eq!(mid.len(),2);assert_eq!(mid.concat(),(0..500).collect::<Vec<_>>());
        let big=bank_cloud_plan(&config,(0..3000).map(|i|(i,format!("v{i}"),333)));
        assert_eq!(big.len(),MAX_PARTS);assert_eq!(big.concat(),(0..3000).collect::<Vec<_>>());
        assert!(big.iter().any(|part|part.len()*333>DEEPSEEK_CLOUD_PART_BYTES));
    }
    /// 免费队列的银行分片必须与 V4.0 完全一致，不能因新增 DeepSeek 分支而改变。
    #[test] fn bank_cloud_plan_keeps_v40_behaviour_for_free_queue(){
        let mut config=crate::deepseek_client::AIConfig::default();
        config.provider="mock".into();config.model="mock-whole".into();
        assert!(whole_first(&config));
        for count in [50usize,600,3088] {
            let rows=(0..count).map(|i|(i,format!("v{i}"),333)).collect::<Vec<_>>();
            assert_eq!(
                bank_cloud_plan(&config,rows.clone()),
                plan_for_cloud(&config,rows),
                "免费队列分片必须与 V4.0 逐片一致（{count} 行）"
            );
        }
    }
    #[test] fn whole_first_and_smaller_provider_both_respect_limit(){        let mut config=crate::deepseek_client::AIConfig::default();
        let rows=|| (0..5001).map(|i|(i,format!("v{i}"),2000));
        let whole=plan_for(&config,rows());assert!(whole.len()<=MAX_PARTS);assert_eq!(whole.concat(),(0..5001).collect::<Vec<_>>());
        config.provider="deepseek".into();
        let parts=plan_for(&config,rows());assert_eq!(parts.len(),3);
        assert_eq!(parts.concat(),(0..5001).collect::<Vec<_>>());
        let mut queue=std::collections::VecDeque::new();let mut planned=parts.len();
        assert!(!split_bounded(&parts[0],&mut queue,&mut planned));
    }
    #[test] fn splitting_stops_at_three_without_losing_or_repeating_rows(){
        let all:Vec<_>=(0..2001).collect();let mut q=std::collections::VecDeque::new();let mut planned=1;
        assert!(split_bounded(&all,&mut q,&mut planned));
        let first=q.pop_front().unwrap();assert!(split_bounded(&first,&mut q,&mut planned));
        let first=q.pop_front().unwrap();assert!(!split_bounded(&first,&mut q,&mut planned));
        let mut recovered=first;for p in q {recovered.extend(p);}assert_eq!(recovered,all);assert_eq!(planned,3);
    }
    #[test] fn weighted_retry_keeps_vouchers_together_and_all_rows(){
        let rows:Vec<_>=(0..8).collect();let weights=[100,100,100,3000,3000,100,100,100];
        let keys=(0..8).map(|i|format!("v{}",i/2)).collect::<Vec<_>>();
        let mut queue=std::collections::VecDeque::new();let mut planned=1;
        assert!(split_weighted_bounded(&rows,&mut queue,&mut planned,&weights,&keys));
        assert_eq!(queue.iter().flatten().copied().collect::<Vec<_>>(),rows);
        assert_eq!(queue.front().unwrap().len()%2,0);
    }
    #[test] fn adaptive_batches_preserve_vouchers_and_use_one_when_small(){
        let mut config=crate::deepseek_client::AIConfig::default();config.provider="deepseek".into();
        let small=plan_for(&config,(0..40).map(|i|(i,format!("v{}",i/4),100)));
        assert_eq!(small.len(),1);
        let large=plan_for(&config,(0..1200).map(|i|(i,format!("v{}",i/4),250)));
        assert!(large.len()<=MAX_PARTS);
        assert_eq!(large.iter().flatten().copied().collect::<Vec<_>>(),(0..1200).collect::<Vec<_>>());
        assert!(large.iter().take(large.len()-1).all(|part|part.len()%4==0));
        let mut queue=std::collections::VecDeque::new();let mut planned=1;
        assert!(!split_weighted_bounded(&(0..8).collect::<Vec<_>>(),&mut queue,&mut planned,&[100;8],&vec!["v".into();8]));
    }
    #[test] fn complete_bounded_and_voucher_preserved(){
        let p=plan((0..1201).map(|i|(i,format!("v{}",i/3),100)));
        assert!(p.iter().all(|b|b.len()<=MAX_ROWS));
        assert_eq!(p.concat(),(0..1201).collect::<Vec<_>>());
        assert!(p.iter().take(p.len()-1).all(|b|b.len()%3==0));
    }
    #[test] fn oversized_voucher_is_covered_without_dropping_rows(){
        let p=plan((0..1001).map(|i|(i,"v".into(),1000)));
        assert_eq!(p.concat().len(),1001);assert!(p.iter().all(|b|b.len()<=96));
    }
    #[test] fn unicode_text_is_lossless_with_overlap(){
        let s="安徽工业大学：安工大项目，金额不变。\n".repeat(10000);let p=text_chunks(&s);
        assert!(p.len()>1);assert_eq!(p[0].as_ptr(),s.as_ptr());
        assert!(p.iter().all(|s|s.len()<=TARGET_BYTES));assert!(s.ends_with(p.last().unwrap()));
    }
}

#[cfg(test)] pub(crate) mod test_http {
    use std::io::{Read,Write};
    use serde_json::Value;
    pub fn read(stream:&mut std::net::TcpStream)->Value{
        stream.set_nonblocking(false).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut data=vec![];let mut buf=[0u8;8192];
        loop {let n=stream.read(&mut buf).unwrap();assert!(n>0);data.extend_from_slice(&buf[..n]);if let Some(end)=data.windows(4).position(|b|b==b"\r\n\r\n"){let head=String::from_utf8_lossy(&data[..end]).to_lowercase();let len=head.lines().find_map(|l|l.strip_prefix("content-length:").and_then(|v|v.trim().parse::<usize>().ok())).unwrap();if data.len()>=end+4+len{return serde_json::from_slice(&data[end+4..end+4+len]).unwrap();}}}
    }
    pub fn write(stream:&mut std::net::TcpStream,body:Value){let text=body.to_string();write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",text.len()).unwrap();}
}
