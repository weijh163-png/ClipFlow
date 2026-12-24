import {matcher, month, norm, type Link, type Match, type Named} from './business.ts'

// Preserve each pasted row, including repeated names. The sequence remains
// distinct even if voucher numbers and periods repeat.
export function projectSlots(text:string){
  const lines=text.split(/\r?\n/).filter(l=>l.trim()).map(line=>line.split('\t').map(s=>s.trim()))
  const header=lines[0]??[]
  const nameColumn=header.findIndex(s=>/^(项目名称|项目全称|项目)$/.test(s))
  const values=lines.slice(nameColumn>=0?1:0).flatMap((fields,index)=>{
    const at=nameColumn>=0?nameColumn:fields.length>1 && /^\d+$/.test(fields[0])?1:0
    const name=fields[at]?.replace(/^\d{1,4}[、.．)）]\s*/,'').trim()
    if(!name)return []
    const field=(re:RegExp)=>nameColumn<0?'':fields[header.findIndex(h=>re.test(h))]??''
    const voucher=field(/凭证号|凭证编号|单据号/)
    const period=field(/期间|月份|年月/)
    const account=field(/收款账户|收款账号|银行账号/)
    const amount=field(/金额/)
    const seq=field(/^序号$/)||(at===1&&/^\d+$/.test(fields[0])?fields[0]:'')
    const id=JSON.stringify([index,name,voucher,period,seq])
    return [{id,name,voucher,period,account,amount,seq}]
  })
  const counts=new Map<string,number>(),seen=new Map<string,number>()
  for(const v of values)counts.set(v.name,(counts.get(v.name)??0)+1)
  return values.map((v,position)=>{
    const n=(seen.get(v.name)??0)+1
    seen.set(v.name,n)
    const total=counts.get(v.name)!
    const suffix=[v.voucher,v.period].filter(Boolean).join(' · ')
    return {...v,position,total,label:v.name+(total>1?'（'+n+'/'+total+'）':'')+(suffix?' · '+suffix:'')}
  })
}
export type Slot=ReturnType<typeof projectSlots>[number]
type Item=Named&{error?:string|null;selected?:boolean;digest?:string|null;body?:string}
const stem=(s:string)=>s.normalize('NFKC').replace(/\.(?:pdf|xlsx?|docx?|pptx?|png|jpe?g|tiff?|bmp|gif|webp)$/i,'')
const dates=/(?:20\d\d[年.\-_/ ]?(?:1[012]|0?[1-9])月份?|20\d\d[年.\-_/ ]?(?:1[012]|0?[1-9])(?=\D|$)|20\d\d年|(?:1[012]|0?[1-9])月份?)/g
export const printTemplate=(s:string)=>norm(stem(s).replace(dates,'年月').replace(/\(\d+\)$|副本|签字版|盖章版/g,''))
export const cleanName=(s:string)=>stem(s).replace(dates,'').replace(/^\d+[.、_\- ]+|\(\d+\)$|\(快餐\)|[（(]?快餐[)）]?$/g,'')
  .replace(/收支明细表|收支表|签字版|盖章版|打印版|修订版|最终版|最新版|修改版|项目报表|报表|结算单|申请表|回单|发票|财务表|汇总表|对账单|明细表|项目|月报|付款单|附件|副本|[()_\-.\s]/g,'')
const schools=[
  ['江苏财经职业技术学院','江苏财经','财经职院','财院'],
  ['江苏食品药品职业技术学院','苏食院'],
  ['扬州大学','扬大'],
  ['南通师专','南师商专'],
]
const canonical=(s:string)=>s.replace(/餐饮中心|饮食中心|餐厅/g,'食堂')
  .replace(/([一二三四五六七八九])(?=[层楼])/g,c=>String('一二三四五六七八九'.indexOf(c)+1))
  .replace(/(\d+)楼/g,'$1层')
