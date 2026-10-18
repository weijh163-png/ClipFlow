//! AI proposes column positions; every amount, direction and source row is
//! reconstructed and checked locally from the original workbook.
use crate::reconciliation::source_workbook::{self, SheetSnapshot, WorkbookSnapshot};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

const SIDES: [&str; 5] = ["bank", "bank_book", "invoice", "income", "tax"];
const MAX_AI_SAMPLE_ROUNDS: usize = 3;

/// An adapter only rescues an unrecognized layout. It must never override a
/// parser that recognized the file and then rejected an integrity conflict.
pub fn recognition_error(error:&str)->bool {
    ["未发现可识别的工作表","未找到同时包含日期和金额结构的银行表头",
     "未找到借方/贷方列","未能识别日期列","必须分别识别借方和贷方金额列",
     "未识别到发票有效明细","未识别到收入有效明细","未识别到销项税额有效明细",
     "缺少列"].iter().any(|text|error.contains(text))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mapping {
    pub side: String,
    pub file_hash: String,
    pub sheet: String,
    /// Absolute, one-based Excel row.
    pub header_row: usize,
    /// Absolute, one-based Excel column. Optional columns may be absent.
    pub columns: BTreeMap<String, usize>,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Sample {
    pub row: usize,
    pub date: String,
    pub voucher: String,
    pub summary: String,
    pub amount_cents: i64,
    pub direction: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Preview {
    pub mapping: Mapping,
    pub mapped_headers: BTreeMap<String, String>,
    pub count: usize,
    pub excluded: usize,
    pub amount_cents: i64,
    pub secondary_cents: i64,
    pub direction_basis: String,
    pub samples: Vec<Sample>,
    pub warnings: Vec<String>,
    /// 0 is a local-only preview; 1..=3 identifies the accepted AI sample.
    pub sample_round: usize,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub sheet: String,
    pub row: usize,
    pub cells: Vec<String>,
    pub headers: Vec<String>,
    pub column_start: usize,
    pub date: String,
    pub voucher: String,
    pub summary: String,
    pub party: String,
    pub seller: String,
    pub status: String,
    pub cents: i64,
    pub tax: i64,
    pub gross: i64,
    pub debit: i64,
    pub credit: i64,
    pub direction: String,
    pub direction_basis: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SavedTemplate { signature: String, mapping: Mapping }

fn session() -> &'static Mutex<HashMap<String, Mapping>> {
    static S: OnceLock<Mutex<HashMap<String, Mapping>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}
fn templates_lock() -> &'static Mutex<()> {
    static L: OnceLock<Mutex<()>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(()))
}
fn key(side: &str, hash: &str) -> String { format!("{side}:{hash}") }
fn templates_path() -> std::path::PathBuf {
    crate::ai_db::app_data_dir().join("config").join("ai_format_templates.json")
}
fn templates() -> Result<Vec<SavedTemplate>, String> {
    let path = templates_path();
    if !path.exists() { return Ok(vec![]); }
    let data = std::fs::read(path).map_err(|e| format!("读取格式模板失败：{e}"))?;
    serde_json::from_slice(&data).map_err(|e| format!("格式模板损坏：{e}"))
}
fn sheet<'a>(w: &'a WorkbookSnapshot, m: &Mapping) -> Result<&'a SheetSnapshot, String> {
    w.sheets.iter().find(|s| s.name == m.sheet).ok_or("AI 映射的工作表不存在".into())
}
fn header<'a>(s: &'a SheetSnapshot, m: &Mapping) -> Result<&'a Vec<String>, String> {
    let index = m.header_row.checked_sub(s.row_start).ok_or("表头行超出工作表范围")?;
    s.rows.get(index).ok_or("表头行超出工作表范围".into())
}
fn signature(s: &SheetSnapshot, h: &[String], side: &str) -> String {
    let canonical = format!("{}|{}|{}|{}", side, s.name, s.column_start, h.iter().map(|x|x.trim().to_lowercase()).collect::<Vec<_>>().join("\u{1f}"));
    format!("{:x}", Sha256::digest(canonical.as_bytes()))
}
fn cell(s: &SheetSnapshot, row: &[String], column: usize) -> String {
    column.checked_sub(s.column_start).and_then(|i|row.get(i)).cloned().unwrap_or_default().trim().to_string()
}
fn column(m: &Mapping, name: &str) -> Result<usize, String> {
    m.columns.get(name).copied().filter(|c| *c > 0).ok_or_else(||format!("缺少 {name} 列映射"))
}
fn value(s: &SheetSnapshot, row: &[String], m: &Mapping, name: &str) -> String {
    m.columns.get(name).map(|&c|cell(s,row,c)).unwrap_or_default()
}
fn compact_header(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && !matches!(c, '：' | ':' | '(' | ')' | '（' | '）')).collect::<String>().to_lowercase()
}
fn bank_control_columns(s: &SheetSnapshot, m: &Mapping) -> Result<(Option<usize>, Option<usize>), String> {
    let h = header(s, m)?;
    let mut account = None;
    let mut currency = None;
    for (i, raw) in h.iter().enumerate() {
        let name = compact_header(raw);
        if ["记账币种", "币种", "币别", "货币", "交易货币", "currency"].contains(&name.as_str()) || name.starts_with("记账币种") {
            currency = Some(s.column_start + i);
        }
        if ["账号", "帐号", "账户", "本方账号", "本方帐号", "交易账号", "交易帐号", "账户号码", "账户号", "本方账户", "本方账户号码"].contains(&name.as_str())
            || ["本方账号", "本方帐号", "本方账户", "交易账号", "交易帐号"].iter().any(|prefix|name.starts_with(prefix)) {
            account = Some(s.column_start + i);
        }
    }
    Ok((account, currency))
}
fn cents(input: &str) -> Result<i64, String> {
    let v: String = input.chars().filter(|c| !c.is_whitespace() && !matches!(c,','|'，'|'¥'|'￥')).collect();
    if v.is_empty() || v == "-" { return Ok(0); }
    let v = if v.starts_with('(') && v.ends_with(')') { format!("-{}",&v[1..v.len()-1]) } else {v};
    let neg = v.starts_with('-');
    let body = v.strip_prefix('-').or_else(||v.strip_prefix('+')).unwrap_or(&v);
    let parts:Vec<_> = body.split('.').collect();
    if parts.len()>2 || parts[0].is_empty() || !parts[0].bytes().all(|b|b.is_ascii_digit()) {return Err(format!("金额格式无效：{input}"));}
    let frac=parts.get(1).copied().unwrap_or("");
    if !frac.bytes().all(|b|b.is_ascii_digit()) || frac.len()>2 && frac[2..].bytes().any(|b|b!=b'0') {return Err(format!("金额不是精确分值：{input}"));}
    let mut result=parts[0].parse::<i64>().ok().and_then(|n|n.checked_mul(100)).ok_or("金额溢出")?;
    result=result.checked_add(format!("{frac}00")[..2].parse::<i64>().unwrap()).ok_or("金额溢出")?;
    if result>1_000_000_000_000 {return Err("单笔金额超过上限".into());}
    Ok(if neg {-result}else{result})
}
fn direction_flag(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_lowercase().as_str() {
        "贷"|"贷方"|"收入"|"收"|"入"|"存入"|"credit"|"cr"|"in"|"deposit" => Ok("in"),
        "借"|"借方"|"支出"|"付"|"出"|"支取"|"debit"|"dr"|"out"|"withdrawal" => Ok("out"),
        _ => Err(format!("收支标志无法判定：{raw}")),
    }
}
fn basis(m: &Mapping) -> &'static str {
    match m.side.as_str() {
        "bank_book" => "账套银行科目原始借方=收入、贷方=支出",
        "income"|"tax" => "账套原始贷方－借方；摘要不改变方向",
        "invoice" => "发票原始金额、税额、价税合计正负号",
        _ if m.columns.contains_key("bank_income") => "银行原始收入/支出分列",
        _ if m.columns.contains_key("direction") => "银行原始收支标志列",
        _ => "银行原始交易金额正负号（正收入、负支出）",
    }
}
fn validate_columns(s:&SheetSnapshot,m:&Mapping)->Result<(),String>{
    if !SIDES.contains(&m.side.as_str()){return Err("未知导入入口".into());}
    let h=header(s,m)?;
    let required:&[&str]=match m.side.as_str(){
        "bank"=> &["date"],
        "bank_book"|"income"|"tax"=> &["date","voucher","summary","debit","credit"],
        "invoice"=> &["date","invoice_no","amount","tax","gross","buyer"],
        _=>unreachable!(),
    };
    for name in required {column(m,name)?;}
    if m.side=="bank" {
        let split=m.columns.contains_key("bank_income")&&m.columns.contains_key("bank_expense");
        let flagged=m.columns.contains_key("amount")&&m.columns.contains_key("direction");
        let signed=m.columns.contains_key("amount")&&!m.columns.contains_key("direction");
        if !split&&!flagged&&!signed {return Err("银行必须映射收支分列，或金额与收支标志，或带正负号金额".into());}
        if m.columns.contains_key("bank_income") != m.columns.contains_key("bank_expense") {return Err("收入和支出必须分别映射".into());}
        if signed {
            let amount_header=cell(s,h,column(m,"amount")?);
            if !["正收入","负支出","正收负付","正收负支","收入为正","支出为负","creditpositive"].iter().any(|x|amount_header.replace(' ',"").to_lowercase().contains(x)) {
                return Err("单列银行金额缺少明确的正收负支表头，不能仅凭 AI 或摘要猜测方向".into());
            }
        }
    }
    let mut seen=HashSet::new();
    for (name,&c) in &m.columns {
        let i=c.checked_sub(s.column_start).filter(|&i|i<h.len()).ok_or_else(||format!("{name} 列超出原表范围"))?;
        if h[i].trim().is_empty(){return Err(format!("{name} 对应的表头为空，无法保存可靠格式"));}
        if !seen.insert(c){return Err(format!("同一原始列重复映射，涉及 {name}"));}
    }
    for (field,opposite) in [("debit",["贷","credit","收入"]),("credit",["借","debit","支出"]),
        ("bank_income",["支出","debit","借"]),("bank_expense",["收入","credit","贷"])] {
        if let Some(&col)=m.columns.get(field){
            let name=cell(s,h,col).to_lowercase();
            if opposite.iter().any(|word|name.contains(word)){
                return Err(format!("{field} 被映射到含相反方向含义的原列「{}」，已停止导入",cell(s,h,col)));
            }
        }
    }
    Ok(())
}

