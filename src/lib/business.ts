export const LOCAL = '本机项目库'
export const SHARED = '全局共享'
export const kinds = ['项目简称','客商简称','开票客商','付款单位','收款单位','供应商','服务商','代付单位','关联客商','打印模板']
export type Link = { scope:string; kind:string; name:string; other:string; confirmed:boolean; source:string; count?:number; latest?:string; examples?:string[] }
export type Library = { rows:Link[]; warnings:string[]; events:string[][] }
export const empty:Library = { rows:[], warnings:[], events:[] }
export const norm = (s:string) => s.normalize('NFKC').toLowerCase().replace(/[\s·_（()）【】\[\]「」\-，,]/gu,'')
export function scoped(rows:Link[], scope:string) {
  return rows.filter(r => !scope || r.scope===scope || r.scope===SHARED)
}
export function conflicts(rows:Link[]) {
  const byAlias = new Map<string,Set<string>>()
  for(const r of rows) {
    const k=(r.kind.endsWith('简称')||r.kind==='打印模板'?r.kind:'客商')+norm(r.other)
    const targets=byAlias.get(k)??new Set()
    targets.add(norm(r.name))
    byAlias.set(k,targets)
  }
  return (r:Link)=>(byAlias.get((r.kind.endsWith('简称')||r.kind==='打印模板'?r.kind:'客商')+norm(r.other))?.size??0)>1
}

// Expand only equivalent names. Do not traverse unrelated projects through shared suppliers.
export function queryLinks(rows:Link[], query:string){
  const q=norm(query)
  if(!q)return rows
  const hit=(s:string)=>norm(s).includes(q)||(norm(s).length>=3 && q.includes(norm(s)))
  const linked=new Map<string,Set<string>>()
  const key=(kind:string,name:string)=>kind==='项目简称'?'项目/'+base(name):'客商/'+norm(name)
  for(const r of rows) if(r.kind.endsWith('简称')&&(hit(r.name)||hit(r.other))) {
    for(const name of [r.name,r.other]){
      const id=key(r.kind,name)
      const scopes=linked.get(id)??new Set<string>()
      scopes.add(r.scope); linked.set(id,scopes)
    }
  }
  return rows.filter(r=>{
    if(hit(r.name)||hit(r.other))return true
    if(r.kind==='打印模板')return false
    const within=(kind:string,name:string)=>{
      const scopes=linked.get(key(kind,name))
      return scopes && (scopes.has(r.scope)||scopes.has(SHARED)||r.scope===SHARED)
    }
    return within(r.kind==='客商简称'?r.kind:'项目简称',r.name)||
      within(r.kind==='项目简称'?r.kind:'客商简称',r.other)
  })
}
export function projectList(text:string){
  const result:string[]=[]
  const seen=new Set<string>()
  for (const line of text.split(/\r?\n/)){
    const fields=line.trim().split('\t')
    const p=(fields.length>1 && /^(\d+|序号)$/.test(fields[0])?fields[1]:fields[0]).replace(/^\d{1,4}[、.．)）]\s*/,'').trim()
    if(!p||/^(项目名称|项目全称|项目)$/.test(p)||seen.has(norm(p)))continue
    seen.add(norm(p));result.push(p)
  }
  return result
}
const base=(s:string)=>norm(s).replace(/项目$/,'')
export function keyword(s:string){
  return s.replace(/\.[^.]+$/,'').replace(/20\d{2}年?\s*[-._/]?\d{1,2}月?|\d{1,2}月份?/g,'')
    .replace(/(修改版|最新版|最终版|修订版|报表|回单|结算单|申请表|汇总表|财务表|对账单|发票|附件|明细表|项目|月报|付款单|副本|版本|[vV]\d+|[（）()_\-\s]|\d+$)/g,'').trim()
}
// Split document labels away from names. Keep boundaries so an abbreviation
// cannot be assembled out of different projects on a combined statement.
const paperwork = /考勤表?|水电费|开票|核算表?|收支表?|项目名称|物业服务费?|物业管理费?|保洁服务费?|服务费|工资发放|工资表?|费用|收款|付款|申请表?|审批表?|明细表?|报销|清单|合同|凭证|进度款|结算[单表]?|汇总表?|对账单?|盖章版?|签字版?|打印版?|修订版?|修改版?|最终版?|最新版?|定稿|项目|报表|回单|发票|财务表|附件|月报|副本|月份|年度|第[一二三四]季度/g
function nameParts(file:string){
  const stem=file.replace(/\.[^.]+$/,'').normalize('NFKC')
  const split=stem.replace(/(?:\p{Script=Han}\s+){2,}\p{Script=Han}/gu,word=>word.replace(/\s/g,''))
    .replace(/\d+\s*(?:月份?|年|日|号)?/g,' ').replace(paperwork,' ').replace(/(?<=大|大学|学院|公司|医院)[和与及](?=\p{Script=Han}{3})/gu,' ')
  return [...new Set(split.split(/[^\p{Script=Han}]+/u).filter(p=>p.length>=3))]
}