const digits='一二三四五六七八九'
function profile(s:string){
  let text=canonical(norm(cleanName(s)))
  for(const [name,...aliases] of schools){
    if(text.startsWith(name))break
    const alias=aliases.find(a=>text.startsWith(a))
    if(alias){text=name+text.slice(alias.length);break}
  }
  const subject=text.match(/^(.+?(?:大学|学院|师专|中学|小学|医院|集团|有限公司)|[a-z]{3,}|.{2,4}大(?=[东西南北新老]校区|食堂|$))/)?.[0]??''
  const tail=text.slice(subject.length)
  const floor=tail.match(/第?(\d+)层/)?.[1]??''
  const campus=tail.match(/(.{1,10}?)校区/)?.[1]??''
  const core=tail.replace(/第?\d+层/,'').replace(campus+'校区','').replace(/学生|食堂|档口/g,'')
    .replace(/第([一二三四五六七八九])$/g,(_,x)=>'第'+(digits.indexOf(x)+1))
  return {text,subject,campus,core,floor}
}
type Profile=ReturnType<typeof profile>
const collator=new Intl.Collator('zh-Hans-u-co-pinyin')
const boundaries=Array.from('阿芭擦搭蛾发噶哈击喀垃妈拿哦啪期然撒塌挖昔压匝')
const initial=(ch:string)=>{
  if(!/\p{Script=Han}/u.test(ch))return ch
  const i=boundaries.findLastIndex(b=>collator.compare(ch,b)>=0)
  return 'abcdefghjklmnopqrstwxyz'[i]??ch
}
const initials=(s:string)=>Array.from(s,initial).join('')
function similarity(a:string,b:string){
  if(!a||!b)return 0
  if(a===b)return 1
  if(Math.max(a.length,b.length)>48)return 0
  if(/^[a-z]{3,}$/.test(a)&&initials(b)===a)return .84
  if(a[0]!==b[0]||Math.min(a.length,b.length)<3)return 0
  let i=0
  for(const c of b)if(c===a[i])i++
  if(i===a.length && a.endsWith('大') && b.endsWith('大学'))return .9
  if(Math.abs(a.length-b.length)>2)return 0
  let prev=Array.from({length:b.length+1},(_,i)=>i)
  let pairs=0
  for(let j=1;j<=a.length;j++){
    const row=[j]
    if(j>1 && b.includes(a.slice(j-2,j)))pairs++
    for(let k=1;k<=b.length;k++)row.push(Math.min(prev[k]+1,row[k-1]+1,prev[k-1]+Number(a[j-1]!==b[k-1])))
    prev=row
  }
  const length=Math.max(a.length,b.length)
  return .6*(1-prev[b.length]/length)+.25*pairs/(length-1)+.15*Number(initials(a)===initials(b))
}

// Rectangular maximum weight assignment. A zero-cost dummy column per file
// allows abstention. Edges with no supporting evidence have zero weight.
export function assign(weights:number[][]){
  const n=weights.length,m=(weights[0]?.length??0)+n
  const u=new Float64Array(n+1),v=new Float64Array(m+1)
  const owner=new Int32Array(m+1),way=new Int32Array(m+1)
  for(let i=1;i<=n;i++){
    owner[0]=i
    let j=0
    const dist=new Float64Array(m+1).fill(Infinity),used=new Uint8Array(m+1)
    do{
      used[j]=1
      const r=owner[j]
      let next=0,delta=Infinity
      for(let k=1;k<=m;k++)if(!used[k]){
        const cost=-(weights[r-1][k-1]??0)-u[r]-v[k]
        if(cost<dist[k]){dist[k]=cost;way[k]=j}
        if(dist[k]<delta){delta=dist[k];next=k}
      }
      for(let k=0;k<=m;k++){
        if(used[k]){u[owner[k]]+=delta;v[k]-=delta}
        else dist[k]-=delta
      }
      j=next
    }while(owner[j])
    do{const k=way[j];owner[j]=owner[k];j=k}while(j)
  }
  const result=Array<number>(n).fill(-1)
  for(let k=1;k<=m;k++)if(owner[k] && weights[owner[k]-1][k-1]>0)result[owner[k]-1]=k-1
  return result
}

type Edge={slot:Slot;score:number;match:Match;generic:boolean}
type Proposal={file:Item;edges:Edge[];base:Match;read:boolean}
const bare=(s:string)=>canonical(norm(s)).replace(/\s/g,'')
const matchCode=(s:string,key:string)=>key && (/^[a-z]*\d+$/.test(key)?
  new RegExp('(?:^|[^a-z0-9])'+key+'(?![a-z0-9])').test(s):s.includes(key))