pub fn parse(w:&WorkbookSnapshot,m:&Mapping)->Result<(Vec<Row>,Preview),String>{
    if w.sha256!=m.file_hash{return Err("文件已变更，请重新识别格式".into());}
    let s=sheet(w,m)?;validate_columns(s,m)?;
    for other in w.sheets.iter().filter(|other|other.name!=m.sheet){
        let detail_rows=other.rows.iter().filter(|row|{
            let date=row.iter().position(|v|{
                let text=v.trim();
                (text.contains('-')||text.contains('/')||text.contains('年'))&&crate::reconciliation::normalized_date(text).is_some()
            });
            date.is_some_and(|date_col|row.iter().enumerate().any(|(col,v)|col!=date_col&&v.contains('.')&&cents(v).is_ok_and(|n|n!=0)))
        }).take(2).count();
        if detail_rows>=2{return Err(format!("工作簿另有疑似明细工作表「{}」，为防漏行请单独导出目标工作表",other.name));}
    }
    let h=header(s,m)?.clone();
    let (account_column,currency_column)=if m.side=="bank" {bank_control_columns(s,m)?} else {(None,None)};
    let mut accounts=HashSet::new();let mut currencies=HashSet::new();
    let start=m.header_row-s.row_start+1;
    let mut rows=Vec::new();let mut excluded=0usize;let mut totals=BTreeMap::<String,i64>::new();let mut footer=BTreeMap::<String,i64>::new();
    let mut invoice_footer:Option<(Option<usize>,Option<i64>,Option<i64>)>=None;
    let money_fields:&[&str]=match m.side.as_str(){"bank" if m.columns.contains_key("bank_income")=>&["bank_income","bank_expense"],"bank"=>&["amount"],"invoice"=>&["amount","tax","gross"],_=>&["debit","credit"]};
    for (i,r) in s.rows.iter().enumerate().skip(start){
        if r.iter().all(|x|x.trim().is_empty()) || *r==h {continue;}
        let row_no=s.row_start+i;
        let label=r.iter().map(|x|x.trim()).find(|x|!x.is_empty()).unwrap_or("");
        if m.side=="invoice"&&crate::reconciliation::normalized_date(&value(s,r,m,"date")).is_none()&&r.join(" ").contains("开票数量") {
            let text=r.join(" ");
            let extract=|name:&str|->Option<String>{
                regex::Regex::new(&format!(r"{}[：:]\s*([\d.,-]+)",name)).ok()?.captures(&text).map(|c|c[1].to_string())
            };
            let count=extract("开票数量").ok_or("开票数量缺少可校验的数字")?.parse::<usize>().map_err(|_|"开票数量格式无效".to_string())?;
            let amount=extract("合计金额").map(|n|cents(&n)).transpose()?;
            let tax=extract("合计税额").map(|n|cents(&n)).transpose()?;
            invoice_footer=Some((Some(count),amount,tax));
            continue;
        }
        if ["合计","总计","本月合计","本期合计"].iter().any(|x|label.starts_with(x)) {
            for field in money_fields {let v=value(s,r,m,field);if !v.is_empty(){footer.insert((*field).into(),cents(&v).map_err(|e|format!("第{row_no}行合计：{e}"))?);}}
            continue;
        }
        let date_raw=value(s,r,m,"date");
        let date=crate::reconciliation::normalized_date(&date_raw).ok_or_else(||format!("{} 第{row_no}行日期无效或非明细行，未跳过",s.name))?;
        if let Some(col)=account_column {
            let account=cell(s,r,col).chars().filter(|c|!c.is_whitespace()&&*c!='-').collect::<String>();
            if !account.is_empty(){accounts.insert(account);}
            if accounts.len()>1{return Err("银行流水包含多个本方账号，请按账户分别导入".into());}
        }
        if let Some(col)=currency_column {
            let raw=cell(s,r,col).to_uppercase();
            if !raw.is_empty(){
                currencies.insert(if ["人民币","人民币元","RMB","CNY","156"].contains(&raw.as_str()){"CNY".to_string()}else{raw});
            }
            if currencies.len()>1{return Err("银行流水包含多种记账币种，请按币种分别导入".into());}
        }
        let mut out=Row{sheet:s.name.clone(),row:row_no,cells:r.clone(),headers:h.clone(),column_start:s.column_start,date,voucher:value(s,r,m,if m.side=="invoice"{"invoice_no"}else{"voucher"}),summary:value(s,r,m,"summary"),party:value(s,r,m,if m.side=="invoice"{"buyer"}else{"party"}),seller:value(s,r,m,"seller"),status:value(s,r,m,"status"),cents:0,tax:0,gross:0,debit:0,credit:0,direction:String::new(),direction_basis:basis(m).into()};
        match m.side.as_str(){
            "bank"=>{
                if m.columns.contains_key("bank_income") {
                    let income=cents(&value(s,r,m,"bank_income"))?;let expense=cents(&value(s,r,m,"bank_expense"))?;
                    if income<0||expense<0||income>0&&expense>0{return Err(format!("{} 第{row_no}行银行收支列冲突",s.name));}
                    out.cents=income-expense;
                    if m.columns.contains_key("direction")&&!value(s,r,m,"direction").is_empty()&&out.cents!=0 {
                        let dir=direction_flag(&value(s,r,m,"direction"))?;
                        if (out.cents>0)!=(dir=="in"){return Err(format!("{} 第{row_no}行收支标志与金额列冲突",s.name));}
                    }
                    *totals.entry("bank_income".into()).or_default()+=income;*totals.entry("bank_expense".into()).or_default()+=expense;
                } else {
                    let amount=cents(&value(s,r,m,"amount"))?;
                    if m.columns.contains_key("direction") {
                        let dir=direction_flag(&value(s,r,m,"direction"))?;
                        if amount<0&&dir=="in" {return Err(format!("{} 第{row_no}行金额负号与收入标志冲突",s.name));}
                        out.cents=if dir=="in"{amount.abs()}else{-amount.abs()};
                    }else{out.cents=amount;}
                    *totals.entry("amount".into()).or_default()+=amount;
                }
                if out.cents==0 {return Err(format!("{} 第{row_no}行有日期但银行收支发生额均为零，不能静默跳过",s.name));}
                out.direction=if out.cents>0{"in"}else{"out"}.into();
            },
            "bank_book"|"income"|"tax"=>{
                out.debit=cents(&value(s,r,m,"debit"))?;out.credit=cents(&value(s,r,m,"credit"))?;
                if out.debit!=0&&out.credit!=0{return Err(format!("{} 第{row_no}行借贷同时有发生额",s.name));}
                if m.side=="bank_book"&&(out.debit<0||out.credit<0){return Err(format!("{} 第{row_no}行银行科目借贷出现负数，不能推断收支",s.name));}
                *totals.entry("debit".into()).or_default()+=out.debit;*totals.entry("credit".into()).or_default()+=out.credit;
                out.cents=if m.side=="bank_book"{out.debit-out.credit}else{out.credit-out.debit};
                if out.cents==0 {return Err(format!("{} 第{row_no}行有日期但借贷发生额均为零，不能静默跳过",s.name));}
                out.direction=if out.cents>0{"in"}else{"out"}.into();
            },
            "invoice"=>{
                if out.voucher.is_empty()||!out.voucher.chars().all(|c|c.is_ascii_digit()){return Err(format!("{} 第{row_no}行发票号码无效",s.name));}
                out.cents=cents(&value(s,r,m,"amount"))?;out.tax=cents(&value(s,r,m,"tax"))?;out.gross=cents(&value(s,r,m,"gross"))?;
                if out.cents.checked_add(out.tax)!=Some(out.gross){return Err(format!("{} 第{row_no}行金额＋税额不等于价税合计",s.name));}
                *totals.entry("amount".into()).or_default()+=out.cents;*totals.entry("tax".into()).or_default()+=out.tax;*totals.entry("gross".into()).or_default()+=out.gross;
                out.direction=if out.cents<0{"red"}else{"blue"}.into();
                if out.status.contains("作废"){excluded+=1;}
            },
            _=>unreachable!(),
        }
        rows.push(out);
    }
    if rows.is_empty(){return Err("映射后没有有效明细行".into());}
    for (field,expected) in footer {if totals.get(&field).copied()!=Some(expected){return Err(format!("{} 合计列 {field} 与全部明细不一致",s.name));}}
    if let Some((count,amount,tax))=invoice_footer {
        if count.is_some_and(|n|n!=rows.len())||amount.is_some_and(|n|Some(n)!=totals.get("amount").copied())||tax.is_some_and(|n|Some(n)!=totals.get("tax").copied()){
            return Err("发票末尾开票数量或金额税额合计与全部明细不一致".into());
        }
    }
    if m.side=="invoice" {let mut seen=HashSet::new();if rows.iter().any(|r|!seen.insert(r.voucher.clone())){return Err("同发票号出现多行，无法判定商品行还是重复票级合计".into());}}
    let count=rows.len()-excluded;
    let amount_cents=rows.iter().filter(|r|!r.status.contains("作废")).map(|r|r.cents).sum();
    let secondary_cents=rows.iter().filter(|r|!r.status.contains("作废")).map(|r|r.tax).sum();
    let samples=rows.iter().take(5).map(|r|Sample{row:r.row,date:r.date.clone(),voucher:r.voucher.clone(),summary:r.summary.clone(),amount_cents:r.cents,direction:r.direction.clone()}).collect();
    let mut warnings=Vec::new();
    if m.side=="bank"&&(rows.iter().all(|r|r.cents>0)||rows.iter().all(|r|r.cents<0)){
        warnings.push("本文件仅有单一收支方向，请核实列含义".into());
    }
    if matches!(m.side.as_str(),"bank_book"|"income"|"tax"){
        for (field,expected) in [("debit","借"),("credit","贷")] {
            let name=cell(s,&h,m.columns[field]).to_lowercase();
            if !name.contains(expected)&&!name.contains(if field=="debit"{"debit"}else{"credit"}){
                warnings.push(format!("{field} 列名未直接写明{expected}方，请结合原表预览确认"));
            }
        }
    }
    let mapped_headers=m.columns.iter().map(|(name,&c)|(name.clone(),cell(s,&h,c))).collect();
    Ok((rows,Preview{mapping:m.clone(),mapped_headers,count,excluded,amount_cents,secondary_cents,direction_basis:basis(m).into(),samples,warnings,sample_round:0}))
}

