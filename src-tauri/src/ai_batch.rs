//! Cloud-only work planning. Local reconciliation never calls this module.
use std::collections::BTreeMap;
pub const MAX_ROWS: usize = 500;
pub const TARGET_BYTES: usize = 96_000;
pub const MAX_CONTEXT_BYTES: usize = 360_000;
pub const MAX_PARTS: usize = 3;
/// A job-wide bound is stricter than a per-file bound: no input file can occur
/// in more than three work units. Completed parts still consume the budget.
pub fn split_bounded(indices:&[usize], queue:&mut std::collections::VecDeque<Vec<usize>>, planned:&mut usize)->bool {
    if indices.len()<2 || *planned>=MAX_PARTS {return false;}
    let mid=indices.len()/2;
    queue.push_front(indices[mid..].to_vec());queue.push_front(indices[..mid].to_vec());
    *planned+=1;true
}
pub fn split_weighted_bounded(indices:&[usize],queue:&mut std::collections::VecDeque<Vec<usize>>,planned:&mut usize,weights:&[usize],keys:&[String])->bool{
    if indices.len()<2 || *planned>=MAX_PARTS{return false;}
    let total:usize=indices.iter().map(|i|weights[*i]).sum();
    let mut sum=0usize;let mut best=None;
    for cut in 1..indices.len(){
        sum+=weights[indices[cut-1]];
        if keys[indices[cut-1]]!=keys[indices[cut]] {
            let gap=(sum as i64*2-total as i64).unsigned_abs();
            if best.is_none_or(|(_,old)|gap<old){best=Some((cut,gap));}
        }
    }
    let cut=best.map_or(indices.len()/2,|(i,_)|i);
    queue.push_front(indices[cut..].to_vec());queue.push_front(indices[..cut].to_vec());*planned+=1;true
}
pub fn whole_first(config:&crate::deepseek_client::AIConfig)->bool {
    #[cfg(test)] if config.provider=="mock" {return config.model=="mock-whole";}
    config.provider=="openrouter"
}
pub fn packet_limit(config:&crate::deepseek_client::AIConfig)->usize {if whole_first(config){3_000_000}else{160_000}}
pub fn context_limit(config:&crate::deepseek_client::AIConfig)->usize {if whole_first(config){3_500_000}else{MAX_CONTEXT_BYTES}}
pub fn plan_for(config:&crate::deepseek_client::AIConfig,rows:impl IntoIterator<Item=(usize,String,usize)>)->Vec<Vec<usize>> {
    if whole_first(config){let all:Vec<_>=rows.into_iter().map(|(id,_,_)|id).collect();if all.is_empty(){vec![]}else{vec![all]}}else{
        let mut p=plan(rows);
        if p.len()>MAX_PARTS {let all=p.concat();let size=all.len().div_ceil(MAX_PARTS);p=all.chunks(size).map(|v|v.to_vec()).collect();}
        p
    }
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
    #[test] fn whole_first_and_smaller_provider_both_respect_limit(){
        let mut config=crate::deepseek_client::AIConfig::default();
        let rows=|| (0..5001).map(|i|(i,format!("v{i}"),2000));
        let whole=plan_for(&config,rows());assert_eq!(whole.len(),1);assert_eq!(whole[0].len(),5001);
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