function conflictsWith(file:Profile,p:Profile){
  if(file.floor&&p.floor&&file.floor!==p.floor)return true
  const sites=[p.campus,p.core].filter(Boolean)
  if(file.campus && p.campus && file.campus!==p.campus)return true
  if(file.core && sites.length && !sites.includes(file.core))return true
  return false
}
function metadata(slot:Slot,file:Item){
  if(!slot.voucher&&!slot.account&&!slot.period&&!slot.amount)return 0
  const text=(file.name+' '+(file.body??'')).normalize('NFKC').toLowerCase()
  const has=(token:string)=>!!token && text.split(/[^a-z0-9.]+/).some(x=>x===token.toLowerCase()||x.split('.')[0]===token.toLowerCase())
  const account=slot.account.replace(/\s/g,'')
  const amount=slot.amount.replace(/[,，￥\s]/g,'')
  const period=month(slot.period)||month(slot.period+'月')
  const sameMonth=period&&period===(month(file.name)||month(file.body??''))
  const money=/^\d+(?:\.\d{1,2})?$/.test(amount) && Number(amount)>0 &&
    text.replace(/[,，]/g,'').match(/\d+(?:\.\d+)?/g)?.some(n=>Number(n)===Number(amount))
  return (has(slot.voucher)?60:0)+(account.length>=6&&has(account)?45:0)+(sameMonth?25:0)+(money?12:0)
}
export function attach(slot:Slot,m:Match):Match {
  return {...m,project:slot.name,instance:slot.id,position:slot.position,label:slot.label}
}

