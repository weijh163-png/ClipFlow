//! Cloud-only work planning. Local reconciliation never calls this module.
use std::collections::BTreeMap;
pub const MAX_ROWS: usize = 500;
pub const TARGET_BYTES: usize = 96_000;
pub const MAX_CONTEXT_BYTES: usize = 360_000;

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