pub fn lookup(w:&WorkbookSnapshot,side:&str)->Option<Mapping>{
    if let Some(m)=session().lock().ok()?.get(&key(side,&w.sha256)).cloned(){return Some(m);}
    let saved=templates().ok()?;
    for template in saved.into_iter().filter(|t|t.mapping.side==side){
        if let Some(s)=w.sheets.iter().find(|s|s.name==template.mapping.sheet){
            for (i,h) in s.rows.iter().enumerate().take(80){
                if signature(s,h,side)==template.signature{
                    let mut m=template.mapping.clone();m.file_hash=w.sha256.clone();m.header_row=s.row_start+i;
                    if parse(w,&m).is_ok(){return Some(m);}
                }
            }
        }
    }
    None
}

fn compact_sample(w:&WorkbookSnapshot,round:usize)->Value{
    let sheets=w.sheets.iter().take(4).map(|s|{
        let len=s.rows.len();
        let head=match round {0=>18,1=>50,_=>100};
        let mut indices=(0..len.min(head)).collect::<Vec<_>>();
        if round>=1&&len>head {indices.push(len/2);}
        if round>=2 {for i in len.saturating_sub(12)..len {if !indices.contains(&i){indices.push(i);}}}
        indices.sort_unstable();indices.dedup();
        json!({"sheet":s.name,"row_start":s.row_start,"column_start":s.column_start,"total_rows":len,"rows":indices.into_iter().map(|i|json!({"row":s.row_start+i,"cells":s.rows[i].iter().take(40).enumerate().map(|(j,x)|json!({"column":s.column_start+j,"value":x.chars().take(160).collect::<String>()})).collect::<Vec<_>>()})).collect::<Vec<_>>()})
    }).collect::<Vec<_>>();
    json!({"file":w.filename,"sample_round":round+1,"sheets":sheets})
}

