//! Voucher-first exact amount reconciliation. Names rank equal candidates only.
use super::*;
pub(super) fn name(s:&str)->String {
    s.trim().trim_end_matches("（个人）").trim_end_matches("(个人)").chars().filter(|c|!c.is_whitespace()).map(|c|match c {'（'=>'(', '）'=>')', _=>c}).collect()
}
pub(super) fn voucher(e:&Entry)->String {format!("{}|{}|{}|{}",e.file,e.sheet,e.date.get(..7).unwrap_or(&e.date),if e.voucher.is_empty(){&e.id}else{&e.voucher})}
fn value(e:&Entry,d:&str)->i64 {if e.side=="invoice" && d=="tax" {e.tax}else{e.cents}}
#[derive(Clone)]
struct Unit { rows:Vec<usize>, cents:i64 }
fn affinity(a:&str,b:&str)->i32 {
    let a=name(a);let b=name(b);if a.is_empty() || b.is_empty(){return 0;}if a==b{return 4;}
    let (short,long)=if a.chars().count()<=b.chars().count(){(&a,&b)}else{(&b,&a)};
    if short.chars().count()>=3 && long.contains(short.as_str()){return 2;}
    // Soft tie-break only, not alias learning: 安工大 / 安徽工业大学.
    if short.chars().count()>=3 && short.chars().count()<long.chars().count() && short.chars().next()==long.chars().next() {
        let mut it=long.chars();if short.chars().all(|c|it.by_ref().any(|x|x==c)){return 1;}
    }0
}
fn score(s:&Review,a:&Unit,b:&Unit)->i32 {
    a.rows.iter().map(|i| b.rows.iter().map(|j| {let x=&s.entries[*i];let y=&s.entries[*j];let rank=affinity(&x.party,&y.party).max(if !x.party.is_empty() && name(&y.summary).contains(&name(&x.party)){2}else{0}).max(super::learning::evidence_score(s,x,y,&y.side));
        let invoice=if x.side=="invoice"{x}else{y};
        // Prefer the red invoice whose original blue is outside this import;
        // an in-file red/blue pair can still explain itself without a ledger row.
        rank*2+i32::from(invoice.side=="invoice"&&invoice.cents<0&&!invoice.red_ref.is_empty()&&!s.entries.iter().any(|e|e.side=="invoice"&&e.voucher==invoice.red_ref))
    }).max().unwrap_or(0)).sum()
}
// Project hints rank exact amount candidates; they never gate the later amount-only pass.
fn project(e:&Entry)->String { name(e.project.split(['（','(']).next().unwrap_or("")).trim_end_matches("餐厅").trim_end_matches("食堂").to_string() }
fn memo(e:&Entry)->String { name(e.summary.split("收款人").next().unwrap_or("")).trim_matches([';', '；', ':', '：']).trim_end_matches("餐厅").trim_end_matches("食堂").to_string() }
fn books_party(s:&Review,books:&[Unit],project_key:&str,party:&str)->bool {
    books.iter().any(|u|u.rows.iter().any(|i|{let e=&s.entries[*i];project(e)==project_key&&name(&e.party)==name(party)}))
}
fn project_batches(s:&mut Review,d:&str,iv:&[Unit],bk:&[Unit])->bool {
    let mut projects:BTreeMap<String,Vec<Unit>>=BTreeMap::new();
    for b in bk.iter().filter(|b|free(s,b,d)) {
        let key=project(&s.entries[b.rows[0]]);
        if key.chars().count()>=4 && b.rows.iter().all(|i|project(&s.entries[*i])==key){projects.entry(key).or_default().push(b.clone());}
    }
    let mut assigned=BTreeMap::<usize,String>::new();
    let mut parties=BTreeMap::<String,HashSet<String>>::new();
    let mut aliases=BTreeMap::<String,HashSet<String>>::new();
    for u in iv {
        let e=&s.entries[u.rows[0]];let hint=memo(e);
        let keys:Vec<_>=projects.keys().filter(|k|hint.chars().count()>=4&&(k.contains(&hint)||hint.contains(k.as_str())) || s.learned_rules.iter().any(|r|r.enabled&&r.kind=="project"&&r.dimension==d&&name(&r.full_name).trim_end_matches("餐厅").trim_end_matches("食堂")==k.as_str()&&r.alias.chars().count()>=3&&hint.contains(&r.alias)&&books_party(s,bk,k,&r.context_party))).collect();
        if keys.len()==1 {assigned.insert(u.rows[0],keys[0].clone());aliases.entry(keys[0].clone()).or_default().insert(hint);if !e.party.is_empty(){parties.entry(name(&e.party)).or_default().insert(keys[0].clone());}}
    }
    for u in iv {if assigned.contains_key(&u.rows[0]){continue;}let e=&s.entries[u.rows[0]];let text=format!("{}{}",memo(e),name(&e.party));
        let keys:Vec<_>=aliases.iter().filter(|(_,xs)|xs.iter().any(|alias|text.contains(alias.as_str()))).map(|(k,_)|k).collect();
        if keys.len()==1 {assigned.insert(u.rows[0],keys[0].clone());if !e.party.is_empty(){parties.entry(name(&e.party)).or_default().insert(keys[0].clone());}}
    }
    // A blank remark may inherit a party's unique project in this very import.
    // This is transient evidence, never an automatically learned customer alias.
    for u in iv {let e=&s.entries[u.rows[0]];if !assigned.contains_key(&u.rows[0]) && memo(e).is_empty() {
        if let Some(keys)=parties.get(&name(&e.party)).filter(|xs|xs.len()==1){assigned.insert(u.rows[0],keys.iter().next().unwrap().clone());}
    }}
    let mut limited=false;
    for (key,books) in projects {
        let pool:Vec<_>=iv.iter().filter(|u|assigned.get(&u.rows[0])==Some(&key)).cloned().collect();
        if pool.is_empty(){continue;}
        singles(s,d,&pool,&books,"整凭证与项目备注对应单票");
        // Preserve contiguous source batches before arbitrary subsets. A batch
        // may span dates and different invoice buyers, and may exceed six rows.
        for b in &books {if !free(s,b,d){continue;}let available:Vec<_>=pool.iter().filter(|u|free(s,u,d)).cloned().collect();
            'batch:for start in 0..available.len(){let mut sum=0i64;for end in start..available.len().min(start+200){sum+=available[end].cents;
                if sum==b.cents && end>start {let ids:Vec<_>=(start..=end).collect();if admit(s,d,&join(&available,&ids),b,"整凭证与项目连续发票批次"){break 'batch;}}
            }}
        }
        let mut budget=Search{left:200_000,limited:false};
        one_many(s,d,&pool,&books,false,&mut budget,"整凭证与项目多票组合");
        limited|=large_vouchers(s,d,&pool,&books);limited|=budget.limited;
    }
    limited
}
fn free(s:&Review,u:&Unit,d:&str)->bool {u.rows.iter().all(|i|!s.groups.iter().any(|g|g.dimension==d && g.status=="confirmed" && (g.invoice_ids.contains(&s.entries[*i].id)||g.ledger_ids.contains(&s.entries[*i].id))))}
fn join(units:&[Unit],ids:&[usize])->Unit {Unit{rows:ids.iter().flat_map(|i|units[*i].rows.clone()).collect(),cents:ids.iter().map(|i|units[*i].cents).sum()}}
fn admit(s:&mut Review,d:&str,i:&Unit,b:&Unit,stage:&str)->bool {
    if !free(s,i,d)||!free(s,b,d){return false;}
    let reason=if stage.starts_with("局部冲突重排") {format!("{stage}：发票{}分 = 账套{}分；优先依据客商、项目、摘要和金额关系，来源顺序仅作稳定排序。金额核对通过，可撤销。",i.cents,b.cents)} else {format!("{stage}：发票{}分 = 账套{}分；同额时客商全名、简称对应优先，其余按来源顺序分配。金额核对通过，可撤销。",i.cents,b.cents)};
    let g=Group{id:uuid::Uuid::new_v4().to_string(),dimension:d.into(),invoice_ids:i.rows.iter().map(|r|s.entries[*r].id.clone()).collect(),ledger_ids:b.rows.iter().map(|r|s.entries[*r].id.clone()).collect(),status:"confirmed".into(),origin:"local_auto".into(),reason};
    if check(s,&g).is_ok(){s.groups.push(g);true}else{false}
}
fn singles(s:&mut Review,d:&str,iv:&[Unit],bk:&[Unit],stage:&str) {
    let mut choices=vec![];
    for (b,x) in bk.iter().enumerate().filter(|(_,u)|free(s,u,d)) {for (i,y) in iv.iter().enumerate().filter(|(_,u)|free(s,u,d)) {if x.cents==y.cents {choices.push((std::cmp::Reverse(score(s,y,x)),b,i));}}}
    choices.sort();for (_,b,i) in choices {admit(s,d,&iv[i],&bk[b],stage);}
}
struct Search { left:usize, limited:bool }
impl Search {fn tick(&mut self)->bool {if self.left==0{self.limited=true;false}else{self.left-=1;true}}}
// Fewest legs first, then name affinity and source order, with an explicit budget.
fn subset(s:&Review,units:&[Unit],target:&Unit,budget:&mut Search)->Option<Unit> {
    let mut order:Vec<usize>=(0..units.len()).collect();order.sort_by_key(|i|(std::cmp::Reverse(score(s,&units[*i],target)),units[*i].rows[0]));
    let ordered:Vec<_>=order.iter().map(|i|units[*i].clone()).collect();let mut by_amount:BTreeMap<i64,Vec<usize>>=BTreeMap::new();
    for (i,u) in ordered.iter().enumerate(){by_amount.entry(u.cents).or_default().push(i);}
    fn walk(units:&[Unit],map:&BTreeMap<i64,Vec<usize>>,start:usize,n:usize,target:i64,path:&mut Vec<usize>,budget:&mut Search)->bool {
        if !budget.tick() || units.len().saturating_sub(start)<n{return false;}
        if n==1 {if let Some(i)=map.get(&target).and_then(|xs|xs.iter().find(|i|**i>=start)) {path.push(*i);return true;}return false;}
        let mut amounts:Vec<_>=units[start..].iter().map(|u|u.cents).collect();amounts.sort_unstable();
        if target<amounts.iter().take(n).sum::<i64>() || target>amounts.iter().rev().take(n).sum::<i64>() {return false;}
        for i in start..=units.len()-n {path.push(i);if walk(units,map,i+1,n-1,target-units[i].cents,path,budget){return true;}path.pop();if budget.left==0 {break;}}false
    }
    let max=if units.len()<=40 {6}else{4};
    for n in 1..=max.min(ordered.len()) {let mut ids=vec![];if walk(&ordered,&by_amount,0,n,target.cents,&mut ids,budget){return Some(join(&ordered,&ids));}if budget.left==0 {break;}}None
}
fn one_many(s:&mut Review,d:&str,iv:&[Unit],bk:&[Unit],reverse:bool,budget:&mut Search,stage:&str) {
    let (targets,pool)=if reverse{(iv,bk)}else{(bk,iv)};
    for t in targets {if !free(s,t,d){continue;}let pool:Vec<_>=pool.iter().filter(|u|free(s,u,d)).cloned().collect();
        let mut local=Search{left:budget.left.min(40_000),limited:false};let allowance=local.left;
        let found=subset(s,&pool,t,&mut local);budget.left-=allowance-local.left;budget.limited|=local.limited;
        if let Some(u)=found {if reverse{admit(s,d,t,&u,stage);}else{admit(s,d,&u,t,stage);}}
    }
}
// Resolve equally valid amount equations using business evidence before the
// unrestricted pass. A longer coherent batch must beat a shorter cross-project
// coincidence. This preference never prevents the final amount-only search.
fn coherent(s:&Review,a:&Unit,b:&Unit)->bool {
    a.rows.iter().all(|i|b.rows.iter().any(|j|{
        let x=&s.entries[*i];let y=&s.entries[*j];
        affinity(&x.party,&y.party)>0 || super::learning::evidence_score(s,if x.side=="invoice"{x}else{y},if x.side=="invoice"{y}else{x},if x.side=="invoice"{&y.side}else{&x.side})>0 || (!project(y).is_empty()&&memo(x).contains(&project(y)))
            || (!project(x).is_empty()&&memo(y).contains(&project(x)))
    }))
}
fn coherent_combinations(s:&mut Review,d:&str,iv:&[Unit],bk:&[Unit],budget:&mut Search)->bool {
    let mut limited=false;
    for reverse in [false,true] {
        let (targets,source)=if reverse{(iv,bk)}else{(bk,iv)};
        for t in targets {if !free(s,t,d)||t.cents==0{continue;}
            let pool:Vec<_>=source.iter().filter(|u|free(s,u,d)&&u.cents.signum()==t.cents.signum()&&coherent(s,u,t)).cloned().collect();
            let mut local=Search{left:budget.left.min(40_000),limited:false};let allowance=local.left;
            let mut found=subset(s,&pool,t,&mut local);budget.left-=allowance-local.left;budget.limited|=local.limited;
            if found.is_none(){let (result,hit)=large_subset(s,&pool,t);found=result;limited|=hit;}
            if let Some(u)=found {if reverse{admit(s,d,t,&u,"同客商或项目的多凭证金额组合");}else{admit(s,d,&u,t,"整凭证同客商或项目金额组合");}}
        }
    }
    limited
}
// Larger one-voucher invoice batches use sparse exact subset sums. Same-sign
// amounts avoid padding a group with unrelated cancelling red/blue pairs.
fn large_subset(s:&Review,pool:&[Unit],target:&Unit)->(Option<Unit>,bool) {
    if target.cents==0{return (None,false);}
    let sign=target.cents.signum();let goal=target.cents.abs();
    let mut units:Vec<_>=pool.iter().filter(|u|u.cents.signum()==sign && u.cents.abs()<=goal).cloned().collect();
    units.sort_by_key(|u|(std::cmp::Reverse(score(s,u,target)),std::cmp::Reverse(u.cents.abs()),u.rows[0]));
    if units.len()<5{return (None,false);}
    let mut states=std::collections::HashMap::<i64,usize>::new();
    // Immutable back-links remain valid when a shorter path replaces a sum.
    let mut nodes=vec![(0usize,usize::MAX,0usize)];states.insert(0,0);
    let mut best=None;let mut limited=false;
    for (i,u) in units.iter().enumerate() {
        let mut previous:Vec<_>=states.iter().map(|(sum,node)|(*sum,*node)).collect();previous.sort_unstable();
        for (sum,node) in previous {
            let next=sum+u.cents.abs();let count=nodes[node].2+1;
            if next>goal || count>96 || best.is_some_and(|b:usize|count>=nodes[b].2){continue;}
            if states.get(&next).is_some_and(|n|nodes[*n].2<=count){continue;}
            if nodes.len()>=800_000 {limited=true;break;}
            let index=nodes.len();nodes.push((node,i,count));states.insert(next,index);
            if next==goal{best=Some(index);}
        }
        if limited{break;}
    }
    let result=best.map(|mut n|{let mut ids=vec![];while n!=0 {let (p,i,_)=nodes[n];ids.push(i);n=p;}join(&units,&ids)});
    (result,limited)
}
fn large_vouchers(s:&mut Review,d:&str,iv:&[Unit],bk:&[Unit])->bool {
    let mut limited=false;
    for b in bk {if !free(s,b,d){continue;}let pool:Vec<_>=iv.iter().filter(|u|free(s,u,d)).cloned().collect();
        let (found,hit)=large_subset(s,&pool,b);limited|=hit;if let Some(i)=found {admit(s,d,&i,b,"整凭证对批量发票");}
    }limited
}
fn reuse_income_for_tax(s:&mut Review,iv:&[Unit],bk:&[Unit]) {
    let groups:Vec<_>=s.groups.iter().filter(|g|g.dimension=="income"&&g.status=="confirmed"&&!g.ledger_ids.is_empty()).cloned().collect();
    for g in groups {
        let income:Vec<_>=s.entries.iter().filter(|e|g.ledger_ids.contains(&e.id)).collect();
        if income.iter().any(|r|s.entries.iter().any(|e|e.side=="income"&&e.excluded.is_empty()&&voucher(e)==voucher(r)&&!g.ledger_ids.contains(&e.id))){continue;}
        let keys:HashSet<_>=income.iter().map(|e|(e.date.get(..7).unwrap_or(&e.date).to_string(),e.voucher.clone())).collect();
        if keys.iter().any(|(_,v)|v.is_empty()){continue;}
        let selected:Vec<_>=bk.iter().filter(|u|{let e=&s.entries[u.rows[0]];keys.contains(&(e.date.get(..7).unwrap_or(&e.date).to_string(),e.voucher.clone()))}).cloned().collect();
        // Duplicated same-number vouchers across imported files are not assumed identical.
        if selected.len()!=keys.len() || selected.iter().any(|u|!free(s,u,"tax")){continue;}
        let invoices:Vec<_>=iv.iter().filter(|u|g.invoice_ids.contains(&s.entries[u.rows[0]].id)).cloned().collect();
        if invoices.is_empty(){continue;}
        let iu=join(&invoices,&(0..invoices.len()).collect::<Vec<_>>());let bu=join(&selected,&(0..selected.len()).collect::<Vec<_>>());
        if iu.cents==bu.cents {admit(s,"tax",&iu,&bu,"沿用收入整凭证组合核对税额");}
    }
}
fn pairs(s:&mut Review,d:&str,iv:&[Unit],bk:&[Unit],budget:&mut Search,stage:&str) {
    let iv:Vec<_>=iv.iter().filter(|u|free(s,u,d)).cloned().collect();let bk:Vec<_>=bk.iter().filter(|u|free(s,u,d)).cloned().collect();
    let mut amounts:BTreeMap<i64,Vec<(usize,usize)>>=BTreeMap::new();
    for a in 0..iv.len(){for b in a+1..iv.len(){if !budget.tick(){return;}amounts.entry(iv[a].cents+iv[b].cents).or_default().push((a,b));}}
    let mut candidates=vec![];
    for a in 0..bk.len(){for b in a+1..bk.len(){if !budget.tick(){return;}if let Some(xs)=amounts.get(&(bk[a].cents+bk[b].cents)) {
        for (i,j) in xs {if !budget.tick(){break;}let iu=join(&iv,&[*i,*j]);let bu=join(&bk,&[a,b]);if iu.cents!=0 {candidates.push((std::cmp::Reverse(score(s,&iu,&bu)),a,b,*i,*j));}}
    }}}
    candidates.sort();for (_,a,b,i,j) in candidates {admit(s,d,&join(&iv,&[i,j]),&join(&bk,&[a,b]),stage);}
}
fn ledger_units(s:&Review,dim:&str)->Vec<Unit>{
        let mut map:BTreeMap<String,Vec<usize>>=BTreeMap::new();for (i,e) in s.entries.iter().enumerate().filter(|(_,e)|e.side==dim && e.excluded.is_empty()){
            if free(s,&Unit{rows:vec![i],cents:e.cents},dim){map.entry(voucher(e)).or_default().push(i);}
        }
        let mut bk:Vec<_>=map.into_values().map(|rows|Unit{cents:rows.iter().map(|i|s.entries[*i].cents).sum(),rows}).collect();bk.sort_by_key(|u|u.rows[0]);bk
}
fn component_ledger_units(s:&Review,dim:&str,ids:&HashSet<String>)->Vec<Unit>{
    let mut map:BTreeMap<String,Vec<usize>>=BTreeMap::new();
    for (i,e) in s.entries.iter().enumerate().filter(|(_,e)|e.side==dim&&e.excluded.is_empty()&&ids.contains(&e.id)){
        if free(s,&Unit{rows:vec![i],cents:value(e,dim)},dim){map.entry(voucher(e)).or_default().push(i);}
    }
    let mut units:Vec<_>=map.into_values().map(|rows|Unit{cents:rows.iter().map(|i|value(&s.entries[*i],dim)).sum(),rows}).collect();
    units.sort_by_key(|u|u.rows[0]);units
}
fn component_ledger_lines(s:&Review,dim:&str,ids:&HashSet<String>)->Vec<Unit>{
    s.entries.iter().enumerate().filter(|(_,e)|e.side==dim&&e.excluded.is_empty()&&ids.contains(&e.id)).map(|(i,e)|Unit{rows:vec![i],cents:value(e,dim)}).filter(|u|free(s,u,dim)).collect()
}
fn local_auto(g:&Group,d:&str)->bool {
    g.dimension==d&&g.status=="confirmed"&&g.origin=="local_auto"&&!g.invoice_ids.is_empty()&&!g.ledger_ids.is_empty()
}
fn business_link(a:&Entry,b:&Entry,d:&str)->bool {
    if a.side==b.side||a.excluded!=""||b.excluded!=""||value(a,d)!=value(b,d){return false;}
    let same_party=!a.party.is_empty()&&!b.party.is_empty()&&affinity(&a.party,&b.party)>0;
    let ap=project(a);let bp=project(b);
    let same_project=!ap.is_empty()&&!bp.is_empty()&&(ap==bp||ap.contains(&bp)||bp.contains(&ap));
    same_party||same_project
}
fn component_unmatched(s:&Review,d:&str,ids:&HashSet<String>)->usize {
    s.entries.iter().filter(|e|ids.contains(&e.id)&&e.excluded.is_empty()&&(e.side==d||e.side=="invoice")&&!s.groups.iter().any(|g|g.dimension==d&&g.status=="confirmed"&&(g.invoice_ids.contains(&e.id)||g.ledger_ids.contains(&e.id)))).count()
}
fn collect_conflict_component(s:&Review,d:&str)->(HashSet<String>,HashSet<String>) {
    const MAX_GROUPS:usize=96;const MAX_ROWS:usize=256;
    let free_entries:Vec<_>=s.entries.iter().enumerate().filter(|(idx,e)|e.excluded.is_empty()&&(e.side==d||e.side=="invoice")&&free(s,&Unit{rows:vec![*idx],cents:value(e,d)},d)).map(|(_,e)|e).collect();
    let mut ids=HashSet::new();
    for e in free_entries {
        let linked=s.groups.iter().filter(|g|local_auto(g,d)).any(|g|g.invoice_ids.iter().chain(g.ledger_ids.iter()).filter_map(|id|s.entries.iter().find(|x|x.id==*id)).any(|other|business_link(e,other,d)));
        if linked{ids.insert(e.id.clone());}
    }
    let mut groups=HashSet::new();
    loop {
        let snapshot=ids.clone();let mut changed=false;
        for g in s.groups.iter().filter(|g|local_auto(g,d)) {
            if groups.contains(&g.id){continue;}
            let gentries:Vec<_>=g.invoice_ids.iter().chain(g.ledger_ids.iter()).filter_map(|id|s.entries.iter().find(|e|e.id==*id)).collect();
            let related=gentries.iter().any(|ge|snapshot.iter().any(|id|s.entries.iter().find(|e|e.id==*id).is_some_and(|ce|business_link(ge,ce,d))));
            if !related{continue;}
            if groups.len()>=MAX_GROUPS||ids.len()+g.invoice_ids.len()+g.ledger_ids.len()>MAX_ROWS{return (HashSet::new(),HashSet::new());}
            groups.insert(g.id.clone());
            for id in g.invoice_ids.iter().chain(g.ledger_ids.iter()){if ids.insert(id.clone()){changed=true;}}
        }
        if !changed{break;}
    }
    (groups,ids)
}
fn residual_party_balance(s:&mut Review,d:&str,ids:&HashSet<String>)->usize {
    let mut invoices:BTreeMap<String,Vec<usize>>=BTreeMap::new();let mut books:BTreeMap<String,Vec<usize>>=BTreeMap::new();
    for (i,e) in s.entries.iter().enumerate().filter(|(_,e)|ids.contains(&e.id)&&e.excluded.is_empty()&&(e.side=="invoice"||e.side==d)) {
        if !free(s,&Unit{rows:vec![i],cents:value(e,d)},d){continue;}
        let key=name(&e.party);if key.is_empty(){continue;}
        if e.side=="invoice"{invoices.entry(key).or_default().push(i)}else{books.entry(key).or_default().push(i)}
    }
    let mut added=0;
    for (key,ir) in invoices {
        let Some(br)=books.get(&key) else{continue};
        let iu=Unit{rows:ir.clone(),cents:ir.iter().map(|i|value(&s.entries[*i],d)).sum()};
        let bu=Unit{rows:br.clone(),cents:br.iter().map(|i|value(&s.entries[*i],d)).sum()};
        if iu.cents==0||iu.cents!=bu.cents{continue;}
        if admit(s,d,&iu,&bu,"局部冲突重排：同客商剩余记录整体精确回配"){added+=1;}
    }
    added
}
fn rebalance_component(s:&mut Review,d:&str,ids:&HashSet<String>)->(usize,bool) {
    let iv:Vec<_>=s.entries.iter().enumerate().filter(|(_,e)|ids.contains(&e.id)&&e.side=="invoice"&&e.excluded.is_empty()).map(|(i,e)|Unit{rows:vec![i],cents:value(e,d)}).collect();
    let lines=component_ledger_lines(s,d,ids);let bk=component_ledger_units(s,d,ids);if iv.is_empty()||lines.is_empty(){return (0,false);}
    let mut budget=Search{left:500_000,limited:false};let mut limited=false;
    singles(s,d,&iv,&lines,"局部冲突重排：精确金额与业务证据匹配");
    limited|=project_batches(s,d,&iv,&bk);limited|=coherent_combinations(s,d,&iv,&bk,&mut budget);
    limited|=coherent_combinations(s,d,&iv,&lines,&mut budget);
    let remaining_lines=component_ledger_lines(s,d,ids);
    one_many(s,d,&iv,&remaining_lines,false,&mut budget,"局部冲突重排：金额兜底回配");
    pairs(s,d,&iv,&remaining_lines,&mut budget,"局部冲突重排：金额兜底组合");
    let added=residual_party_balance(s,d,ids);
    limited|=budget.limited;(added,limited)
}
fn rebalance_local_conflicts(s:&mut Review,d:&str)->(usize,bool) {
    let (selected,ids)=collect_conflict_component(s,d);if selected.is_empty(){return (0,false);}
    let old_groups=s.groups.clone();let old_unmatched=component_unmatched(s,d,&ids);
    s.groups.retain(|g|!selected.contains(&g.id));
    let (_added,limited)=rebalance_component(s,d,&ids);let new_unmatched=component_unmatched(s,d,&ids);
    if new_unmatched>=old_unmatched {s.groups=old_groups;(0,false)}else{(selected.len(),limited)}
}
pub(super) fn apply(s:&mut Review) {
    let dimensions = ["income", "tax"];
    apply_dimensions(s, &dimensions, true);
}

