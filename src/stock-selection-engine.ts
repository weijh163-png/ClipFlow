import type { StructureEvent } from "./stock-structure"
import type { DrawdownPeriod } from "./stock-drawdown"
import type { SimpleDecision } from "./stock-simple"

export type Row = Record<`d${DrawdownPeriod}`,number|null> & {code:string;name:string;price:number;odds:number|null;rank:number|null;tied:boolean
  target:number|null;downside:number|null;stop:number|null;cost:number|null
  buy?:StructureEvent;sell?:StructureEvent;technical?:boolean;simple?:SimpleDecision|null}
export const drawdown=(r:Row,n:DrawdownPeriod)=>r[`d${n}`]

export type SortField = "price"|"odds"|"draw"|"tech"

export function setupTag(kind:string) {
  switch(kind) {
    case "底部背驰": case "超跌低吸": return "B1"
    case "回踩抬高": case "回踩突破": case "二买": case "均线收复": return "B2"
    case "中枢回踩": case "突破回踩": return "B3"
  }
}
export function setupName(kind:string) {
  const tag=setupTag(kind)
  return tag ? tag+" "+(kind==="二买"?"企稳回升":kind) : kind
}

export const isBuy = (r:Row) => r.buy?.state==="日线通过"
const percent = (n?:number|null) => n==null ? "—" : (n*100).toFixed(2)+"%"
export function reviewLines(signal?:StructureEvent) {
  const screening=signal?.screening
  const v=screening?.review
  if(!signal || !screening || !v) return []
  const fee=(gross?:number|null,net?:number|null) => gross==null || net==null ? "—" : ((gross-net)*100).toFixed(2)+" 个百分点"
  return [
    v.group+" · 前段 "+v.training+" 笔，"+v.split+" 起留出 "+v.holdout+" 笔，共 "+v.days+" 个信号日",
    "前段每笔毛收益 "+percent(v.trainGross)+"，扣费后 "+percent(signal.statistics?.mean)+"，按信号日平均 "+percent(v.trainDayMean),
    "留出期每笔毛收益 "+percent(v.testGross)+"，扣费后 "+percent(signal.outOfSampleMean)+"，按信号日平均 "+percent(v.testDayMean),
    ...(v.holdout>0 && screening.shares ? ["按 "+screening.shares+" 股估算，留出期费用和滑点平均减少收益 "+fee(v.testGross,signal.outOfSampleMean)] : []),
    ...(screening.patientBid!=null ? ["回落对照价 "+screening.patientBid.toFixed(2)+" 元。假设能回到信号日收盘价，价差才够支付来回费用。只用于模拟，不代表买入信号。"] : [])
  ]
}

// Group results belong to a board/setup, not to the individual ticker with
// the highest theoretical ratio. Count each stock once and show the sample.
export function failedGroups(candidates:Row[]) {
  const groups=new Map<string,{name:string;signal:StructureEvent;count:number}>()
  for(const row of candidates){
    const signal=row.buy
    const v=signal?.screening?.review
    if(!row.technical || row.sell || !signal || !v || isBuy(row)) continue
    const group=groups.get(v.group)
    if(group)group.count++
    else groups.set(v.group,{name:v.group,signal,count:1})
  }
  return [...groups.values()].sort((a,b)=>b.count-a.count)
}

export function reviewSummary(candidates:Row[]) {
  const counts=new Map<string,number>()
  for(const row of candidates){
    if(!row.technical || !row.buy || row.sell || isBuy(row))continue
    const reason=row.buy.reason || (row.buy.state==="回放未通过"?"同类回放未通过":"待验证")
    counts.set(reason,(counts.get(reason)??0)+1)
  }
  return [...counts].sort((a,b)=>b[1]-a[1]).map(([why,n])=>n+" 只"+why).join(" · ")
}
const isSell = (r:Row) => r.sell?.level==="S" || r.sell?.level==="S+"

const flagged=(r:Row)=>/ST|退/i.test(r.name)
// Invert (target - price * (1 + cost)) / (price * (1 + cost) - downside).
// Round down to a tradable cent and do not suggest waiting below the original stop.
export function limit(r:Row,min:number) {
  const {target,downside,cost,stop}=r
  if(target==null || downside==null || cost==null || !(target>r.price && r.price>downside))return
  const cap=(downside+(target-downside)/(1+min))/(1+cost)
  const price=Math.floor(cap*100+1e-9)/100
  return price>(stop??downside)?price:undefined
}


export function priceStatus(row:Row, minimum:number) {
  const tech=row.buy
  if(!row.technical || !tech || row.sell || tech.stop==null || tech.ceiling==null ||
      row.downside==null || row.target==null || row.cost==null || row.odds==null ||
      !Number.isFinite(minimum) || minimum<0) return ""
  const cap=limit(row, minimum)
  const floor=Math.max(tech.stop,row.stop??row.downside)
  if(row.price<=floor) return "已触及失效价"
  if(cap==null || Math.min(cap,tech.ceiling)<=floor) return "到价前会先失效"
  if(row.odds>=minimum && row.price<=Math.min(cap,tech.ceiling)) return "价格达标"
  return "等到 "+Math.min(cap,tech.ceiling).toFixed(2)+" 元再核对"
}