fn parse_ai_mapping(response:&Value,w:&WorkbookSnapshot,side:&str)->Result<Mapping,String>{
    let content=response["choices"][0]["message"]["content"].as_str().ok_or("AI 没有返回格式建议")?;
    let text=content.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    let proposed:Value=serde_json::from_str(text).map_err(|_|"AI 格式建议不是有效 JSON，请重试或手工导出标准格式")?;
    let sheet=proposed["sheet"].as_str().ok_or("AI 未指定工作表")?.to_string();
    let header_row=proposed["header_row"].as_u64().ok_or("AI 未指定表头行")? as usize;
    let cols=proposed["columns"].as_object().ok_or("AI 未提供列映射")?;
    let mut columns=BTreeMap::new();
    for (k,v) in cols {if let Some(n)=v.as_u64(){if n>0&&n<1000{columns.insert(k.clone(),n as usize);}}}
    Ok(Mapping{side:side.into(),file_hash:w.sha256.clone(),sheet,header_row,columns,reason:proposed["reason"].as_str().unwrap_or("").chars().take(300).collect()})
}

fn ensure_unrecognized(file:&str,w:&WorkbookSnapshot,side:&str)->Result<(),String>{
    let error=if matches!(side,"bank"|"bank_book"){
        crate::reconciliation::native_format_error(file,side)
    }else{crate::joint_reconciliation::native_format_error(w,side)};
    match error {
        None=>Err("此文件已可由本地解析器识别，无需 AI 格式适配".into()),
        Some(e) if recognition_error(&e)=>Ok(()),
        Some(e)=>Err(format!("原格式已识别，但数据校验失败，AI 不会绕过此错误：{e}")),
    }
}