pub(super) fn apply_dimensions(s: &mut Review, dimensions: &[&str], rebalance: bool) {
    let before=s.groups.len();let mut limited=false;
    // A recorded negative voucher must get a chance to match its red invoice
    // before either side is cancelled away. Otherwise a zero monthly net can
    // hide unrelated positive entries left behind by the cancellation.
    for &dim in dimensions {
        offset_ledger_pairs(s,dim,true);
        let iv:Vec<_>=s.entries.iter().enumerate().filter(|(_,e)|e.side=="invoice"&&e.excluded.is_empty()&&value(e,dim)<0).map(|(i,e)|Unit{rows:vec![i],cents:value(e,dim)}).collect();
        let bk:Vec<_>=ledger_units(s,dim).into_iter().filter(|u|u.cents<0).collect();
        let mut budget=Search{left:200_000,limited:false};
        limited|=coherent_combinations(s,dim,&iv,&bk,&mut budget);
        singles(s,dim,&iv,&bk,"负数凭证对应红字发票");limited|=budget.limited;
    }
    offset_invoices(s, dimensions);
    for &dim in dimensions {
        let iv:Vec<_>=s.entries.iter().enumerate().filter(|(_,e)|e.side=="invoice" && e.excluded.is_empty() && (dim!="tax"||e.tax!=0)).map(|(i,e)|Unit{rows:vec![i],cents:value(e,dim)}).collect();
        let bk=ledger_units(s,dim);
        let mut budget=Search{left:3_000_000,limited:false};
        if dim=="tax"{reuse_income_for_tax(s,&iv,&bk);}
        limited|=project_batches(s,dim,&iv,&bk);
        limited|=coherent_combinations(s,dim,&iv,&bk,&mut budget);
        singles(s,dim,&iv,&bk,"整凭证对单票");one_many(s,dim,&iv,&bk,false,&mut budget,"整凭证对多票");limited|=large_vouchers(s,dim,&iv,&bk);one_many(s,dim,&iv,&bk,true,&mut budget,"多凭证对单票");pairs(s,dim,&iv,&bk,&mut budget,"多凭证对多票");
        for whole in &bk {
            let rows:Vec<_>=whole.rows.iter().map(|i|Unit{rows:vec![*i],cents:s.entries[*i].cents}).filter(|u|free(s,u,dim)).collect();if rows.is_empty(){continue;}
            limited|=project_batches(s,dim,&iv,&rows);
            limited|=coherent_combinations(s,dim,&iv,&rows,&mut budget);
            singles(s,dim,&iv,&rows,"凭证剩余分录对单票");one_many(s,dim,&iv,&rows,false,&mut budget,"凭证剩余分录对多票");limited|=large_vouchers(s,dim,&iv,&rows);one_many(s,dim,&iv,&rows,true,&mut budget,"同凭证剩余分录组合");pairs(s,dim,&iv,&rows,&mut budget,"同凭证剩余分录对多票");
        }
        for whole in &bk {if whole.cents==0 && whole.rows.len()>1 && free(s,whole,dim) {
            let g=Group{id:uuid::Uuid::new_v4().to_string(),dimension:dim.into(),invoice_ids:vec![],ledger_ids:whole.rows.iter().map(|i|s.entries[*i].id.clone()).collect(),status:"confirmed".into(),origin:"ledger_offset".into(),reason:"同月同凭证全部有效分录正负合计为零，账内冲销，无需另外开票；原始行完整保留。".into()};if check_ledger_offset(s,&g).is_ok(){s.groups.push(g);}
        }}
        // Cross-voucher reversals are a fallback: signed red/blue invoices may
        // already explain both ledger entries and must get the first chance.
        offset_ledger_pairs(s,dim,false);limited|=budget.limited;
        if rebalance && dim=="income" {
            let (released,hit)=rebalance_local_conflicts(s,dim);limited|=hit;
            if released>0{s.notices.push(format!("本地金额规则：局部冲突重排释放并重新核对{}个自动组；仅重排未人工确认记录，仍无法建立合理对应的记录继续保留未匹配。",released));}
        }
    }
    net_remaining_invoices(s, dimensions);
    s.notices.push(format!("本地金额规则：新增自动通过{}组；整凭证优先，同客商或项目的完整组合优先于跨项目凑数；先对应负数凭证与红字票，再处理剩余正负抵销。名称和日期不阻断后续金额匹配，可撤销。",s.groups.len()-before));
    if limited{s.notices.push("本地组合搜索达到部分预算：小组合4至6项，整凭证批量同号发票最多96张/80万搜索节点，多对多搜索2个单元对2个单元；单凭证可含多行。未找到的记录完整保留，未将全月总额相同当作逐笔匹配。".into());}
}
fn reversal_pair(a:&Entry,b:&Entry)->bool {
    a.cents!=0 && a.cents.checked_add(b.cents)==Some(0) && a.side==b.side && a.excluded.is_empty()&&b.excluded.is_empty()
    && a.account==b.account && (voucher(a)==voucher(b) || (!a.party.is_empty()&&affinity(&a.party,&b.party)>0&&!a.project.is_empty()&&name(&a.project)==name(&b.project)))
}
fn offset_ledger_pairs(s:&mut Review,d:&str,same_voucher_only:bool){
    let mut choices=vec![];
    for (a,x) in s.entries.iter().enumerate().filter(|(_,e)|e.side==d&&e.cents>0&&e.excluded.is_empty()) {
        for (b,y) in s.entries.iter().enumerate().filter(|(_,e)|e.side==d&&e.cents<0&&e.excluded.is_empty()) {
            if reversal_pair(x,y)&&(!same_voucher_only||voucher(x)==voucher(y)){choices.push((voucher(x)!=voucher(y),std::cmp::Reverse(affinity(&x.party,&y.party)),a,b));}
        }
    }
    choices.sort();for (_,_,a,b) in choices {
        let g=Group{id:uuid::Uuid::new_v4().to_string(),dimension:d.into(),invoice_ids:vec![],ledger_ids:vec![s.entries[a].id.clone(),s.entries[b].id.clone()],status:"confirmed".into(),origin:"ledger_offset".into(),reason:"账内正负等额冲销：同凭证优先，跨凭证须同客商及同项目；原始正负金额和来源行保留。".into()};
        if check_ledger_offset(s,&g).is_ok(){s.groups.push(g);}
    }
}
pub(super) fn check_ledger_offset(s:&Review,g:&Group)->Result<(),String>{
    if !matches!(g.dimension.as_str(),"income"|"tax")||!g.invoice_ids.is_empty()||g.ledger_ids.len()<2||g.ledger_ids.len()>200{return Err("账内冲销结构无效".into());}
    let rows:Vec<_>=g.ledger_ids.iter().map(|id|s.entries.iter().find(|e|e.id==*id).ok_or("账内冲销行不存在")).collect::<Result<_,_>>()?;
    let key=voucher(rows[0]);let whole:HashSet<_>=s.entries.iter().filter(|e|e.side==g.dimension&&e.excluded.is_empty()&&voucher(e)==key).map(|e|&e.id).collect();
    if rows.iter().any(|e|e.side!=g.dimension||!e.excluded.is_empty())||g.ledger_ids.iter().collect::<HashSet<_>>().len()!=rows.len(){return Err("账内冲销来源无效或重复".into());}
    let pair=rows.len()==2&&reversal_pair(rows[0],rows[1]);
    let complete=whole==g.ledger_ids.iter().collect()&&whole.len()==rows.len()&&rows.iter().map(|e|e.cents).sum::<i64>()==0&&rows.iter().any(|e|e.cents>0)&&rows.iter().any(|e|e.cents<0);
    if !pair&&!complete{return Err("账内冲销须同凭证净额为零，或同客商同项目正负等额".into());}
    if s.groups.iter().any(|h|h.id!=g.id&&h.dimension==g.dimension&&h.status=="confirmed"&&h.ledger_ids.iter().any(|id|g.ledger_ids.contains(id))){return Err("账内冲销分录已使用".into());}Ok(())
}
pub(super) fn check_offset(s:&Review,g:&Group)->Result<(),String> {
    if !matches!(g.dimension.as_str(),"income"|"tax")||!g.ledger_ids.is_empty()||g.invoice_ids.len()<2||g.invoice_ids.len()>200{return Err("红蓝对冲结构无效".into());}
    let mut rows=vec![];let mut seen=HashSet::new();
    for id in &g.invoice_ids {
        if !seen.insert(id){return Err("红蓝对冲重复记录".into());}
        let e=s.entries.iter().find(|e|e.id==*id).ok_or("红蓝对冲记录不存在")?;
        if e.side!="invoice"||!e.excluded.is_empty()||(g.dimension=="tax"&&e.tax==0){return Err("红蓝对冲来源无效".into());}
        if s.groups.iter().any(|h|h.id!=g.id&&h.dimension==g.dimension&&h.status=="confirmed"&&h.invoice_ids.contains(id)){return Err("发票已被使用".into());}rows.push(e);
    }
    let blue:Vec<_>=rows.iter().filter(|e|e.cents>0).collect();
    if g.origin=="invoice_netting" {
        if rows.len()!=2||blue.len()!=1||rows.iter().map(|e|e.cents).sum::<i64>()!=0||rows.iter().map(|e|e.tax).sum::<i64>()!=0{return Err("剩余票内抵销须两张正负发票金额和税额分别相抵".into());}
        // The fallback is unambiguous within the unused amount/tax pair. It is
        // an amount reconciliation, never a fabricated original-invoice link.
        for row in &rows {
            let candidates=s.entries.iter().filter(|e|e.side=="invoice"&&e.excluded.is_empty()&&e.cents==row.cents&&e.tax==row.tax&&!s.groups.iter().any(|h|h.id!=g.id&&h.dimension==g.dimension&&h.status=="confirmed"&&h.invoice_ids.contains(&e.id))).count();
            if candidates!=1{return Err("剩余正负发票存在多个同额候选，保留待核实".into());}
        }
        return Ok(());
    }
    if blue.len()!=1||rows.iter().any(|e|e.cents<=0&&(e.cents==0||e.red_ref!=blue[0].voucher))||rows.iter().map(|e|e.cents).sum::<i64>()!=0||rows.iter().map(|e|e.tax).sum::<i64>()!=0{return Err("缺少明确原票号及价税全额冲销等式".into());}
    Ok(())
}
fn offset_invoices(s:&mut Review, dimensions: &[&str]) {
    let entries=s.entries.clone();
    for blue in entries.iter().filter(|e|e.side=="invoice"&&e.excluded.is_empty()&&e.cents>0) {
        let mut ids=vec![blue.id.clone()];ids.extend(entries.iter().filter(|e|e.side=="invoice"&&e.excluded.is_empty()&&e.cents<0&&e.red_ref==blue.voucher).map(|e|e.id.clone()));
        if ids.len()<2{continue;}
        for &dim in dimensions {let g=Group{id:uuid::Uuid::new_v4().to_string(),dimension:dim.into(),invoice_ids:ids.clone(),ledger_ids:vec![],status:"confirmed".into(),origin:"invoice_offset".into(),reason:"原票号明确对应，红蓝发票不含税金额及税额均全额冲销为零；原行保留，无需重复对应账套收入。".into()};if check_offset(s,&g).is_ok(){s.groups.push(g);}}
    }
}
fn net_remaining_invoices(s:&mut Review, dimensions: &[&str]){
    let rows=s.entries.clone();
    for blue in rows.iter().filter(|e|e.side=="invoice"&&e.cents>0&&e.excluded.is_empty()) {
        for red in rows.iter().filter(|e|e.side=="invoice"&&e.cents==-blue.cents&&e.tax==-blue.tax&&e.excluded.is_empty()) {
            for &d in dimensions {
                let g=Group{id:uuid::Uuid::new_v4().to_string(),dimension:d.into(),invoice_ids:vec![blue.id.clone(),red.id.clone()],ledger_ids:vec![],status:"confirmed".into(),origin:"invoice_netting".into(),reason:"本期剩余发票仅有这一对正负同额候选，不含税金额、税额分别相抵为零，按金额口径通过。此组为票内金额抵销，不认定两票存在直接红冲关系；原蓝票号码、购方和原始行完整保留。".into()};
                if check_offset(s,&g).is_ok(){s.groups.push(g);}
            }
        }
    }
}
#[derive(Clone,Debug,Serialize,Deserialize,Default)]
pub struct Subject {pub dimension:String,pub name:String,pub invoice_cents:i64,pub book_cents:i64,pub invoice_count:usize,pub book_count:usize}
pub(super) fn search_invoices(s:&Review,d:&str,ledger_ids:&[String],invoice_ids:&[String])->Result<serde_json::Value,String>{
    if !matches!(d,"income"|"tax")||ledger_ids.is_empty()||ledger_ids.len()>200||invoice_ids.len()>200{return Err("维度或搜索范围无效".into());}
    let locate=|ids:&[String],side:&str|->Result<Vec<usize>,String>{let mut seen=HashSet::new();ids.iter().map(|id|{
        if !seen.insert(id){return Err("搜索包含重复ID".into());}
        s.entries.iter().position(|e|e.id==*id&&e.side==side&&e.excluded.is_empty()).ok_or("搜索ID不存在或来源不符".into())
    }).collect()};
    let rows=locate(ledger_ids,d)?;let target=Unit{cents:rows.iter().map(|i|s.entries[*i].cents).sum(),rows};if !free(s,&target,d){return Err("目标账套行已核销".into());}
    let indices=if invoice_ids.is_empty(){s.entries.iter().enumerate().filter(|(_,e)|e.side=="invoice"&&e.excluded.is_empty()).map(|(i,_)|i).collect()}else{locate(invoice_ids,"invoice")?};
    let pool:Vec<_>=indices.into_iter().map(|i|Unit{rows:vec![i],cents:value(&s.entries[i],d)}).filter(|u|(d!="tax"||u.cents!=0)&&free(s,u,d)).collect();
    let mut budget=Search{left:100_000,limited:false};
    let mut found=None;
    // Whole supplied scope first: lets the model identify project evidence and
    // delegates the exact many-invoice equation to the program.
    if !pool.is_empty()&&pool.len()<=200&&pool.iter().map(|u|u.cents).sum::<i64>()==target.cents {found=Some(join(&pool,&(0..pool.len()).collect::<Vec<_>>()));}
    if found.is_none(){found=subset(s,&pool,&target,&mut budget);}
    if found.is_none(){let (large,hit)=large_subset(s,&pool,&target);found=large;budget.limited|=hit;}
    Ok(match found {Some(u)=>serde_json::json!({"found":true,"dimension":d,"invoice_ids":u.rows.iter().map(|i|&s.entries[*i].id).collect::<Vec<_>>(),"ledger_ids":ledger_ids,"invoice_cents":u.cents,"ledger_cents":target.cents,"saved":false}),None=>serde_json::json!({"found":false,"search_limited":budget.limited,"saved":false})})
}
#[cfg(test)]
mod tests {
    use super::*;use super::super::tests::{e,session};
    #[test] fn whole_voucher_beats_individual_line_match(){
        let mut a=e("b1","income",60,0);a.voucher="v".into();let mut b=e("b2","income",40,0);b.voucher="v".into();let mut s=session(vec![e("i1","invoice",60,0),e("i2","invoice",100,0),a,b]);apply(&mut s);assert_eq!(s.groups.len(),1);assert_eq!(s.groups[0].invoice_ids,vec!["i2"]);assert_eq!(s.groups[0].ledger_ids.len(),2);
    }
    #[test] fn same_amount_prefers_full_name_then_abbreviation_without_gating(){
        for party in ["安徽工业大学","安工大"] {let mut i=e("i1","invoice",100,0);i.party="无关公司".into();let mut j=e("i2","invoice",100,0);j.party=party.into();let mut b=e("b","income",100,0);b.party="安徽工业大学".into();let mut s=session(vec![i,j,b]);apply(&mut s);assert_eq!(s.groups[0].invoice_ids,vec!["i2"]);}
        let mut b=e("b","income",100,0);b.party.clear();let mut s=session(vec![e("i","invoice",100,0),b]);apply(&mut s);assert_eq!(s.groups.len(),1);
    }
    #[test] fn signed_red_blue_and_zero_net_voucher_keep_source_facts(){
        let mut i=e("i","invoice",100,6);i.cells.push("全额冲红".into());let red=e("r","invoice",-100,-6);let mut a=e("a","income",100,0);a.voucher="v".into();let mut b=e("b","income",-100,0);b.voucher="v".into();let mut s=session(vec![i,red,a,b]);let before=serde_json::to_value(&s.entries).unwrap();apply(&mut s);assert_eq!(s.groups[0].origin,"ledger_offset");assert_eq!(s.groups[0].ledger_ids.len(),2);assert_eq!(s.groups.iter().filter(|g|g.origin=="invoice_netting").count(),2);assert!(!s.groups.iter().any(|g|g.origin=="invoice_offset"));assert_eq!(before,serde_json::to_value(&s.entries).unwrap());
    }
    #[test] fn voucher_scope_and_bounded_search(){
        let mut a=e("a","income",60,0);a.voucher="v".into();let mut b=a.clone();b.id="b".into();b.date="2026-08-01".into();assert_ne!(voucher(&a),voucher(&b));let s=session(vec![e("i","invoice",100,0)]);let u=Unit{rows:vec![0],cents:100};let mut budget=Search{left:0,limited:false};assert!(subset(&s,&[u.clone()],&u,&mut budget).is_none());assert!(budget.limited);
    }
    #[test] fn more_than_six_invoices_can_match_one_voucher(){
        let mut rows:Vec<_>=(0..9).map(|i|e(&format!("i{i}"),"invoice",101+i,0)).collect();rows.push(e("b","income",945,0));let mut s=session(rows);apply(&mut s);assert_eq!(s.groups.len(),1);assert_eq!(s.groups[0].invoice_ids.len(),9);
    }
    #[test] fn only_complete_zero_net_voucher_can_offset_without_invoices(){
        let mut a=e("a","income",100,0);a.voucher="v".into();let mut b=e("b","income",-100,0);b.voucher="v".into();let mut s=session(vec![a,b]);apply(&mut s);assert_eq!(s.groups.len(),1);assert_eq!(s.groups[0].origin,"ledger_offset");let mut bad=s.groups[0].clone();bad.ledger_ids.pop();assert!(check(&s,&bad).is_err());
    }
    #[test] fn tax_prefers_the_same_voucher_as_income_when_tax_amounts_repeat(){
        let mut b1=e("b1","income",100,0);b1.voucher="v1".into();let mut b2=e("b2","income",200,0);b2.voucher="v2".into();
        let mut t2=e("t2","tax",6,0);t2.voucher="v2".into();let mut t1=e("t1","tax",6,0);t1.voucher="v1".into();
        let mut s=session(vec![e("i1","invoice",100,6),e("i2","invoice",200,6),b1,b2,t2,t1]);apply(&mut s);
        assert!(s.groups.iter().any(|g|g.dimension=="tax"&&g.invoice_ids==vec!["i1"]&&g.ledger_ids==vec!["t1"]));
        assert!(s.groups.iter().any(|g|g.dimension=="tax"&&g.invoice_ids==vec!["i2"]&&g.ledger_ids==vec!["t2"]));
    }
    #[test] fn project_batch_is_reserved_before_unrelated_equal_amount_and_subsets(){
        let mut rows=vec![];
        for i in 0..31 {let mut r=e(&format!("i{i}"),"invoice",101+i,0);r.party=format!("购方{i}");r.project.clear();r.summary="蓝海营地餐厅 收款人:张三".into();rows.push(r);}
        let mut unrelated=e("other","income",101,0);unrelated.party="别的公司".into();unrelated.project="红山校园食堂".into();unrelated.summary="红山校园食堂".into();rows.push(unrelated);
        let mut target=e("target","income",3596,0);target.party="项目管理公司".into();target.project="苏州蓝海营地餐厅（快餐）".into();rows.push(target);
        let mut s=session(rows);let before=serde_json::to_value(&s.entries).unwrap();apply(&mut s);
        let g=s.groups.iter().find(|g|g.ledger_ids==vec!["target"]).unwrap();assert_eq!(g.invoice_ids.len(),31);assert!(!s.groups.iter().any(|g|g.ledger_ids.contains(&"other".into())));assert_eq!(before,serde_json::to_value(&s.entries).unwrap());
    }
    #[test] fn reversal_pairs_across_vouchers_do_not_consume_other_projects_or_duplicate_rows(){
        let mut wrong=e("wrong","income",100,0);wrong.project="另一食堂".into();
        let mut a=e("a","income",100,0);a.date="2026-07-01".into();let b=e("b","income",-100,0);
        let mut s=session(vec![wrong,a,b]);let before=serde_json::to_value(&s.entries).unwrap();apply(&mut s);
        let g=s.groups.iter().find(|g|g.origin=="ledger_offset").unwrap().clone();assert_eq!(g.ledger_ids,vec!["a","b"]);
        let mut duplicate=g.clone();duplicate.id="again".into();assert!(check(&s,&duplicate).is_err());
        let mut invalid=g;invalid.id="invalid".into();invalid.ledger_ids=vec!["wrong".into(),"b".into()];s.groups.clear();assert!(check(&s,&invalid).is_err());assert_eq!(before,serde_json::to_value(&s.entries).unwrap());
    }
    #[test] fn ai_calculation_search_preserves_facts_and_rejects_occupied_or_wrong_side_ids(){
        let mut s=session(vec![e("i1","invoice",40,0),e("i2","invoice",60,0),e("b","income",100,0)]);
        let before=serde_json::to_value(&s.entries).unwrap();let result=search_invoices(&s,"income",&["b".into()],&["i1".into(),"i2".into()]).unwrap();
        assert_eq!(result["invoice_cents"],100);assert_eq!(result["invoice_ids"].as_array().unwrap().len(),2);assert_eq!(before,serde_json::to_value(&s.entries).unwrap());assert!(s.groups.is_empty());
        assert!(search_invoices(&s,"income",&["i1".into()],&[]).is_err());apply(&mut s);assert!(search_invoices(&s,"income",&["b".into()],&[]).is_err());
    }
    #[test] fn longer_coherent_voucher_batch_beats_shorter_foreign_amount_equation(){
        let mut rows=vec![];
        for (id,amount,party) in [("x1",1300,"甲大学"),("x2",310,"甲大学"),("x3",200,"甲大学"),("x4",310,"甲大学"),("trap",1500,"乙大学"),("b",2120,"甲大学"),("other",1500,"乙大学")] {
            let mut r=e(id,if id=="b"||id=="other"{"income"}else{"invoice"},amount,0);r.party=party.into();r.project.clear();rows.push(r);
        }
        let mut s=session(rows);apply(&mut s);
        let batch=s.groups.iter().find(|g|g.ledger_ids==vec!["b"]).unwrap();assert_eq!(batch.invoice_ids.len(),4);assert!(!batch.invoice_ids.contains(&"trap".into()));
        assert!(s.groups.iter().any(|g|g.ledger_ids==vec!["other"]&&g.invoice_ids==vec!["trap"]));
    }
    #[test] fn negative_vouchers_match_red_invoice_before_unrelated_positive_padding(){
        let mut rows=vec![e("red","invoice",-1475,0),e("other-invoice","invoice",250,0),e("b1","income",-1225,0),e("b2","income",-250,0),e("other-book","income",250,0)];
        for r in &mut rows {if r.id.starts_with("other"){r.party="别的大学".into();r.project="别处食堂".into();}}
        let mut s=session(rows);apply(&mut s);let g=s.groups.iter().find(|g|g.invoice_ids==vec!["red"]).unwrap();assert_eq!(g.ledger_ids.len(),2);assert!(!g.invoice_ids.contains(&"other-invoice".into()));
    }
    #[test] fn signed_invoice_matches_come_before_cross_voucher_ledger_offsets(){
        let mut red=e("red","invoice",-2700,-162);red.red_ref="outside-month".into();
        let mut s=session(vec![e("blue","invoice",2700,162),red,e("plus","income",2700,0),e("minus","income",-2700,0)]);apply(&mut s);
        assert!(s.groups.iter().any(|g|g.invoice_ids==vec!["red"]&&g.ledger_ids==vec!["minus"]));assert!(s.groups.iter().any(|g|g.invoice_ids==vec!["blue"]&&g.ledger_ids==vec!["plus"]));
        assert!(!s.groups.iter().any(|g|g.origin=="ledger_offset"));
    }
    #[test] fn residual_invoice_netting_requires_unique_amount_and_tax_and_keeps_red_reference(){
        let mut red=e("red","invoice",-500,-30);red.red_ref="prior-month".into();red.party="购方甲".into();let mut blue=e("blue","invoice",500,30);blue.party="购方乙".into();
        let mut s=session(vec![blue.clone(),red.clone()]);let before=serde_json::to_value(&s.entries).unwrap();apply(&mut s);assert_eq!(s.groups.len(),2);assert!(s.groups.iter().all(|g|g.origin=="invoice_netting"));assert_eq!(before,serde_json::to_value(&s.entries).unwrap());
        let mut other=blue.clone();other.id="duplicate".into();let mut duplicate=session(vec![blue.clone(),red.clone(),other]);apply(&mut duplicate);assert!(duplicate.groups.is_empty());
        blue.tax=29;let mut unequal=session(vec![blue,red]);apply(&mut unequal);assert!(unequal.groups.is_empty());
    }
}