export function printMatcher(slots:Slot[],links:Link[],infer=true){
  const names=[...new Set(slots.map(s=>s.name))]
  const find=matcher(names,links,infer)
  const profiles=slots.map(s=>profile(s.name))
  const templates=links.filter(r=>r.confirmed&&r.kind==='打印模板')
  const aliases=links.filter(r=>r.confirmed&&r.kind==='项目简称')
  function propose(file:Item):Proposal{
    const raw=find(file.name)
    const clue=cleanName(file.name)
    const input=profile(file.name)
    const body=bare(file.body??'')
    const hint=templates.filter(t=>t.other===printTemplate(file.name))
    const memory=new Set(hint.map(t=>t.name))
    const edges:Edge[]=[]
    const base={...raw,project:'',clue:raw.clue||clue}
    const proposal={file,edges,base,read:false}
    if(!slots.length||file.error)return proposal
    const known=raw.project && !raw.reason.includes('推测')
    const ambiguousAlias=raw.reason==='存在多种对应关系'
    const blockedAlias=!raw.project && !raw.candidates && aliases.some(r=>norm(r.other)===norm(clue))
    // A confirmed alias that points outside this selection must not be
    // silently reassigned by a guessed abbreviation.
    const multiSchool=new Set(profiles.filter(p=>p.subject&&input.text.includes(p.subject)).map(p=>p.subject)).size>1
    if(ambiguousAlias||blockedAlias||multiSchool||(/[、与及和]/.test(clue)&&raw.candidates?.length))return proposal
    let conflict=false
    const candidates=profiles.filter(p=>p.subject===input.subject)
    const bodySites=new Set(candidates.filter(p=>matchCode(body,p.core)).map(p=>p.core))
    const bodyFloors=new Set(candidates.filter(p=>p.floor&&new RegExp('(?:^|\\D)'+p.floor+'层').test(body)).map(p=>p.floor))
    const bodyCampuses=new Set(candidates.filter(p=>p.campus&&body.includes(p.campus+'校区')).map(p=>p.campus))
    if(bodySites.size>1 || bodyFloors.size>1 || bodyCampuses.size>1){
      base.reason='PDF 有多个档口或楼层 · 请核对'
      return proposal
    }
    for(const slot of slots){
      const p=profiles[slot.position]
      const direct=raw.project===slot.name
      const same=input.subject && input.subject===p.subject
      const exact=input.text===p.text && !!p.text
      const bodySubject=body && p.subject && body.includes(p.subject)
      const core=!!p.core && input.core===p.core
      const campus=!!p.campus && (input.campus===p.campus||input.core===p.campus)
      const floor=!!p.floor && input.floor===p.floor
      const namedSite=core||campus||floor
      const remembered=memory.size===1 && memory.has(slot.name)
      if(!infer&&!direct)continue
      if(known&&!direct)continue
      if(!infer||known && /已确认|客商|项目全称/.test(raw.reason)){
        if(direct)edges.push({slot,score:120+metadata(slot,file),match:raw,generic:false})
        continue
      }
      if(same && conflictsWith(input,p)){conflict=true;continue}
      if(!same && input.subject && p.subject && conflictsWith(input,p))continue
      if(same && input.core && !p.core && !exact && !namedSite && !direct)continue
      const sim=similarity(input.subject,p.subject)
      const fromBody=!!bodySubject && !input.subject
      const structured=!!same||!!exact||sim>=.8||fromBody
      if(!direct && !structured && !remembered && !(core && !input.subject && input.core.length>=2))continue
      const bodyCore=!!matchCode(body,p.core)
      const bodyCampus=!!p.campus && body.includes(p.campus+'校区')
      const bodyFloor=!!p.floor && new RegExp('(?:^|\\D)'+p.floor+'层').test(body)
      if(same && (bodySites.size===1 && p.core && !bodyCore ||
        bodyFloors.size===1 && p.floor && !bodyFloor ||
        bodyCampuses.size===1 && p.campus && !bodyCampus))continue
      const specific=bodyCore||bodyCampus||bodyFloor
      const aux=metadata(slot,file)
      const generic=!exact&&!namedSite&&!specific&&!aux&&!direct
      const site=exact||core||campus||specific ? 1 : floor ? .75 : .25
      const score=Math.round(45*(direct||exact||fromBody?1:sim)+45*site+10*Number(floor||direct||exact))
        +aux+(remembered?7:0)+(bodyCore?18:0)+(bodyCampus?14:0)+(bodyFloor?12:0)
      const reason=direct?raw.reason:specific||fromBody?'PDF 正文 · '+[bodyCore?p.core:'',bodyCampus?p.campus:'',bodyFloor?p.floor+'层':''].filter(Boolean).join(' '):
        exact||same&&namedSite?'校名与档口匹配':remembered?'历史模板推测 · 请核对':
        same?'同校推测 · 请核对':'名称推测 · 请核对'
      edges.push({slot,score,match:{...base,reason:reason+(aux?' · 凭证或期间等信息吻合':'')},generic})
    }
    // Never let a different site win just because the requested one was absent.
    if(!edges.length && (conflict||raw.project))base.reason='档口、校区或楼层不一致'
    if(edges.length)base.candidates=[...new Set(edges.map(e=>e.slot.name))]
    if(edges.length>1)base.reason='多个候选 · 请核对'
    proposal.read=/\.pdf$/i.test(file.name)&&infer&&(!edges.length||edges.length>1||edges[0].generic||!!hint.length || (!!input.subject && !input.core && !input.campus && !input.floor && !known))
    return proposal
  }
  return propose
}