#[tauri::command]
pub async fn ai_format_suggest(file:String,side:String,provider:Option<String>)->Result<Preview,String>{
    if !SIDES.contains(&side.as_str()){return Err("未知文件入口".into());}
    let file_for_read=file.clone();
    let w=tauri::async_runtime::spawn_blocking(move||source_workbook::read(&file_for_read)).await.map_err(|e|e.to_string())??;
    ensure_unrecognized(&file,&w,&side)?;
    if w.sheets.len()>4{return Err("工作簿含超过4个工作表，请先选择目标账户或导出单个明细表".into());}
    let config=match provider.as_deref(){
        None=>crate::deepseek_client::load_ai_config(),
        Some("deepseek")=>crate::deepseek_client::load_provider_config("deepseek")?,
        _=>return Err("仅允许选择已配置的 DeepSeek Flash 备用服务".into()),
    };
    suggest_from_workbook(&w,&side,&config).await
}

async fn suggest_from_workbook(w:&WorkbookSnapshot,side:&str,config:&crate::deepseek_client::AIConfig)->Result<Preview,String>{
    if config.api_key.trim().is_empty(){return Err("请先在 AI 设置中配置 API，再识别新格式".into());}
    let fields=match side{
        "bank"=>"date,bank_income,bank_expense 或 date,amount,direction；只有表头明确写正收负支时才允许 date,amount；可选 voucher,summary,party",
        "bank_book"=>"date,voucher,summary,debit,credit；可选 party",
        "invoice"=>"date,invoice_no,amount,tax,gross,buyer；可选 seller,summary,status",
        _=>"date,voucher,summary,debit,credit；可选 party",
    };
    let system=format!("你是 Excel 列结构识别器，只识别表头与原始列。入口={side}。返回单个 JSON 对象，字段 sheet、header_row（Excel绝对行号）、columns（字段名到Excel绝对列号，从1开始）、reason。必须映射：{fields}。不得凭摘要决定借贷或收支方向，不得返回交易金额或虚构列。多账户、多工作表含明细时说明风险；看不清列时返回空 columns。不要Markdown。");
    let mut excluded=Vec::<String>::new();let mut failures=Vec::new();
    for round in 0..MAX_AI_SAMPLE_ROUNDS {
        let body=json!({"model":config.model,"messages":[{"role":"system","content":system},{"role":"user","content":compact_sample(w,round).to_string()}],"temperature":0,"max_tokens":1600,"response_format":{"type":"json_object"},"small_format_request":true});
        let response=tokio::time::timeout(std::time::Duration::from_secs(150),
            crate::ai_provider::chat_progress_excluding(config,body,45,&excluded,&|_|{})).await
            .map_err(|_|"本轮免费模型等待超过150秒，已停止；未继续上传后续取样".to_string())?
            .map_err(|e|if failures.is_empty(){e}else{format!("{e}；此前取样校验：{}",failures.join("；"))})?;
        let model=crate::ai_provider::routed_model(&response).to_string();
        let result=parse_ai_mapping(&response,w,side).and_then(|m|parse(w,&m).map(|(_,p)|p));
        match result {
            Ok(mut preview)=>{preview.sample_round=round+1;return Ok(preview)},
            Err(e)=>{
                failures.push(format!("第{}次取样 {model}：{e}",round+1));
                if config.provider=="openrouter" {crate::ai_provider::mark_unproductive(config,&model);excluded.push(model);}
            }
        }
    }
    Err(format!("最多3次取样均未得到可通过本地整表校验的列映射；未保存任何格式。{}",failures.join("；")))
}

