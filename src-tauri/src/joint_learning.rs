//! Relations learned only from a person's confirmed, exact-amount group.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub scope: String,
    pub dimension: String,
    pub kind: String,
    pub full_name: String,
    pub alias: String,
    pub context_party: String,
    pub evidence_count: usize,
    pub conflict_count: usize,
    pub enabled: bool,
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}
fn scope(s: &Review) -> String {
    s.files.iter().find_map(|f| (!f.company.trim().is_empty()).then(|| norm(&f.company))).unwrap_or_default()
}
fn allowed_alias(s: &str) -> bool {
    (2..=24).contains(&s.chars().count()) && !["收款", "付款", "支付", "项目", "大学", "公司", "收入", "发票"].contains(&s)
}
fn key(rule: &Rule) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(&(&rule.scope,&rule.dimension,&rule.kind,&rule.full_name,&rule.alias,&rule.context_party)).unwrap()))
}
fn make(scope: &str, dimension: &str, kind: &str, full: String, alias: String, context: String) -> Option<Rule> {
    if full.chars().count()<4 || full==alias || !allowed_alias(&alias) {return None;}
    let mut r=Rule{id:String::new(),scope:scope.into(),dimension:dimension.into(),kind:kind.into(),full_name:full,alias,context_party:context,evidence_count:0,conflict_count:0,enabled:false};
    r.id=key(&r);Some(r)
}
fn subsequence(short: &str, long: &str) -> bool {
    let mut chars=long.chars();short.chars().all(|c|chars.by_ref().any(|x|x==c))
}
fn summary_alias(full: &str, text: &str) -> Option<String> {
    let first=full.chars().next()?;let last=full.strip_suffix("大学").map(|_|'大').or_else(||full.chars().last())?;
    let chars:Vec<char>=norm(text).chars().collect();
    (3..=8.min(chars.len())).rev().find_map(|n|chars.windows(n).map(|w|w.iter().collect::<String>()).find(|v|v.starts_with(first)&&v.ends_with(last)&&v!=full&&subsequence(v,full)&&allowed_alias(v)))
}
fn common_project(full: &str, text: &str) -> Option<String> {
    let chars:Vec<char>=full.chars().collect();
    (3..=chars.len().min(16)).rev().find_map(|n|chars.windows(n).map(|w|w.iter().collect::<String>()).find(|v|v!=full&&text.contains(v)&&allowed_alias(v)))
}
fn derive(s: &Review, g: &Group) -> Vec<Rule> {
    if g.status!="confirmed" || !matches!(g.origin.as_str(),"manual"|"ai") || check(s,g).is_err() {return vec![];}
    let company=scope(s);if company.is_empty(){return vec![];}
    let books:Vec<_>=g.ledger_ids.iter().filter_map(|id|s.entries.iter().find(|e|e.id==*id)).collect();
    let invoices:Vec<_>=g.invoice_ids.iter().filter_map(|id|s.entries.iter().find(|e|e.id==*id)).collect();
    let mut out=BTreeMap::new();
    for b in &books {for i in &invoices {
        let bp=norm(&b.party);let ip=norm(&i.party);
        for (long,short) in [(&bp,&ip),(&ip,&bp)] {
            if short.chars().count()>=2 && long.chars().count()>short.chars().count() && subsequence(short,long) {
                if let Some(r)=make(&company,&g.dimension,"party_alias",long.clone(),short.clone(),String::new()){out.insert(r.id.clone(),r);}
            }
            if let Some(alias)=summary_alias(long,&format!("{} {}",b.summary,i.summary)) {
                if let Some(r)=make(&company,&g.dimension,"party_alias",long.clone(),alias,String::new()){out.insert(r.id.clone(),r);}
            }
        }
        let project=norm(&b.project);
        if !bp.is_empty() && !project.is_empty() {
            if let Some(alias)=common_project(&project,&format!("{} {}",i.project,i.summary)) {
                if let Some(r)=make(&company,&g.dimension,"project",project,alias,bp){out.insert(r.id.clone(),r);}
            }
        }
    }}
    out.into_values().collect()
}
fn evidence(s: &Review, g: &Group) -> String {
    let mut rows=g.invoice_ids.iter().chain(&g.ledger_ids).filter_map(|id|s.entries.iter().find(|e|e.id==*id)).map(|e|{
        let hash=s.files.iter().find(|f|f.name==e.file).map_or("",|f|f.hash.as_str());
        format!("{hash}:{}:{}:{}",e.sheet,e.row,e.side)
    }).collect::<Vec<_>>();rows.sort();rows.join("|")
}
pub fn replay(c: &Connection) -> Result<Vec<Rule>, String> {
    let mut stmt=c.prepare("SELECT body FROM sessions").map_err(|e|e.to_string())?;
    let sessions=stmt.query_map([],|r|r.get::<_,String>(0)).map_err(|e|e.to_string())?
        .map(|r|serde_json::from_str::<Review>(&r.map_err(|e|e.to_string())?).map_err(|e|e.to_string())).collect::<Result<Vec<_>,_>>()?;
    let mut all:BTreeMap<String,(Rule,BTreeSet<String>)>=BTreeMap::new();
    for s in &sessions {for g in &s.groups {for rule in derive(s,g) {
        all.entry(rule.id.clone()).or_insert_with(||(rule,BTreeSet::new())).1.insert(evidence(s,g));
    }}}
    let mut rules=all.into_values().map(|(mut r,proof)|{r.evidence_count=proof.len();r}).collect::<Vec<_>>();
    for i in 0..rules.len(){
        let conflicts=rules.iter().enumerate().filter(|(j,r)|*j!=i&&r.scope==rules[i].scope&&r.dimension==rules[i].dimension&&r.kind==rules[i].kind&&r.alias==rules[i].alias&&r.context_party==rules[i].context_party&&r.full_name!=rules[i].full_name).count();
        rules[i].conflict_count=conflicts;
        rules[i].enabled=conflicts==0 && rules[i].evidence_count>0;
    }
    c.execute("DELETE FROM learned_rules",[]).map_err(|e|e.to_string())?;
    for r in &rules {c.execute("INSERT INTO learned_rules(id,body) VALUES(?1,?2)",params![r.id,serde_json::to_string(r).map_err(|e|e.to_string())?]).map_err(|e|e.to_string())?;}
    Ok(rules)
}
pub fn active_rules(c: &Connection, s: &Review) -> Result<Vec<Rule>, String> {
    let company=scope(s);if company.is_empty(){return Ok(vec![]);}
    let mut stmt=c.prepare("SELECT body FROM learned_rules").map_err(|e|e.to_string())?;
    let result=stmt.query_map([],|r|r.get::<_,String>(0)).map_err(|e|e.to_string())?
        .map(|r|serde_json::from_str::<Rule>(&r.map_err(|e|e.to_string())?).map_err(|e|e.to_string()))
        .filter_map(|r|match r {Ok(rule) if rule.enabled&&rule.scope==company=>Some(Ok(rule)),Ok(_)=>None,Err(e)=>Some(Err(e))}).collect();
    result
}
pub fn evidence_score(s: &Review, invoice: &Entry, ledger: &Entry, dimension: &str) -> i32 {
    let party_a=norm(&invoice.party);let party_b=norm(&ledger.party);
    let invoice_text=norm(&format!("{} {} {}",invoice.party,invoice.project,invoice.summary));
    let ledger_text=norm(&format!("{} {} {}",ledger.party,ledger.project,ledger.summary));
    s.learned_rules.iter().filter(|r|r.enabled&&r.dimension==dimension).map(|r|match r.kind.as_str(){
        "party_alias" if (party_a==r.full_name && ledger_text.contains(&r.alias)) || (party_b==r.full_name && invoice_text.contains(&r.alias)) => 8,
        "project" if party_b==r.context_party && norm(&ledger.project)==r.full_name && invoice_text.contains(&r.alias) => 10,
        _=>0,
    }).max().unwrap_or(0)
}

