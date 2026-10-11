use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AliasInput {
    pub full_name: String,
    pub alias: String,
    pub kind: String,
}
fn norm(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}
pub fn inferred(s:&Session,d:&Decision)->Vec<AliasInput> {
    let Ok(book)=lookup(s,&d.proposal.book_ids,true) else{return vec![]};
    let Ok(bank)=lookup(s,&d.proposal.bank_ids,false) else{return vec![]};
    let mut out=vec![];
    for k in bank {let full=norm(&k.counterparty);if full.chars().count()<4 {continue;}
        let first=full.chars().next().unwrap();let last=if full.ends_with("大学"){'大'}else{full.chars().last().unwrap()};
        for b in &book {let chars:Vec<char>=norm(&b.summary).chars().collect();
            let alias=(2..=8.min(chars.len())).rev().find_map(|n|chars.windows(n).map(|w|w.iter().collect::<String>()).find(|v|{
                let mut source=full.chars();v.starts_with(first)&&v.ends_with(last)&&v!=&full&&v.chars().all(|ch|source.by_ref().any(|c|c==ch))
            }));
            if let Some(alias)=alias {let a=AliasInput{full_name:full.clone(),alias,kind:"party_alias".into()};if validate_alias(s,d,&a).is_ok()&&!out.iter().any(|x:&AliasInput|x.alias==a.alias&&x.full_name==a.full_name){out.push(a);}}
        }
    }out
}
fn validate_alias(s: &Session, d: &Decision, a: &AliasInput) -> Result<(), String> {
    if d.status != "confirmed" {
        return Err("先确认匹配，再学习单位关系".into());
    }
    validate(s, &d.proposal)?;
    let full = norm(&a.full_name);
    let alias = norm(&a.alias);
    if !matches!(a.kind.as_str(), "party_alias" | "project")
        || full.chars().count() < 4
        || alias.chars().count() < 2
        || full == alias
        || alias.chars().count() > 60
    {
        return Err("请填写有效单位全称、简称/项目名和关系类型".into());
    }
    if [
        "收款",
        "付款",
        "支付",
        "转账",
        "退款",
        "货款",
        "项目",
        "大学",
        "公司",
        "工程款",
        "材料费",
    ]
    .contains(&alias.as_str())
    {
        return Err("通用收付词不能成为单位或项目别名".into());
    }
    let bank = lookup(s, &d.proposal.bank_ids, false)?;
    let book = lookup(s, &d.proposal.book_ids, true)?;
    if !bank
        .iter()
        .chain(book.iter())
        .any(|r| norm(&r.counterparty) == full)
    {
        return Err("单位全称必须出现在该组原始结构化对方名称中".into());
    }
    if !bank
        .iter()
        .chain(book.iter())
        .any(|r| norm(&r.summary).contains(&alias))
    {
        return Err("简称/项目名必须出现在该组原始摘要或备注中".into());
    }
    Ok(())
}
pub fn candidate(s: &Session, d: &Decision, a: &AliasInput) -> Result<LearnedRule, String> {
    validate_alias(s, d, a)?;
    let direction = lookup(s, &d.proposal.book_ids, true)?[0].direction.clone();
    let full_name = norm(&a.full_name);
    let alias = norm(&a.alias);
    let key = serde_json::to_vec(&(&s.scope, &direction, &full_name, &alias, &a.kind))
        .map_err(|e| e.to_string())?;
    Ok(LearnedRule {
        id: format!("{:x}", Sha256::digest(key)),
        scope: s.scope.clone(),
        direction,
        book_summary: String::new(),
        bank_parties: vec![],
        source_session: s.id.clone(),
        source_match: d.id.clone(),
        enabled: false,
        version: 1,
        full_name,
        alias,
        kind: a.kind.clone(),
        replay_passes: 0,
        replay_conflicts: 0,
        replay_status: "等待历史验证".into(),
        user_disabled: false,
        narrow_enabled: false,
    })
}
pub fn save_candidate(
    conn: &Connection,
    s: &Session,
    d: &Decision,
    a: &AliasInput,
) -> Result<(), String> {
    let mut r = candidate(s, d, a)?;
    if let Some(old) = rules(conn)?.iter().find(|old| old.id == r.id) {
        r.version = old.version + 1;
        r.user_disabled = old.user_disabled;
    }
    save_rule(conn, &r)
}
pub fn replay(conn: &Connection) -> Result<Vec<LearnedRule>, String> {
    let mut query = conn
        .prepare("SELECT data FROM cloud_sessions")
        .map_err(|e| e.to_string())?;
    let data = query
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let sessions: Vec<Session> = data
        .map(|s| serde_json::from_str(&s.map_err(|e| e.to_string())?).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let mut all = rules(conn)?;
    for rule in &mut all {
        if rule.full_name.is_empty() || rule.alias.is_empty() {
            rule.enabled = false;
            rule.replay_status = "旧摘要规则，需重新确认单位关系".into();
            save_rule(conn, rule)?;
            continue;
        }
        let mut positives = HashSet::new();
        let mut negatives = HashSet::new();
        let mut consumed_evidence = HashSet::new();
        for s in sessions.iter().filter(|s| s.scope == rule.scope) {
            for d in s
                .decisions
                .iter()
                .chain(
                    s.confirmed_local
                        .iter()
                        .filter(|d| !s.flagged_local.contains(&d.id)),
                )
                .filter(|d| d.status == "confirmed")
            {
                if validate(s, &d.proposal).is_err() {
                    continue;
                }
                let b = lookup(s, &d.proposal.book_ids, true)?;
                let k = lookup(s, &d.proposal.bank_ids, false)?;
                let rows = b.iter().chain(k.iter()).copied().collect::<Vec<_>>();
                if rows[0].direction != rule.direction
                    || !rows.iter().any(|r| norm(&r.summary).contains(&rule.alias))
                {
                    continue;
                }
                let bank_parties: HashSet<_> = k.iter().filter(|r|!r.counterparty.trim().is_empty()).map(|r|norm(&r.counterparty)).collect();
                // File renames/reordering must not manufacture independent evidence.
                // When identical transactions have no unique reference, count conservatively once.
                let mut legs = k
                    .iter()
                    .map(|r| serde_json::to_string(&r.trace()).unwrap())
                    .collect::<Vec<_>>();
                legs.sort();
                let key = serde_json::to_string(&legs).unwrap();
                if bank_parties.len() == 1 && bank_parties.contains(&rule.full_name) {
                    if legs.iter().all(|leg| !consumed_evidence.contains(leg)) {
                        positives.insert(key);
                        consumed_evidence.extend(legs);
                    }
                } else if !bank_parties.is_empty() {
                    negatives.insert(key);
                }
            }
        }
        rule.replay_passes = positives.len();
        rule.replay_conflicts = negatives.len();
        rule.replay_status = if !negatives.is_empty() {
            "存在已确认历史冲突，保持停用"
        } else if positives.len()<2 {
            "一组人工确认；仅当前企业/账户本地精确金额候选启用"
        } else {
            "当前企业/账户历史回放通过"
        }
        .into();
        rule.narrow_enabled=!positives.is_empty() && negatives.is_empty() && !rule.user_disabled;
        rule.enabled = positives.len()>=2 && negatives.is_empty() && !rule.user_disabled;
        save_rule(conn, rule)?;
    }
    Ok(all)
}
pub fn relevant(rule: &LearnedRule, s: &Session) -> bool {
    rule.enabled
        && !rule.full_name.is_empty()
        && rule.scope == s.scope
        && rule.replay_passes >= 2
        && rule.replay_conflicts == 0
}
pub fn candidates(s: &Session, learned: &[LearnedRule]) -> serde_json::Value {
    let mut found = vec![];
    for rule in learned.iter().filter(|r| relevant(r, s)) {
        let bank: Vec<_> = s
            .bank
            .iter()
            .filter(|k| {
                k.direction == rule.direction
                    && (norm(&k.counterparty) == rule.full_name
                        || norm(&k.summary).contains(&rule.alias))
            })
            .collect();
        let book: Vec<_> = s
            .book
            .iter()
            .filter(|b| {
                b.direction == rule.direction
                    && (norm(&b.counterparty) == rule.full_name
                        || norm(&b.summary).contains(&rule.alias)
                        || norm(&b.summary).contains(&rule.full_name))
            })
            .collect();
        for b in &book {
            for k in &bank {
                let linked = (norm(&k.counterparty) == rule.full_name
                    && norm(&b.summary).contains(&rule.alias))
                    || ((norm(&b.counterparty) == rule.full_name
                        || norm(&b.summary).contains(&rule.full_name))
                        && norm(&k.summary).contains(&rule.alias));
                if linked && b.cents == k.cents {
                    if found.len() >= 200 {
                        return serde_json::json!({"candidates":found,"limited":true,"note":"仅前200条关系候选；全量交易仍在输入中，候选不是已核销结果"});
                    }
                    found.push(serde_json::json!({"rule_id":rule.id,"book_id":b.id,"bank_id":k.id,"full_name":rule.full_name,"alias":rule.alias}));
                }
            }
        }
    }
    serde_json::json!({"candidates":found,"limited":false})
}

#[tauri::command]
pub async fn cloud_recon_learn_alias(
    session_id: String,
    match_id: String,
    full_name: String,
    alias: String,
    kind: String,
) -> Result<Vec<LearnedRule>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut conn = store()?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let s = load_session(&tx, &session_id)?;
        if s.flagged_local.contains(&match_id) {
            return Err("此本地匹配已被移回复核，不能继续学习".into());
        }
        let d = s
            .decisions
            .iter()
            .chain(&s.confirmed_local)
            .find(|d| d.id == match_id)
            .ok_or("请先复核确认该匹配")?;
        save_candidate(
            &tx,
            &s,
            d,
            &AliasInput {
                full_name,
                alias,
                kind,
            },
        )?;
        let result = replay(&tx)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}