// A project can include the site or contract as well as the organisation.
// Keep the organisation as a candidate, never silently pick between its sites.
function forms(name:string){
  const compact=base(name).replace(/^\d+[.．、]?/,'')
  const result=new Set([compact])
  const org=compact.match(/^(.+?(?:大学|学院|医院|中学|小学|银行|集团|研究院|有限公司))/)?.[1]
  if(org)result.add(org)
  for(const value of [...result]){
    const core=value.replace(/(?:集团)?(?:股份有限公司|有限责任公司|有限公司|集团)$/,'')
    if(core.length>=3)result.add(core)
    if(value.endsWith('大学'))result.add(value.slice(0,-1))
  }
  return [...result].filter(s=>s.length>=3)
}
function shortFor(short:string,long:string){
  if(short.length<3||short.length>=long.length||short[0]!==long[0]||short.at(-1)!==long.at(-1))return false
  let at=0
  for(const ch of long)if(ch===short[at])at++
  return at===short.length
}
type Guess={project:string;clue:string;full:string}
function inferNames(parts:string[], targets:{project:string;names:string[]}[]){
  const guesses:Guess[]=[]
  for(const part of parts){
    const names=forms(part)
    const campus=part.match(/^(.{2,}大)([东西南北新老]校?区)$/)
    for(const target of targets){
      if(target.names[0]?.[0]!==part[0])continue
      for(const long of target.names){
        // Only truncate at a known site boundary. “安工大厦” is not “安工大”.
        const prefix=campus&&long.endsWith('大')?campus[1]:part
        if(campus&&/[东西南北新老]校?区/.test(target.project)&&!target.project.includes(campus[2]))continue
        if(names.includes(long)||shortFor(prefix,long)){
          guesses.push({project:target.project,clue:prefix,full:target.project})
          break
        }
        if(names.some(n=>shortFor(long,n))){
          guesses.push({project:target.project,clue:long,full:part})
          break
        }
      }
    }
  }
  return guesses
}
export type Match = { instance?:string; position?:number; label?:string; project:string; reason:string; candidates?:string[]; clue?:string; full?:string }
const unmatched=(reason='未匹配',candidates?:string[]):Match=>({project:'',reason,candidates})
export function matcher(projects:string[], rows:Link[], guess=true){
  const aliases=new Map<string,Set<string>>()
  const clients=new Map<string,Set<string>>()
  const links=new Map<string,Set<string>>()
  const add=(m:Map<string,Set<string>>,key:string,v:string)=>{
    if(key.length<2||!v)return
    const values=m.get(key)??new Set<string>(); values.add(v);m.set(key,values)
  }
  for(const r of rows.filter(r=>r.confirmed)){
    if(r.kind==='打印模板')continue
    if(r.kind==='项目简称') add(aliases,base(r.other),base(r.name))
    else if(r.kind==='客商简称')add(clients,norm(r.other),norm(r.name))
    else add(links,norm(r.other),base(r.name))
  }
  const resolve=(x:string)=>aliases.get(x)??new Set([x])
  const lookup=new Map<string,Set<string>>()
  for(const p of projects)for(const key of resolve(base(p)))add(lookup,key,p)
  const tokens=new Map<string,{targets:Set<string>;reason:string;ambiguous:boolean}>()
  const token=(k:string,keys:Set<string>,reason:string,ambiguous=false)=>{
    if(k.length<2)return
    const chosen=new Set<string>()
    for(const key of keys)for(const name of lookup.get(key)??[])chosen.add(name)
    if(!chosen.size)return
    const old=tokens.get(k)
    for(const x of old?.targets??[])chosen.add(x)
    tokens.set(k,{targets:chosen,reason:old?.reason??reason,ambiguous:ambiguous||keys.size>1||!!old?.ambiguous})
  }
  for(const p of projects)token(base(p),resolve(base(p)),'项目名称')
  for(const [a,v] of aliases){token(a,v,'已确认简称');for(const x of v)token(x,new Set([x]),'项目全称')}
  for(const [c,v] of links)token(c,new Set([...v].flatMap(x=>[...resolve(x)])),'客商关联')
  for(const [a,v] of clients)token(a,new Set([...v].flatMap(c=>[...(links.get(c)??[])].flatMap(x=>[...resolve(x)]))),'客商简称',v.size>1)
  // Walk the alias trie once per starting character. Preserve the original
  // dictionary order for tied hints and the existing ambiguity checks.
  type Node={children:Map<string,Node>; index?:number}
  const root:Node={children:new Map()}
  const patterns=[...tokens]
  patterns.forEach(([word],index)=>{
    let node=root
    for(let i=0;i<word.length;i++){
      const ch=word[i]
      if(!node.children.has(ch))node.children.set(ch,{children:new Map()})
      node=node.children.get(ch)!
    }
    node.index=index
  })
  const targets=projects.map(project=>({project,names:forms(project)}))
  return (file:string):Match=>{
    const key=norm(file.replace(/\.[^.]+$/,''))
    const foundKeys=new Set<number>()
    for(let i=0;i<key.length;i++){
      let node:Node|undefined=root
      for(let j=i;j<key.length;j++){
        node=node.children.get(key[j])
        if(!node)break
        if(node.index!=null && !(key[j]==='大' && key[j+1]==='厦'))foundKeys.add(node.index)
      }
    }
    const hits=[...foundKeys].sort((a,b)=>a-b).map(i=>patterns[i])
    const best=hits.filter(([k])=>!hits.some(([long])=>long!==k&&long.includes(k)))
    const candidates=[...new Set(best.flatMap(([,h])=>[...h.targets]))]
    if(candidates.length>1||best.some(([,h])=>h.ambiguous))return unmatched('存在多种对应关系',candidates)
    const exact=best[0]
    const known=exact?{project:candidates[0],reason:exact[1].reason+' · '+exact[0]}:undefined
    if(!guess)return known??unmatched()
    const parts=nameParts(file).filter(part=>!best.some(([k])=>part.includes(k)||k.includes(part)))
    const inferred=inferNames(parts,targets).filter(g=>!aliases.has(g.clue))
    const all=[...new Set([...candidates,...inferred.map(g=>g.project)])]
    if(all.length>1){
      const clues=new Set(inferred.map(g=>g.clue))
      return {...unmatched('简称有歧义 · 请指定项目',all),clue:!exact&&clues.size===1?inferred[0].clue:undefined}
    }
    if(known)return known
    const found=inferred[0]
    if(!found)return unmatched()
    const {project,clue,full}=found
    return {project,reason:'简称推测 · '+clue+' → '+full+' · 请核对',clue,full}
  }
}
export type Named = {path:string;name:string}
export type FileCheck={path:string;digest:string|null;modified:number|null;failed:boolean}
export function month(name:string){
  const hit=name.match(/(?:^|\D)(20\d{2})[年._\-/ ]?(0?[1-9]|1[0-2])(?:月份?|(?=\D|$))/)
  return hit ? hit[1]+'-'+hit[2].padStart(2,'0') : ''
}
export function checkFiles(files:Named[],meta:FileCheck[],expected:string){
  const count=new Map<string,number>()
  const same=new Map<string,Named[]>(),versions=new Map<string,Named[]>()
  const data=new Map(meta.map(m=>[m.path,m]))
  const alerts=new Map<string,string[]>()
  const flag=(f:Named,msg:string)=>alerts.set(f.path,[...(alerts.get(f.path)??[]),msg])
  for(const f of files){
    const info=data.get(f.path)
    if(info?.failed)flag(f,'文件读取异常')
    const m=month(f.name)
    if(m)count.set(m,(count.get(m)??0)+1)
    const key=norm(f.name.replace(/\.[^.]+$/,'').replace(/(?:[-_ ]?(?:\(\d+\)|（\d+）|修改版?|新版|修订版?|最终版?|定稿|副本|最新版|v\d+)\d*)+$/i,''))
    if(key)versions.set(key,[...(versions.get(key)??[]),f])
    if(info?.digest)same.set(info.digest,[...(same.get(info.digest)??[]),f])
  }
  const dated=[...count.values()].reduce((a,b)=>a+b,0)
  const target=expected||[...count].find(([,n])=>n>dated/2)?.[0]||''
  if(target) for(const f of files){
    const date=month(f.name)
    const num=f.name.match(/(?:^|\D)(0?[1-9]|1[0-2])月份?/)?.[1]
    if(date ? date!==target : num && num.padStart(2,'0')!==target.slice(-2))flag(f,'月份 '+(date||num+'月'))
  }
  for(const group of same.values())if(group.length>1)for(const f of group)flag(f,'内容相同 ×'+group.length)
  for(const group of versions.values())if(group.length>1){
    const sorted=group.slice().sort((a,b)=>(data.get(b.path)?.modified??0)-(data.get(a.path)?.modified??0))
    const latest=data.get(sorted[0].path)?.modified
    for(const f of group)if(!data.get(f.path)?.digest||!same.get(data.get(f.path)!.digest!)?.some(x=>x!==f&&group.includes(x))){
      flag(f,latest&&latest!==data.get(sorted[1].path)?.modified&&f===sorted[0]?'疑似多版 · 最近修改':'疑似多版')
    }
  }
  return {alerts,target}
}
export function ordered<T extends Named>(items:T[],projects:string[],matches:Record<string,Match>,priority:string[]){
  const score=(f:T)=>{
    const p=matches[f.path]?.position??projects.indexOf(matches[f.path]?.project)
    const t=priority.findIndex(s=>f.name.includes(s))
    return p<0?Number.MAX_SAFE_INTEGER:p*(priority.length+1)+(t<0?priority.length:t)
  }
  return items.slice().sort((a,b)=>score(a)-score(b))
}
export function movePaths<T extends Named>(items:T[],moving:Set<string>,target:string,after:boolean){
  if(moving.has(target))return items
  const rest=items.filter(i=>!moving.has(i.path)), at=rest.findIndex(f=>f.path===target)
  if(at<0)return items
  rest.splice(at+Number(after),0,...items.filter(i=>moving.has(i.path)))
  return rest
}