export function planAssignments(proposals:Proposal[],slots:Slot[],choices:Record<string,Match>={}){
  const result:Record<string,Match>={}
  const occupied=new Set<string>()
  const pending:Proposal[]=[]
  const place=(q:Proposal,e:Edge,reason=e.match.reason)=>{
    result[q.file.path]=attach(e.slot,{...e.match,reason})
    if(q.file.selected!==false)occupied.add(e.slot.id)
  }
  for(const q of proposals){
    const {file,edges,base}=q
    result[file.path]=file.error?{project:'',reason:'文件异常'}:base
    if(file.error)continue
    const chosen=choices[file.path]
    if(chosen && (!chosen.project||slots.some(s=>s.id===chosen.instance))){
      result[file.path]=chosen
      if(chosen.instance && file.selected!==false)occupied.add(chosen.instance)
    }else if(edges.length===1){
      // A project may have a statement AND invoices. Only ambiguous files
      // compete for the remaining slots, not already identified attachments.
      place(q,edges[0])
    }else if(edges.length && file.selected!==false)pending.push(q)
  }
  // Identical attachments with the same candidates are not independent evidence
  // for two different sites. Repeated rows of the same project still get IDs.
  const copies=new Map<string,Proposal>()
  const duplicates:[Proposal,Proposal][]=[]
  const groups=new Map<string,Proposal[]>()
  const unresolved=new Set<Proposal>()
  for(const q of pending){
    const key=q.file.digest && JSON.stringify([q.file.digest,q.edges.map(e=>[e.slot.id,e.score])])
    if(key && new Set(q.edges.map(e=>e.slot.name)).size>1){
      const first=copies.get(key)
      if(first){duplicates.push([q,first]);continue}
      copies.set(key,q)
    }
    unresolved.add(q)
    for(const e of q.edges){
      const a=groups.get(e.slot.id)??[]
      a.push(q);groups.set(e.slot.id,a)
    }
  }
  for(const first of unresolved){
    const batch=[first],ids=new Set<string>()
    unresolved.delete(first)
    for(const q of batch)for(const {slot} of q.edges){
      if(ids.has(slot.id))continue
      ids.add(slot.id)
      for(const next of groups.get(slot.id)??[])if(unresolved.delete(next))batch.push(next)
    }
    const available=slots.filter(s=>ids.has(s.id)&&!occupied.has(s.id))
    if(!available.length)continue
    // Bound pathological all-to-all paste lists. Same-name repeats with no
    // distinguishing data can be allocated directly in queue order.
    const repeated=new Set(available.map(s=>s.name)).size===1
    if(repeated && batch.length>available.length && ids.size>available.length)continue
    if(repeated && batch.every(q=>q.edges.length===ids.size && q.edges.every(e=>e.score===q.edges[0].score))){
      batch.forEach((q,i)=>{
        const e=q.edges.find(e=>e.slot===available[i])
        if(e)place(q,e,ids.size===available.length?e.match.reason+' · 清单顺序':'按剩余项目推测 · 请核对')
      })
      continue
    }
    if(batch.length>120||available.length>160)continue
    const matrix=batch.map(q=>available.map(s=>q.edges.find(e=>e.slot===s)?.score??0))
    const solution=assign(matrix)
    const sum=(allocation:number[])=>allocation.reduce((total,c,i)=>total+(matrix[i][c]??0),0)
    const best=sum(solution)
    solution.forEach((col,i)=>{
      if(col<0)return
      const q=batch[i],e=q.edges.find(edge=>edge.slot===available[col])!
      const alternatives=q.edges.filter(x=>x.slot.name!==e.slot.name)
      // A tie between different projects is not evidence. Re-solve without
      // this project and check that the optimum actually decreases.
      if(alternatives.length){
        if(batch.length>32 || available.length>48){
          if(alternatives.some(x=>x.score>=e.score))return
        }else{
          const without=matrix.slice()
          without[i]=matrix[i].map((v,k)=>available[k].name===e.slot.name?0:v)
          const alt=assign(without).reduce((s,c,j)=>s+(without[j][c]??0),0)
          if(alt>=best)return
        }
      }
      const better=alternatives.some(x=>x.score>e.score)
      if(better&&!e.generic)return
      place(q,e,alternatives.some(x=>x.score>=e.score)?'按剩余项目推测 · 请核对':e.match.reason)
    })
  }
  for(const [copy,source] of duplicates){
    const m=result[source.file.path]
    if(m.project)result[copy.file.path]={...m,reason:m.reason+' · 重复附件，建议合并'}
  }
  return result
}

export function memorySuggestion(scope:string,fileName:string,m:Match):Link{
  const file=profile(fileName),target=profile(m.project)
  const template=file.subject===target.subject && !!file.subject &&
    !file.core&&!file.campus&&!file.floor && !!(target.core||target.campus||target.floor) &&
    (printTemplate(fileName).includes('年月')||file.text===file.subject && norm(cleanName(fileName))===file.subject)
  return {scope,name:m.full||m.project,kind:template?'打印模板':'项目简称',
    other:template?printTemplate(fileName):m.clue||cleanName(fileName),confirmed:true,source:'批量打印'}
}