#[tauri::command]
pub async fn ai_format_confirm(file:String,mapping:Mapping,remember:bool)->Result<Preview,String>{
    let file_for_read=file.clone();
    let w=tauri::async_runtime::spawn_blocking(move||source_workbook::read(&file_for_read)).await.map_err(|e|e.to_string())??;
    ensure_unrecognized(&file,&w,&mapping.side)?;
    let (_,preview)=parse(&w,&mapping)?;
    if remember {
        let _guard=templates_lock().lock().map_err(|_|"格式模板正在保存")?;
        let s=sheet(&w,&mapping)?;
        let sig=signature(s,header(s,&mapping)?,&mapping.side);
        let mut all=templates()?;
        all.retain(|t|t.signature!=sig);
        all.push(SavedTemplate{signature:sig,mapping:mapping.clone()});
        let path=templates_path();if let Some(parent)=path.parent(){std::fs::create_dir_all(parent).map_err(|e|e.to_string())?;}
        std::fs::write(&path,serde_json::to_vec_pretty(&all).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    }
    session().lock().map_err(|_|"格式会话不可用")?.insert(key(&mapping.side,&w.sha256),mapping);
    Ok(preview)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn workbook(rows:Vec<Vec<&str>>)->WorkbookSnapshot{
        WorkbookSnapshot{filename:"新格式.xlsx".into(),sha256:"test-format-adapter".into(),sheets:vec![SheetSnapshot{name:"明细".into(),row_start:3,column_start:2,rows:rows.into_iter().map(|r|r.into_iter().map(str::to_string).collect()).collect()}]}
    }
    fn mapping(side:&str,columns:&[(&str,usize)])->Mapping{
        Mapping{side:side.into(),file_hash:"test-format-adapter".into(),sheet:"明细".into(),header_row:3,
            columns:columns.iter().map(|(k,v)|(k.to_string(),*v)).collect(),reason:"test".into()}
    }
    #[test]
    fn exact_money_and_direction(){
        assert_eq!(cents("1,234.50").unwrap(),123450);
        assert_eq!(cents("(10.64)").unwrap(),-1064);
        assert!(cents("1.234").is_err());
        assert_eq!(direction_flag("贷方").unwrap(),"in");
        assert!(direction_flag("收款备注").is_err());
    }
    #[test]
    fn format_samples_expand_at_most_three_times_without_full_upload(){
        let mut w=workbook(vec![vec!["处理日","银行入账","银行出账"]]);
        w.sheets[0].rows.extend((0..159).map(|n|vec![format!("2026-09-{:02}",n%30+1),"1.00".into(),String::new()]));
        let sizes=(0..MAX_AI_SAMPLE_ROUNDS).map(|round|compact_sample(&w,round)["sheets"][0]["rows"].as_array().unwrap().len()).collect::<Vec<_>>();
        assert_eq!(sizes,vec![18,51,112]);
        assert_eq!(compact_sample(&w,0)["sheets"][0]["total_rows"],160);
        assert_eq!(compact_sample(&w,2)["sheets"][0]["rows"].as_array().unwrap().last().unwrap()["row"],162);
    }
    #[test]
    fn bank_columns_override_narrative_and_keep_excel_coordinates(){
        let w=workbook(vec![vec!["处理日","银行入账","银行出账","附言"],vec!["2026-09-01","152,975.65","","借款收回"],vec!["2026-09-02","","6,818.00","收到退款"],vec!["合计","152,975.65","6,818.00",""]]);
        let m=mapping("bank",&[("date",2),("bank_income",3),("bank_expense",4),("summary",5)]);
        let (rows,p)=parse(&w,&m).unwrap();
        assert_eq!(rows.len(),2);assert_eq!(rows[0].row,4);assert_eq!(rows[0].direction,"in");
        assert_eq!(rows[1].direction,"out");assert_eq!(rows[1].cents,-681800);assert_eq!(p.count,2);
        assert_eq!(p.mapped_headers["bank_income"],"银行入账");
    }
    #[test]
    fn bank_book_credit_remains_out_even_when_summary_says_receipt(){
        let w=workbook(vec![vec!["业务日期","记字号","用途说明","左方发生","右方发生"],vec!["2026-09-01","记-5070","收到客户款后退回","","6818.00"]]);
        let m=mapping("bank_book",&[("date",2),("voucher",3),("summary",4),("debit",5),("credit",6)]);
        let (rows,_)=parse(&w,&m).unwrap();assert_eq!(rows[0].direction,"out");assert_eq!(rows[0].cents,-681800);
    }
    #[test]
    fn invoice_red_and_blue_keep_sign_and_reject_bad_gross(){
        let w=workbook(vec![vec!["日期","票号","未税","税款","总金额","抬头"],vec!["2026-09-01","26322000007861953136","100.00","6.00","106.00","安徽工业大学"],vec!["2026-09-02","26322000007738723051","-100.00","-6.00","-106.00","安徽工业大学"]]);
        let m=mapping("invoice",&[("date",2),("invoice_no",3),("amount",4),("tax",5),("gross",6),("buyer",7)]);
        let (rows,p)=parse(&w,&m).unwrap();assert_eq!(rows.len(),2);assert_eq!(rows[1].direction,"red");assert_eq!(p.amount_cents,0);
        let mut bad=w.clone();bad.sheets[0].rows[2][4]="-105.00".into();assert!(parse(&bad,&m).unwrap_err().contains("金额＋税额"));
    }
    #[test]
    fn income_tax_both_use_credit_minus_debit(){
        let w=workbook(vec![vec!["日期","凭单","事由","发生借","发生贷"],vec!["2026-09-01","记-5172","红冲收入","4943.52",""],vec!["2026-09-02","记-5173","正常收入","","12770.10"]]);
        for side in ["income","tax"]{
            let m=mapping(side,&[("date",2),("voucher",3),("summary",4),("debit",5),("credit",6)]);
            let (rows,_)=parse(&w,&m).unwrap();assert_eq!(rows[0].cents,-494352);assert_eq!(rows[1].cents,1277010);
        }
    }
    #[test]
    fn conflict_and_footer_mismatch_stop_import(){
        let m=mapping("bank_book",&[("date",2),("voucher",3),("summary",4),("debit",5),("credit",6)]);
        let conflict=workbook(vec![vec!["日期","凭证","摘要","借方","贷方"],vec!["2026-09-01","记-1","收款","1.00","2.00"]]);
        assert!(parse(&conflict,&m).unwrap_err().contains("借贷同时"));
        let footer=workbook(vec![vec!["日期","凭证","摘要","借方","贷方"],vec!["2026-09-01","记-1","收款","1.00",""],vec!["合计","","","2.00",""]]);
        assert!(parse(&footer,&m).unwrap_err().contains("合计列"));
        assert!(!recognition_error("解析笔数/金额与文件末尾借贷汇总不一致"));
    }
    #[test]
    fn another_detail_sheet_is_not_silently_dropped(){
        let mut w=workbook(vec![vec!["处理日","银行入账","银行出账"],vec!["2026-09-01","1.00",""]]);
        w.sheets.push(SheetSnapshot{name:"另一账户".into(),row_start:1,column_start:1,rows:vec![vec!["2026-09-01".into(),"2.00".into()],vec!["2026-09-02".into(),"3.00".into()]]});
        let m=mapping("bank",&[("date",2),("bank_income",3),("bank_expense",4)]);
        assert!(parse(&w,&m).unwrap_err().contains("另有疑似明细"));
    }
    #[test]
    fn bank_rejects_mixed_own_accounts_and_currencies(){
        let mut w=workbook(vec![
            vec!["处理日","银行入账","银行出账","本方账号","币种","对方账号"],
            vec!["2026-09-01","100.00","","1111","人民币","peer-a"],
            vec!["2026-09-02","","20.00","2222","CNY","peer-b"],
        ]);
        let m=mapping("bank",&[("date",2),("bank_income",3),("bank_expense",4)]);
        assert!(parse(&w,&m).unwrap_err().contains("多个本方账号"));
        w.sheets[0].rows[2][3]="1111".into();
        w.sheets[0].rows[2][4]="USD".into();
        assert!(parse(&w,&m).unwrap_err().contains("多种记账币种"));
        w.sheets[0].rows[2][4]="CNY".into();
        assert_eq!(parse(&w,&m).unwrap().1.count,2);
    }
    #[tokio::test]
    #[ignore = "requires an explicitly prepared synthetic Excel fixture and live AI configuration"]
    async fn live_synthetic_new_bank_format(){
        let file=std::env::var("AI_FORMAT_TEST_FILE").expect("AI_FORMAT_TEST_FILE");
        let preview=ai_format_suggest(file,"bank".into(),None).await.unwrap();
        assert_eq!(preview.count,2);
        assert_eq!(preview.amount_cents,12_500);
        assert_eq!(preview.sample_round,1);
    }
    #[tokio::test]
    #[ignore = "uses the separately configured DeepSeek backup with a synthetic workbook"]
    async fn live_synthetic_new_bank_format_deepseek_backup(){
        let file=std::env::var("AI_FORMAT_TEST_FILE").expect("AI_FORMAT_TEST_FILE");
        let w=source_workbook::read(&file).unwrap();
        ensure_unrecognized(&file,&w,"bank").unwrap();
        let preview=ai_format_suggest(file.clone(),"bank".into(),Some("deepseek".into())).await.unwrap();
        assert_eq!(preview.count,2);
        assert_eq!(preview.amount_cents,12_500);
        assert_eq!(preview.sample_round,1);
        ai_format_confirm(file.clone(),preview.mapping,false).await.unwrap();
        let parsed=crate::reconciliation::parse_bank_statement(&file).unwrap();
        assert_eq!(parsed.len(),2);
        assert_eq!(parsed[0].direction,"in");
        assert_eq!(parsed[1].direction,"out");
    }
    #[tokio::test]
    #[ignore = "uses the separately configured DeepSeek backup with synthetic invoice and ledger workbooks"]
    async fn live_synthetic_invoice_income_tax_format_deepseek_backup(){
        let config=crate::deepseek_client::load_provider_config("deepseek").unwrap();
        for side in ["invoice","income","tax"] {
            let path=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("tmp").join(format!("ai-format-{side}-fixture.xlsx")).to_string_lossy().into_owned();
            let w=source_workbook::read(&path).unwrap();
            ensure_unrecognized(&path,&w,side).unwrap();
            let preview=suggest_from_workbook(&w,side,&config).await.unwrap();
            assert_eq!(preview.count,2,"{side}");
            assert_eq!(preview.sample_round,1,"{side}");
            ai_format_confirm(path.clone(),preview.mapping,false).await.unwrap();
            let (entries,info)=crate::joint_reconciliation::parse(&w,side).unwrap();
            assert_eq!(entries.len(),2,"{side}");
            assert_eq!(info.count,2,"{side}");
            assert_eq!(entries[0].row,2,"{side}");
        }
    }
    #[tokio::test]
    #[ignore = "uses the default OpenRouter free queue with synthetic invoice and ledger workbooks"]
    async fn live_synthetic_invoice_income_tax_format_openrouter(){
        let config=crate::deepseek_client::load_ai_config();
        assert_eq!(config.provider,"openrouter");
        for side in ["invoice","income","tax"] {
            let path=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("tmp").join(format!("ai-format-{side}-fixture.xlsx")).to_string_lossy().into_owned();
            let w=source_workbook::read(&path).unwrap();
            let preview=suggest_from_workbook(&w,side,&config).await.unwrap();
            assert_eq!(preview.count,2,"{side}");
            assert!((1..=3).contains(&preview.sample_round),"{side}");
            ai_format_confirm(path.clone(),preview.mapping,false).await.unwrap();
            let (entries,info)=crate::joint_reconciliation::parse(&w,side).unwrap();
            assert_eq!(entries.len(),2,"{side}");
            assert_eq!(info.count,2,"{side}");
        }
    }
}