#[cfg(test)] mod tests {
    use super::*;
    use super::super::tests::{e,session};
    fn db() -> Connection {let c=Connection::open_in_memory().unwrap();c.execute_batch("CREATE TABLE sessions(id TEXT PRIMARY KEY,created TEXT NOT NULL,body TEXT NOT NULL);CREATE TABLE learned_rules(id TEXT PRIMARY KEY,body TEXT NOT NULL)").unwrap();c}
    fn record(c:&Connection,s:&Review){save(c,s).unwrap();}
    #[test] fn confirmed_abbreviation_is_used_locally_and_undo_removes_it(){
        let mut i=e("invoice","invoice",10000,0);i.party="安徽工业大学".into();
        let mut b=e("book","income",10000,0);b.summary="收到安工大项目款".into();
        let mut s=session(vec![i,b]);s.id="one".into();s.files.push(FileInfo{name:"source".into(),side:"income".into(),hash:"hash1".into(),company:"本企业".into(),period:"2026-09".into(),account:String::new(),count:2,excluded:0,cents:10000,tax:0});
        s.groups.push(Group{id:"manual1".into(),dimension:"income".into(),invoice_ids:vec!["invoice".into()],ledger_ids:vec!["book".into()],reason:"人工确认对应的项目".into(),status:"confirmed".into(),origin:"manual".into()});
        let c=db();record(&c,&s);replay(&c).unwrap();let rules=active_rules(&c,&s).unwrap();
        assert!(rules.iter().any(|r|r.kind=="party_alias"&&r.alias=="安工大"));s.learned_rules=rules;
        assert!(evidence_score(&s,&s.entries[0],&s.entries[1],"income")>0);
        s.groups[0].status="suggested".into();record(&c,&s);replay(&c).unwrap();
        assert!(active_rules(&c,&s).unwrap().is_empty());
    }
    #[test] fn project_rule_keeps_travel_agency_context(){
        let mut i=e("invoice","invoice",10000,0);i.summary="北理工活动发票".into();i.party="北京理工大学".into();
        let mut b=e("book","income",10000,0);b.party="某旅行社".into();b.project="北理工长三角项目".into();
        let mut s=session(vec![i,b]);s.id="two".into();s.files.push(FileInfo{name:"source".into(),side:"income".into(),hash:"hash2".into(),company:"本企业".into(),period:"2026-09".into(),account:String::new(),count:2,excluded:0,cents:10000,tax:0});
        s.groups.push(Group{id:"manual2".into(),dimension:"income".into(),invoice_ids:vec!["invoice".into()],ledger_ids:vec!["book".into()],reason:"人工确认项目发票".into(),status:"confirmed".into(),origin:"manual".into()});
        let c=db();record(&c,&s);replay(&c).unwrap();s.learned_rules=active_rules(&c,&s).unwrap();
        assert!(s.learned_rules.iter().any(|r|r.kind=="project"&&r.alias=="北理工"&&r.context_party=="某旅行社"));
        assert_eq!(evidence_score(&s,&s.entries[0],&s.entries[1],"income"),10);
        s.entries[1].party="另一客商".into();assert_eq!(evidence_score(&s,&s.entries[0],&s.entries[1],"income"),0);
    }
}