// Keep sell/risk warnings even when the name is excluded from buy lists.
export function buildPool(all:Row[],excludeRisk:boolean) {
  const rows=excludeRisk?all.filter(r=>!flagged(r)):all
  const matches={buy:[] as Row[],strong:[] as Row[],pattern:[] as Row[],
    dipBuy:[] as Row[], recovery:[] as Row[], breakout:[] as Row[], technical:[] as Row[],
    sell:all.filter(isSell),risk:all.filter(r=>r.sell?.level==="风险")}
  let valid=0, highest=-Infinity
  for(const row of rows) {
    if(row.odds!=null){valid++;highest=Math.max(highest,row.odds)}
    if(!row.buy || row.sell)continue
    matches.pattern.push(row)
    if(row.technical) matches.technical.push(row)
    switch(setupTag(row.buy.kind)) {
      case "B1": matches.dipBuy.push(row); break
      case "B2": matches.recovery.push(row); break
      case "B3": matches.breakout.push(row); break
    }
    if(isBuy(row)) {
      matches.buy.push(row)
      if(row.buy.level==="B+")matches.strong.push(row)
    }
  }
  // Bind all results to these exact quotes, events and risk exclusions. Keep only
  // small lists from recent edits, never a second copy of the market.
  const odds=recentPrices(rows,false)
  const dip=recentPrices(rows,true)
  type Kind=keyof typeof matches
  const signals:Partial<Record<Kind,Row[]>>={}
  // Show the strongest evidence first, then low-cost strong closes.
  // These tiers affect ordering only. No change to the official rating.
  const tier=(r:Row)=>isBuy(r)?(r.buy?.level==="B+"?4:3):r.technical?(r.buy?.screening?.priority?2:1):0
  const signal=(kind:Kind)=>signals[kind]??=(kind==="sell" || kind==="risk"
    ? orderRows(matches[kind],"odds",true,120)
    : orderRows(matches[kind],"odds",true,120).sort((a,b)=>tier(b)-tier(a)))
  return {rows,matches,valid,highest,odds,dip,signal}
}

function recentPrices(rows:Row[],allowMissing:boolean) {
  const recent:{min:number;period?:DrawdownPeriod;drop:number;value:ReturnType<typeof priceSelection>}[]=[]
  return (min:number,period?:DrawdownPeriod,drop=0)=>{
    for(const hit of recent)if(hit.min===min && hit.period===period && hit.drop===drop)return hit.value
    const value=priceSelection(rows,min,allowMissing,period,drop)
    if(value.matches.length<=256){
      if(recent.length===8)recent.shift()
      recent.push({min,period,drop,value})
    }
    return value
  }
}

export function priceSelection(rows:Row[],minimum:number,allowMissing=false,period?:DrawdownPeriod,drop=0) {
  const matches:Row[]=[]
  const waiting:{r:Row;cap:number;gap:number}[]=[]
  // Count and select in one pass. No intermediate array of every drawdown.
  let count=0
  for(const r of rows) {
    if(period){
      const d=period===120?r.d120:period===250?r.d250:period===30?r.d30:
        period===10?r.d10:period===5?r.d5:drawdown(r,period)
      if(d==null || !(d*100+1e-9>=drop))continue
    }
    count++
    if((allowMissing && minimum===0) || (r.odds!=null && r.odds>=minimum)) {
      matches.push(r)
      continue
    }
    if(!(minimum>0) || r.odds==null || r.sell)continue
    const cap=limit(r,minimum)
    if(!cap || cap>=r.price)continue
    const gap=1-cap/r.price
    // Insertion into a five-element list preserves the original order for ties.
    if(waiting.length===5 && gap>=waiting[4].gap)continue
    let pos=waiting.length
    while(pos && waiting[pos-1].gap>gap)pos--
    waiting.splice(pos,0,{r,cap,gap})
    if(waiting.length>5)waiting.pop()
  }
  // The default order is shared across repeated tab changes, pagination and export.
  matches.sort(rowComparator("odds",true,120))
  return {matches,waiting,count}
}

function rowComparator(by:SortField,desc:boolean,period:DrawdownPeriod) {
  const value=(r:Row)=>by==="tech"?r.buy?.net:by==="draw"?drawdown(r,period):r[by]
  return (a:Row,b:Row)=>{
    const x=value(a),y=value(b)
    if(x==null || y==null)return x==null && y==null?a.code.localeCompare(b.code):x==null?1:-1
    return (desc?y-x:x-y)||a.code.localeCompare(b.code)
  }
}

export function orderRows(rows:Row[],by:SortField,desc:boolean,period:DrawdownPeriod) {
  return [...rows].sort(rowComparator(by,desc,period))
}

// A patch is the complete set of today's event-bearing rows, not an append-only log.
// Clear withdrawn signals and keep the same rows array when nothing actually changed.
export function mergeSignals(previous:Row[],patch:Row[]) {
  const events=new Map(patch.map(r=>[r.code,r]))
  let result:Row[]|undefined
  for(let i=0;i<previous.length;i++) {
    const row=previous[i],next=events.get(row.code)
    if(!row.buy && !row.sell && !next?.buy && !next?.sell && !row.simple && !next?.simple)continue
    if(row.technical===next?.technical && JSON.stringify(row.buy)===JSON.stringify(next?.buy) &&
       JSON.stringify(row.sell)===JSON.stringify(next?.sell) && JSON.stringify(row.simple)===JSON.stringify(next?.simple))continue
    result??=previous.slice()
    result[i]={...row,buy:next?.buy,sell:next?.sell,technical:next?.technical,simple:next?.simple}
  }
  return result??previous
}
