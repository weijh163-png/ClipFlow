import { useEffect, useMemo, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { save } from "@tauri-apps/plugin-dialog"
import type { StockScreenProps, ScanScope, WatchItem } from "./stock-screening"
import { buildPool, setupName, reviewSummary, reviewLines, failedGroups, priceStatus, drawdown, isBuy, limit, mergeSignals, orderRows, type Row, type SortField } from "./stock-selection-engine"
import type { Basis } from "./stock-odds"
import { drawdownPeriods, defaultDrawdown, type DrawdownPeriod } from "./stock-drawdown"
import { simpleDecision, simpleLabels, type SimpleStatus } from "./stock-simple"

const modes = { simple:"极简买卖", odds:"值博率", signal:"K 线买卖点", dip:"超跌低吸" }
const signals = { pattern:"结构 B 点（含观察）", dipBuy:"B1 下跌减弱", recovery:"B2 回踩企稳", breakout:"B3 突破回踩", technical:"技术价位达标", buy:"验证通过 B / B+", strong:"仅日线 B+", sell:"卖出提醒", risk:"风险提示" }
const scopes = { market:"全市场股票", watch:"自选股", hot:"热门股", decline:"近 10 日跌超 30%" }
type Mode = keyof typeof modes
type Params = {
  mode:Mode; scope:ScanScope; min:string; kind:keyof typeof signals; period:DrawdownPeriod; drop:string; dipMin:string; excludeRisk:boolean
  savedDrops?: Partial<Record<DrawdownPeriod,string>>
}
const initial:Params = {mode:"simple",scope:"market",min:"1.5",kind:"pattern",period:120,drop:"30",dipMin:"1.2",excludeRisk:true}
const storage = "stock-quick-selection-v1"
function preferences():Params {
  try {
    const v = JSON.parse(localStorage.getItem(storage) || "null")
    if(v && Object.hasOwn(modes,v.mode) && Object.hasOwn(signals,v.kind) && Object.hasOwn(scopes,v.scope)
      && drawdownPeriods.includes(v.period) && [v.min,v.drop,v.dipMin].every(x=>typeof x==="string" && x && Number(x)>=0)
      && Number(v.drop)<=100) return {...initial,...v}
  } catch { /* start from defaults */ }
  return initial
}
type Performance = {settled:number;mean?:number|null}
type SimpleReplayGroup = {history:Performance;test:Performance;historyDaily?:number|null;testDaily?:number|null;split:string}
type ReplaySummary = {stocks:number;long:number;split:string;baseline:Performance;priority:Performance;baselineGross?:number|null;baselineDaily?:number|null;priorityDaily?:number|null
  baselineTrain?:Performance;patientTrain?:Performance;patientTest?:Performance;patientTrainDaily?:number|null;patientTestDaily?:number|null;
  simple?:Record<string,SimpleReplayGroup>}
type Snapshot = Basis & {signalsOnly?:boolean;session?:string;ready:boolean;total:number;rows:Row[];archiveFailed?:boolean;history?:ReplaySummary|null}
const fmt = (n?:number|null) => n==null?"—":n.toFixed(2)
const pct = (n?:number|null) => n==null?"—":(n*100).toFixed(1)+"%"
const precise = (n?:number|null) => n==null?"—":(n*100).toFixed(2)+"%"
const unstable = (r:Row) => isBuy(r) && r.buy?.dailyConsistent===false
const rejected = (r:Row) => r.buy?.state==="回放未通过"
const signalText = (r:Row) => r.sell ? r.sell.level+" · "+r.sell.kind : r.buy ?
  setupName(r.buy.kind)+" · "+(isBuy(r)?"验证通过 "+r.buy.level:rejected(r)?"回放未通过":r.technical?"待验证":"结构观察"):"—"
const explanation = (r:Row) => {
  if (r.sell) return r.sell.evidence
  const cost=r.buy?.screening
  const result = r.buy?.reason || ""
  if (cost?.review) return result+" · 前段净收益 "+precise(r.buy?.statistics?.mean)+"，留出期 "+precise(r.buy?.outOfSampleMean)
  return cost ? result+" · 收盘位置 "+pct(cost.closePosition)+" · 模拟成本 "+pct(cost.roundTrip) : result
}
const size = 30

function SimpleSelection({data,watch,updateWatch,open,stockBusy,refreshRisk,scanBusy}:{
  data:Snapshot; watch:WatchItem[]; updateWatch:(items:WatchItem[])=>void
  open:(row:Row)=>void; stockBusy:boolean; refreshRisk:(codes:string[])=>void; scanBusy:boolean
}) {
  const [status,setStatus]=useState<SimpleStatus>("buy")
  const [page,setPage]=useState(0)
  const [trackingOnly,setTrackingOnly]=useState(false)
  const holdings=useMemo(()=>new Map(watch.map(item=>[item.symbol.split(".")[0],item])),[watch])
  const groups=useMemo(()=>{
    const result={buy:[],sell:[],wait:[]} as Record<SimpleStatus,{row:Row;decision:ReturnType<typeof simpleDecision>;tracked:boolean}[]>
    for(const row of data.rows) {
      const holding=holdings.get(row.code)?.simpleHolding
      if(trackingOnly && !holding)continue
      const decision=simpleDecision(row,data.ready,data.fresh,holding)
      result[decision.status].push({row,decision,tracked:!!holding})
    }
    const priority=(item:typeof result.wait[number])=>Number(item.tracked)*4+Number(!!item.decision.plan)*2
    result.wait.sort((a,b)=>priority(b)-priority(a)||(b.decision.plan?.net??0)-(a.decision.plan?.net??0))
    result.buy.sort((a,b)=>(b.decision.plan?.net??0)-(a.decision.plan?.net??0))
    result.sell.sort((a,b)=>Number(b.tracked)-Number(a.tracked))
    return result
  },[data,holdings,trackingOnly])
  const selected=groups[status]
  const pages=Math.max(1,Math.ceil(selected.length/size))
  const index=Math.min(page,pages-1)
  const evidenceCodes=groups.wait.filter(item=>item.decision.plan && item.decision.validation &&
    (item.decision.validation.trainMean??0)>0 && (item.decision.validation.testMean??0)>0 &&
    (item.decision.validation.trainDayMean??0)>0 && (item.decision.validation.testDayMean??0)>0 &&
    /公告|财报|风险|年报/.test(item.decision.reason)).slice(0,60).map(item=>item.row.code)
  function track(row:Row, decision:ReturnType<typeof simpleDecision>) {
    if(decision.status!=="buy" || !decision.plan || !data.session)return
    const saved=holdings.get(row.code)
    const next={...saved,symbol:saved?.symbol??row.code,name:row.name,
      simpleHolding:{session:data.session,stop:decision.plan.stop,target:decision.plan.target}}
    updateWatch(saved?watch.map(item=>item===saved?next:item):[...watch,next])
  }
  return <div className="sq-simple">
    <p className="sr-meta">收盘信号 · 低位企稳、扣费后盈亏比 ≥ 2、历史技术回放盈利，并核对当前财报与公告。B 是研究信号，未来收益存在风险。</p>
    <div className="sq-tabs" role="group" aria-label="极简信号">
      {(["buy","sell","wait"] as const).map(key=><button key={key} aria-pressed={status===key} onClick={()=>{setStatus(key);setPage(0)}}>
        <strong className={"sq-simple-"+key}>{simpleLabels[key]}</strong> <span>{data.ready?groups[key].length:"—"}</span>
      </button>)}
    </div>
    <div className="sr-actions">
      <label><input type="checkbox" checked={trackingOnly} onChange={event=>{setTrackingOnly(event.target.checked);setPage(0)}}/> 只看已跟踪计划</label>
      {!!evidenceCodes.length && <button className="sr-button" disabled={scanBusy} onClick={()=>refreshRisk(evidenceCodes)}>核查 {evidenceCodes.length} 只候选的财报与公告</button>}
    </div>
    {!data.ready ? <p role="status">正在计算极简技术规则及其历史验证。</p> : !selected.length ?
      <div className="sq-empty">{status==="buy"?"本轮没有全部条件通过的买点。":status==="sell"?"本轮没有卖出提醒。":"当前范围没有等待记录。"}
        {status==="buy" && <button className="sr-button" onClick={()=>{setStatus("wait");setPage(0)}}>查看 {groups.wait.filter(item=>item.decision.plan).length} 只技术达标候选及等待原因</button>}
      </div> :
      <div className="sr-value-table sq-table"><table>
        <thead><tr><th>股票</th><th>收盘价</th><th>信号</th><th>原因 / 计划</th><th>操作</th></tr></thead>
        <tbody>{selected.slice(index*size,(index+1)*size).map(({row,decision,tracked})=>{
          const plan=decision.plan
          const holding=holdings.get(row.code)?.simpleHolding
          const sample=decision.validation
          return <tr key={row.code}>
            <th scope="row"><button className="sq-link" disabled={stockBusy} onClick={()=>open(row)}>{row.name}</button> <small>{row.code}</small></th>
            <td>{fmt(row.price)}</td>
            <td><strong className={"sq-simple-"+decision.status}>{simpleLabels[decision.status]}</strong></td>
            <td className="sq-reason">{decision.reason}
              {(plan || holding) && <p className="sr-meta">{plan&&!holding?"买入上限 "+fmt(plan.ceiling)+" · ":""}目标 {fmt(holding?.target??plan?.target)} · 失效 {fmt(holding?.stop??plan?.stop)}</p>}
              {sample && <details><summary>历史技术验证</summary>
                <p>前段 {sample.training} 笔 {precise(sample.trainMean)} · 留出期 {sample.holdout} 笔 {precise(sample.testMean)} · 历史净盈利率 {pct(sample.win)}</p>
                <p>按信号日平均 {precise(sample.trainDayMean)} / {precise(sample.testDayMean)}。</p>
              </details>}
            </td>
            <td><div className="sr-screen-links">
              <button disabled={stockBusy} onClick={()=>open(row)}>看个股</button>
              {decision.status==="buy" && <button onClick={()=>track(row,decision)}>跟踪计划</button>}
              {tracked && <button onClick={()=>updateWatch(watch.map(item=>item===holdings.get(row.code)?{...item,simpleHolding:undefined}:item))}>结束跟踪</button>}
            </div></td>
          </tr>
        })}</tbody>
      </table></div>}
    {pages>1 && <div className="sr-actions sq-pages">
      <button className="sr-button" disabled={!index} onClick={()=>setPage(index-1)}>上一页</button>{index+1} / {pages}
      <button className="sr-button" disabled={index+1>=pages} onClick={()=>setPage(index+1)}>下一页</button>
    </div>}
    {data.history?.simple && <details>
      <summary>查看全市场极简策略历史验证结果</summary>
      <div className="sr-value-table sq-table"><table><thead><tr><th>板块</th><th>前段净收益</th><th>留出期净收益</th><th>按信号日收益（前 / 后）</th></tr></thead>
        <tbody>{Object.entries(data.history.simple).map(([board,group])=><tr key={board}>
          <th scope="row">{board}</th><td>{group.history.settled} 笔 · {precise(group.history.mean)}</td>
          <td>{group.test.settled} 笔 · {precise(group.test.mean)}</td>
          <td>{precise(group.historyDaily)} / {precise(group.testDaily)}</td>
        </tr>)}</tbody></table></div>
    </details>}
    <details><summary>极简规则与交易纪律</summary>
      <p>近 120 个交易日收盘价处于最低 30%，出现确认的日线企稳形态，扣除模拟佣金、税费、滑点后潜在盈利至少为损失的 2 倍，买入价不得高于上限。次日价格需重新核对。</p>
      <p>按板块独立回放同一技术规则，前段与留出期按笔、按信号日的平均净收益均须为正，且满足样本数和回撤约束。当前年报利润及经营现金流须为正，公告风险须核清。历史财报公告未逐日重建，历史胜率仅代表技术规则。</p>
      <p>跟踪计划会加入自选股。后续收盘触及原目标、失效价或确认的卖出和风险信号时显示 S，实际成交还需遵守交易限制。</p>
    </details>
  </div>
}
// Prepare once per local revision. The signal index may finish after the price-only lists.
function useSnapshot(scope:ScanScope, symbols:string[], revision:string, busy:boolean, retry:number, pricesReady:boolean) {
  const key = JSON.stringify([scope,symbols,revision,retry])
  const [check,tick]=useState(0)
  const [state,update] = useState<{key:string;data?:Snapshot;error?:string;progress?:string}>({key:""})
  const previous=useRef<typeof state>(state)
  useEffect(()=>{previous.current=state},[state])
  useEffect(()=>{
    if(busy && !pricesReady) return
    const [range,codes] = JSON.parse(key) as [ScanScope,string[]]
    if((range==="hot" || range==="watch") && !codes.length) return
    const pool={scope:range,symbols:codes,period:"day",daily:true}
    let live=true
    let timer=0
    let data:Snapshot|undefined
    async function load(){
      try {
        if(!pricesReady)await invoke("stock_odds_reference",{codes:[],prepare:true})
        if(!live)return
        const base=previous.current.key===key?previous.current.data:undefined
        const knownGeneration=!pricesReady && range==="market" && base?.ready?base.header?.generation:undefined
        const response=await invoke<Snapshot>("stock_quick_selection",{pool,knownGeneration,pricesOnly:pricesReady})
        if(!live)return
        if(response.signalsOnly) {
          if(!base || !knownGeneration || knownGeneration!==response.header?.generation || base.session!==response.session)
            throw Error("行情版本已更改，请重试")
          data={...response,signalsOnly:false,rows:mergeSignals(base.rows,response.rows)}
        } else data=response
        if(pricesReady) {
          // The market worker owns index construction. Never start a competing writer.
          update({key,data:{...data,ready:false},progress:"收盘价已更新，正在核验买卖点"})
          return
        }
        update({key,data})
        if(!data.session || data.ready)return
        let cursor=0, lastUpdate=0
        while(live) {
          const step=await invoke<{next:number;total:number}>("stock_structure_update",{pool,cursor})
          if(!live)return
          if(step.next>=step.total)break
          if(step.next<=cursor)throw Error("日线计算中断，请重试")
          cursor=step.next
          if(performance.now()-lastUpdate>100) {
            update({key,data,progress:"正在计算日 K 信号 "+cursor+" / "+step.total})
            lastUpdate=performance.now()
          }
        }
        if(live)data=await invoke<Snapshot>("stock_quick_selection",{pool})
        if(live)update({key,data,error:data?.ready?undefined:"日 K 索引尚未就绪，请重试。"})
      } catch(e) { if(live)update({key,data,error:String(e)}) }
    }
    timer=window.setTimeout(()=>void load(),0)
    return ()=>{live=false;window.clearTimeout(timer)}
  },[key,busy,check,pricesReady])
  useEffect(()=>{
    if(busy || !state.data?.ready || state.key!==key)return
    const timer=window.setInterval(()=>{if(!document.hidden)tick(v=>v+1)},60_000)
    return ()=>window.clearInterval(timer)
  },[key,busy,state])
  return state.key===key ? state : undefined
}

export function QuickSelection({watch,updateWatch,hotScan,onScanHot,onScan,scanBusy,marketBusy,marketPanel,pricesReady=false,
  structureRefresh,onMarketFilter,stockBusy,openStructure,onAdvanced}:StockScreenProps & {onAdvanced:()=>void}) {
  const [p,set]=useState(preferences)
  const [retry,reload]=useState(0)
  const [page,setPage]=useState(0)
  const [sort,order]=useState<{by:SortField;desc:boolean}>()
  const [notice,notify]=useState("")
  const {mode,scope,kind,period}=p
  const simple=mode==="simple", k=mode==="signal", dip=mode==="dip", hot=scope==="hot"
  const watchCodes=watch.map(item=>item.symbol)
  const symbols=hot?hotScan.rows.map(row=>row.code):scope==="watch"?watchCodes:[]
  const emptyScope=(hot || scope==="watch") && !symbols.length
  const state=useSnapshot(scope,symbols,structureRefresh,marketBusy,retry,pricesReady)
  const data=state?.data
  const active=scope==="decline"?"decline":"market"
  const validMin=!!p.min && Number(p.min)>=0
  const validDip=!!p.drop && Number(p.drop)>=0 && Number(p.drop)<=100 && !!p.dipMin && Number(p.dipMin)>=0
  const invalid=!simple && (dip?!validDip:!k && !validMin)
  const change=(patch:Partial<Params>)=>{
    set({...p,...patch});setPage(0);notify("")
    if(patch.mode || patch.kind || patch.period)order(undefined)
  }
  const switchPeriod=(next:DrawdownPeriod)=>{
    const savedDrops={...p.savedDrops}
    if(p.drop && Number(p.drop)>=0 && Number(p.drop)<=100)savedDrops[period]=p.drop
    const saved=savedDrops[next]
    const drop=typeof saved==="string" && saved && Number(saved)>=0 && Number(saved)<=100
      ? saved : String(defaultDrawdown[next])
    change({period:next,drop,savedDrops})
  }
  useEffect(()=>{
    if(validMin && validDip)try{localStorage.setItem(storage,JSON.stringify(p))}catch{/* keep in memory */}
  },[p,validMin,validDip])
  useEffect(()=>{
    if(!data || data.session || marketBusy || emptyScope || localStorage.getItem("stock-first-library-v2"))return
    localStorage.setItem("stock-first-library-v2","1")
    onMarketFilter(active,1.2,true)
  },[data,marketBusy,emptyScope,active,onMarketFilter])
  const draw=(r:Row)=>drawdown(r,dip?period:120)
  const field=(r:Row,f:SortField)=>f==="tech"?r.buy?.net:f==="draw"?draw(r):r[f]
  const by=sort?.by??(k && kind!=="sell" && kind!=="risk"?"tech":"odds")
  const desc=sort?.desc??true
  const pool=useMemo(()=>buildPool(data?.rows??[],p.excludeRisk),[data?.rows,p.excludeRisk])
  const odds=useMemo(()=>pool.odds(Number(p.min)),[pool,p.min])
  const low=useMemo(()=>pool.dip(Number(p.dipMin),period,Number(p.drop)),[pool,period,p.drop,p.dipMin])
  const signal=pool.signal(kind)
  const simpleBuys=useMemo(()=>{
    const tracked=new Set(watch.filter(item=>item.simpleHolding).map(item=>item.symbol.split(".")[0]))
    return data?.ready && data.fresh ? data.rows.filter(row=>row.simple?.status==="buy" && !tracked.has(row.code)) : []
  },[data,watch])
  const lists=useMemo(()=>({matches:pool.matches,rows:pool.rows,simple:simpleBuys,odds:odds.matches,signal,dip:low.matches}),
    [pool,signal,odds,low,simpleBuys])
  const signalNear=useMemo(()=>{
    const compare=(rows:Row[])=>rows.filter(r=>!r.sell).sort((a,b)=>(b.buy?.net??0)-(a.buy?.net??0)).slice(0,5)
      .map(r=>({r,reason:signalText(r)+" · "+explanation(r)}))
    const {buy,pattern,strong}=pool.matches
    return !strong.length?compare(buy.length?buy:pattern):[]
  },[pool])
  const sellSide=k && (kind==="sell" || kind==="risk")
  const candidates=pool.matches.technical
  const showGroups=!!(data?.fresh && k && (kind==="buy" || kind==="strong") && !pool.matches.buy.length)
  const rejectedGroups=useMemo(()=>showGroups?failedGroups(candidates):[],[showGroups,candidates])
  const reasons=k && !sellSide && data?.fresh ? reviewSummary(candidates) : ""
  const statusOf=(r:Row)=>validMin?priceStatus(r,Number(p.min)):""
  const prices=candidates.map(statusOf)
  const blocked=prices.filter(label=>label==="到价前会先失效" || label==="已触及失效价").length
  const minimum=Number(dip?p.dipMin:p.min)
  const waiting=k || invalid ? [] : dip?low.waiting:odds.waiting
  // A separate comparison list explains an empty intersection without weakening any filter.
  const near=useMemo(()=>{
    if(simple || invalid || lists[mode].length || waiting.length)return []
    if(k){
      if(sellSide || rejectedGroups.length || !data?.fresh)return []
      return signalNear
    }
    if(dip && !low.count){
      const d=(r:Row)=>drawdown(r,period)
      return lists.rows.filter(r=>d(r)!=null && (minimum===0 || (r.odds!=null && r.odds>=minimum)))
        .sort((a,b)=>d(b)!-d(a)!).slice(0,5)
        .map(r=>({r,reason:"回撤 "+pct(d(r))+"，距门槛还差 "+(Number(p.drop)-d(r)!*100).toFixed(2)+" 个百分点"}))
    }
    return lists.rows.filter(r=>r.odds!=null && !r.sell && (!dip ||
      (drawdown(r,period)!=null && drawdown(r,period)!*100+1e-9>=Number(p.drop))))
      .sort((a,b)=>b.odds!-a.odds!).slice(0,5)
      .map(r=>({r,reason:"还差 "+(minimum-r.odds!).toFixed(3)+" 倍，按原方案没有有效的等待价"}))
  },[lists,rejectedGroups,data?.fresh,signalNear,low.count,mode,minimum,simple,invalid,k,kind,sellSide,dip,period,p.drop,waiting.length])
  const source=lists[mode]
  const sortPeriod=by==="draw" && dip ? period : 120
  const defaultOrder=k?!sort:desc && by==="odds"
  const selected=useMemo(()=>invalid?[]:defaultOrder?source:orderRows(source,by,desc,sortPeriod),
    [invalid,defaultOrder,source,by,desc,sortPeriod])
  const pages=Math.max(1,Math.ceil(selected.length/size))
  const index=Math.min(page,pages-1)
  const valid=pool.valid
  const count=(m:Mode)=>!data?.session || (m==="signal" || m==="simple"?!data.ready:m==="dip"?!validDip:!validMin)?"—":lists[m].length
  const toggle=(f:SortField)=>{order({by:f,desc:(!k || sort) && by===f?!desc:true});setPage(0)}
  const columns:[SortField,string][]=[["price","收盘价"],["odds","净值博率"],["draw",(dip?period:120)+" 日回撤"]]
  if(k && kind!=="sell" && kind!=="risk")columns.push(["tech","技术盈亏比"])
  const reset=()=>{order(undefined);change({excludeRisk:true,...(mode==="odds"?{min:initial.min}:dip?{drop:String(defaultDrawdown[period]),dipMin:initial.dipMin}:{kind:initial.kind})})}
  const open=(r:Row)=>{
    if(!data)return
    const {header,fresh,complete}=data
    const event=data.ready?(r.sell||r.buy):undefined
    openStructure({code:r.code,period:"day",confirmed:data.session??"",id:event?.id??"",state:event?.state??"",level:event?.level??"",
      daily:true,simple,pinned:{basis:{header,fresh,complete}, row:r.odds==null?undefined:{code:r.code,price:r.price,net:r.odds,rank:r.rank,tied:r.tied}}})
  }
  async function exportRows(){
    try {
      const path=await save({defaultPath:modes[mode]+(dip?"-"+period+"日":"")+"-"+data?.session+".xlsx",filters:[{name:"Excel 工作簿",extensions:["xlsx"]}]})
      if(!path)return
      const rows=selected.map(r=>[r.code,r.name,r.price,r.odds,...drawdownPeriods.map(n=>{
        const d=drawdown(r,n)
        return d==null?null:d*100
      }),
        r.buy?.net,r.buy?.stop,data?.ready?signalText(r):"待核验",[!data?.fresh?"历史缓存":"",explanation(r),...(!r.sell?reviewLines(r.buy):[])].filter(Boolean).join(" · "),data?.session].map(v=>String(v??"")))
      await invoke("stock_screen_export",{path,rows,quick:true})
      notify("已导出 "+rows.length+" 只股票。")
    } catch(e){notify(String(e))}
  }
  const hotRows=new Map(hotScan.rows.map(r=>[r.code,r]))
  const matched=!!data?.session && (!k || data.ready) && !invalid
  return <section className="sr-panel sr-screen sq" aria-label="简洁选股">
    <div className="sr-heading">
      <div className="sr-actions"><h2>极速选股</h2>
        <select aria-label="筛选范围" className="sr-field" value={scope} onChange={e=>change({scope:e.target.value as ScanScope})}>
          {Object.entries(scopes).map(([id,name])=><option value={id} key={id}>{name}</option>)}
        </select>
        {hot && <button className="sr-button" disabled={scanBusy} onClick={onScanHot}>刷新热门榜</button>}
        {data?.session && <span className="sr-meta">{data.session} 收盘 · 有行情 {data.rows.length} 只</span>}
      </div>
      <div className="sr-actions">
        <button className="sr-button" disabled={marketBusy} onClick={()=>onMarketFilter(active,1.2,true)}>更新行情</button>
        <button className="sq-link" onClick={onAdvanced}>高级筛选 ›</button>
      </div>
    </div>
    <div className="sq-tabs" role="group" aria-label="选股策略">
      {(Object.keys(modes) as Mode[]).map(m=><button key={m} aria-pressed={mode===m} onClick={()=>change({mode:m})}>
        {modes[m]} <span>{count(m)}</span></button>)}
    </div>
    {!simple && <div className="sr-actions sq-controls">
      {(mode==="odds" || k && !sellSide) && <label className="sr-select">{k?"核价参考 ≥":"净值博率 ≥"}
        <input aria-label="最低净值博率" className="sr-field" type="number" min="0" step="0.1" value={p.min} onChange={e=>change({min:e.target.value})}/> 倍</label>}
      {k && <label className="sr-select">收盘信号
        <select className="sr-field" value={kind} onChange={e=>change({kind:e.target.value as Params["kind"]})}>
          {(Object.keys(signals) as Params["kind"][]).map(id=><option key={id} value={id}>{signals[id]}{data?.ready?" · "+lists.matches[id].length+" 只":""}</option>)}
        </select></label>}
      {dip && <>
        <label className="sr-select">距
          <select aria-label="高点周期" className="sr-field" value={period} onChange={e=>switchPeriod(Number(e.target.value) as DrawdownPeriod)}>
            {drawdownPeriods.map(n=><option key={n} value={n}>{n} 日高点</option>)}
          </select> 回撤 ≥ <input aria-label="最低回撤" className="sr-field" type="number" min="0" max="100" value={p.drop} onChange={e=>change({drop:e.target.value})}/> %</label>
        <label className="sr-select">净值博率 ≥ <input aria-label="低吸净值博率" className="sr-field" type="number" min="0" step="0.1" value={p.dipMin} onChange={e=>change({dipMin:e.target.value})}/> 倍</label>
        <small>填 0 不限值博率</small>
      </>}
      {!sellSide && <label><input type="checkbox" checked={p.excludeRisk} onChange={e=>change({excludeRisk:e.target.checked})}/> 排除 ST、退市标识</label>}
      <button className="sq-link" onClick={reset}>恢复默认</button>
    </div>}
    {marketBusy && marketPanel(active,true)}
    {emptyScope?<p role="status">{hot?"请先刷新热门榜，再用本地收盘数据筛选。":"自选股为空，可从全市场列表加入自选。"}
      <button className="sq-link" onClick={()=>change({scope:"market"})}>切换到全市场</button></p>:
      !state && !marketBusy?<p role="status">正在读取本地收盘行情…</p>:null}
    {state?.error && <p role="alert" className="sq-warn">{state.error} <button className="sq-link" onClick={()=>reload(n=>n+1)}>重试</button></p>}
    {data?.archiveFailed && <p className="sq-warn">本次 B 评级未保存到历史记录。当前筛选结果仍可查看。</p>}
    {state?.progress && <p role="status" className="sr-meta">{state.progress} · 值博率和超跌筛选可继续使用</p>}
    {data && !data.session && !marketBusy && <p role="status">本地还没有可用的收盘数据，请点「更新行情」。</p>}
    {data?.session && !data.fresh && <p className="sq-warn">正在回看 {data.session} 的缓存，最新收盘日待核实。请更新行情后再看日线评级。</p>}
    {simple ? (data?.session && <SimpleSelection data={data} watch={watch} updateWatch={updateWatch}
      stockBusy={stockBusy} open={open} refreshRisk={codes=>onScan(codes,true)} scanBusy={scanBusy}/>) : <>
    {invalid && <p role="alert">请输入非负的值博率，回撤范围为 0 到 100%。</p>}
    {matched && data && <>
      <div className="sr-heading">
        <div className="sr-actions"><strong role="status">符合条件 {selected.length} 只</strong>
          <small>{k?"结构只用于找转折。价格合适、历史验证通过还需分别核对。":dip?"达到回撤条件 "+low.count+" 只，跌幅大不代表已经止跌":
            "可计算 "+valid+" 只 · 涨跌各按 50%，已扣双向成本"}</small></div>
        <button className="sq-link" disabled={!selected.length} onClick={()=>void exportRows()}>导出 Excel</button>
      </div>
      {k && !sellSide && <div className="sr-actions">
        <button className="sr-button" aria-pressed={kind==="pattern"} onClick={()=>change({kind:"pattern"})}>结构 B 点 {pool.matches.pattern.length} 只</button>
        <button className="sr-button" aria-pressed={kind==="technical"} onClick={()=>change({kind:"technical"})}>技术价位达标 {candidates.length} 只</button>
        <button className="sr-button" aria-pressed={kind==="buy"} onClick={()=>change({kind:"buy"})}>验证通过 {pool.matches.buy.length} 只</button>
        <button className="sr-button" aria-pressed={kind==="strong"} onClick={()=>change({kind:"strong"})}>强买点 {pool.matches.strong.length} 只</button>
        {validMin && <small>按净值博率 {p.min} 倍核价 · 价格达标 {prices.filter(label=>label==="价格达标").length} 只 · 等待降价 {prices.filter(label=>label.startsWith("等到")).length} 只 · 已失效或到价前会失效 {blocked} 只{prices.includes("")?" · 缺核价数据 "+prices.filter(label=>!label).length+" 只":""}</small>}
      </div>}
      {k && !sellSide && data.history && <details className="sr-meta">
        <summary>为什么有结构 B 点，却不一定通过验证？</summary>
        <p>先找回踩和转折，再核对失效价与上方空间。回放按板块和形态分组。前段至少 60 笔，留出期至少 20 笔，合计至少 30 个信号日。两段都要扣费后盈利，同一天多只股票一起涨跌也只算一天，按天平均也要盈利。默认先列验证通过的股票，再列技术价位达标的股票，最后是结构观察。</p>
        <p>全市场对照 · {data.history.split || "样本不足"} 起的后段，技术价位达标并结清 {data.history.baseline.settled} 笔，平均毛收益 {pct(data.history.baselineGross)}，扣费后 {pct(data.history.baseline.mean)}，按信号日平均 {pct(data.history.baselineDaily)}。</p>
        {data.history.patientTrain && data.history.patientTest && <details>
          <summary>如果等价格回落再买，结果会更好吗？</summary>
          <p>只对模拟来回成本不超过 1% 的形态，先算好回落价。次日开盘价高于回落价或已跌到失效线就放弃。两套方案分别计算持仓，不重复计入重叠交易。</p>
          <p>原方案每笔平均净收益，前段 {precise(data.history.baselineTrain?.mean)}，后段 {precise(data.history.baseline.mean)}。</p>
          <p>等回落后，前段 {data.history.patientTrain.settled} 笔，平均 {precise(data.history.patientTrain.mean)}，按日 {precise(data.history.patientTrainDaily)}。后段 {data.history.patientTest.settled} 笔，平均 {precise(data.history.patientTest.mean)}，按日 {precise(data.history.patientTestDaily)}。</p>
          <p>这是全市场对照，成交样本会变化，不用于给个股授予 B 评级。</p>
        </details>}
        <p>其中收在当天振幅顶部四分之一、按模拟股数估算双向成本不超过 1% 的有 {data.history.priority.settled} 笔，平均净收益 {pct(data.history.priority.mean)}，按日平均 {pct(data.history.priorityDaily)}。这个条件只影响查看顺序，不授予 B 评级。</p>
      </details>}
      {k && data.history && <div className="sr-actions">
        <small>全市场回放共 {data.history.stocks} 只，其中 {data.history.long} 只达到 750 根日线。补历史后重新验证，首次耗时较长，可中断续传。</small>
        <button className="sr-button" disabled={marketBusy} onClick={()=>onMarketFilter(active,1.2,false,true)}>补齐全市场历史日线</button>
      </div>}
      {k && !sellSide && selected.length>0 && validMin && <p className="sr-meta">其中 {selected.filter(r=>r.odds!=null && r.odds>=Number(p.min)).length} 只也达到值博率页的 {p.min} 倍门槛。这里只按信号筛选。</p>}
      {k && selected.some(unstable) && <p className="sq-warn">有 {selected.filter(unstable).length} 只日线 B 按交易日平均后表现不稳。请更新本地索引重新核验。</p>}
      {reasons && <p className="sq-warn">当前范围技术价位达标、未评为 B 的原因 · {reasons}</p>}
      {!selected.length?<div className="sq-empty">
        {!data.rows.length?"当前范围没有同日可用行情，请切换范围或更新行情。":
         k?"当日有 "+lists.matches.pattern.length+" 只出现买入形态，"+lists.matches.buy.length+" 只通过日线 B 或 B+，"+lists.matches.sell.length+" 只有卖出提醒。":
         dip?"达到回撤门槛 "+low.count+" 只，同时满足值博率门槛 0 只。":
         valid?"当前范围最高净值博率 "+pool.highest.toFixed(4)+" 倍，未达到设定门槛。":"本范围缺少有效的净值博率数据。"}
        {showGroups && candidates.length>0 && <button className="sr-button" onClick={()=>change({kind:"technical"})}>查 {candidates.length} 只技术达标股</button>}
        {k && lists.matches.pattern.length>0 && <button className="sr-button" onClick={()=>change({kind:"pattern"})}>看全部形态</button>}
        {dip && low.count>0 && <button className="sr-button" onClick={()=>change({dipMin:"0"})}>只看回撤</button>}
        {mode==="odds" && pool.highest>=0 && <button className="sr-button" onClick={()=>change({min:"0"})}>查看非负值博率排名</button>}
        {scope!=="market" && <button className="sr-button" onClick={()=>change({scope:"market"})}>切换到全市场</button>}
      </div>:<>
        <div className="sr-value-table sq-table"><table>
          <thead><tr><th>股票</th>{columns.map(([id,label])=><th key={id}><button onClick={()=>toggle(id)}>{label}{(!k || sort) && by===id?(desc?" ↓":" ↑"):""}</button></th>)}
          {!k && minimum>0 && <th>达标价上限</th>}<th>日 K 信号</th>{k && <th>信号说明</th>}<th>操作</th></tr></thead>
          <tbody>{selected.slice(index*size,(index+1)*size).map(r=>{
            const h=hot?hotRows.get(r.code):undefined
            const saved=watchCodes.some(code=>code.split(".")[0]===r.code || code===r.name)
            return <tr key={r.code} className={h?.hotRank!=null && (h.hotBoards?.length||h.fallingBoards?.length)?"sr-hot-overlap":""}>
              <th scope="row"><button disabled={stockBusy} onClick={()=>open(r)}>{r.name}</button> <small>{r.code}</small></th>
              {columns.map(([id])=><td key={id} className={id==="odds"?"sq-number":""} title={String(field(r,id)??"")}>
                {id==="draw"?pct(draw(r)):fmt(field(r,id))}</td>)}
              {!k && minimum>0 && <td title={"目标 "+fmt(r.target)+" 元，下行 "+fmt(r.downside)+" 元"}>{fmt(limit(r,minimum))}</td>}
              <td title={explanation(r)} className={r.sell||unstable(r)||rejected(r)?"sq-warn":""}>{!data.ready?"待计算":signalText(r)}</td>
              {k && <td className="sq-reason">{statusOf(r) && <strong>{statusOf(r)} · </strong>}{explanation(r)}
                {!r.sell && r.buy?.screening?.review && <details>
                  <summary>查看盈利验证</summary>
                  {reviewLines(r.buy).map(line=><p className="sr-meta" key={line}>{line}</p>)}
                </details>}
              </td>}
              <td><div className="sr-screen-links">
                <button disabled={stockBusy} onClick={()=>open(r)}>研判</button>
                <button disabled={saved} onClick={()=>updateWatch([...watch,{symbol:r.code,name:r.name}])}>{saved?"已自选":"+ 自选"}</button>
              </div></td>
            </tr>
          })}</tbody>
        </table></div>
        {pages>1 && <div className="sr-actions sq-pages">
          <button className="sr-button" disabled={!index} onClick={()=>setPage(index-1)}>上一页</button>{index+1} / {pages}
          <button className="sr-button" disabled={index+1>=pages} onClick={()=>setPage(index+1)}>下一页</button>
        </div>}
      </>}
    </>}
    {matched && rejectedGroups.length>0 && <div className="sq-compare">
      <strong>盈利验证卡在哪一步</strong>
      <p className="sr-meta">每行是同一板块、同一形态的历史结果。按笔和按信号日的平均净收益，前后两段都要大于零。</p>
      <div className="sr-value-table sq-table"><table>
        <thead><tr><th>形态</th><th>候选</th><th>前段按笔</th><th>后段按笔</th><th>前段按日</th><th>后段按日</th><th>未通过原因</th></tr></thead>
        <tbody>{rejectedGroups.map(({name,signal,count})=>{
          const review=signal.screening?.review
          return <tr key={name}><th scope="row">{name}</th><td>{count} 只</td>
            <td>{precise(signal.statistics?.mean)} · {review?.training} 笔</td>
            <td>{precise(signal.outOfSampleMean)} · {review?.holdout} 笔</td>
            <td>{precise(review?.trainDayMean)}</td><td>{precise(review?.testDayMean)}</td><td className="sq-reason">{signal.reason}</td>
          </tr>
        })}</tbody>
      </table></div>
    </div>}
    {matched && near.length>0 && <div className="sq-compare">
      <strong>未达标对照 · 不计入结果</strong>
      {near.map(({r,reason})=><div className="sr-actions" key={r.code}>
        <button className="sq-link" disabled={stockBusy} onClick={()=>open(r)}>{r.name} {r.code}</button>
        <span>净值博率 {fmt(r.odds)}</span><span>{reason}</span>
      </div>)}
    </div>}
    {matched && waiting.length>0 && <details key={selected.length?"more":"empty"} open={!selected.length}>
      <summary>还没到价 · 离门槛最近的 {waiting.length} 只（不计入选股结果）</summary>
      <p className="sr-meta">假设目标价和下行价不变，按整分向下取价。到价时需复核原依据，跌破失效价的方案不列入。</p>
      {waiting.map(({r,cap,gap})=><div className="sq-wait" key={r.code}>
        <button className="sq-link" disabled={stockBusy} onClick={()=>open(r)}>{r.name} {r.code}</button>
        <span>净值博率 {fmt(r.odds)}</span><span>收盘 {fmt(r.price)} 元</span>
        <span>降到 {fmt(cap)} 元才达标</span><strong>还差 {pct(gap)}</strong>
      </div>)}
    </details>}
    {notice && <small role="status">{notice}</small>}
    <details><summary>数据与计算说明</summary>
      <p>按本地收盘数据即时筛选。三页共用范围和风险标识开关，不叠加高级筛选条件。ST 和退市只按股票名称识别，卖出提醒和风险提示始终保留。公告和财务风险需另行核实。</p>
      <p>净值博率用扣费后的目标盈利除以含费用的下行损失，双向成本按 0.2% 估算。目标用上方最近的有效压力或修复价，下行价取近 20 日低点和收盘价减 1.5 倍平均真实波幅中的较低者。达标价上限只适用于这组假设。</p>
      <p>技术盈亏比单独按形态目标和失效价计算。回撤按最近所选交易日（含当日）的前复权最高收盘价计算，日线不足该周期时不参与。各周期分别记住回撤门槛，净值博率门槛共用。收盘价达标不代表已经发出买点。</p>
      <p>先按走势合并互相包含的日 K，再确认顶底和交替波段。B1 包含底部背驰和超跌低吸，后者要求 120 日回撤至少 15%、创 20 日新低后两天守住低点并回升，收盘站上低点日最高价或出现下跌背离。B2 回踩抬高先列观察，站上回踩日高点或在前高回落后重新站上 5 日均线，两条路径分别验证。B3 回踩守住震荡区上沿先观察，再次走强后核价。编号代表形态。日线 B 需要形态确认、技术盈亏比至少 1.5 倍、失效价距离不超过 8%，并通过样本和回撤检查。同板块同形态前后两段回放按笔和按日平均净收益均须为正。B+ 另需至少 2 倍及风险核查等条件。核价取技术和净值博率上限的较低者，须高于两条失效线。</p>
      <p>日线回放按次日开盘模拟，买入当日不卖。若已跌破失效价或到期但无法卖出，下一根可卖日线按开盘价退出。从可卖日起，前一交易日低点高于原保护价时上移保护价，跳空跌破按开盘价模拟退出。计划持有不超过 20 日。前复权日线按科创板 200 股、其余 100 股、单边滑点 0.1%、佣金万三且每边最低 5 元、卖出税费 0.05% 模拟。历史复权价与真实成交价可能有差异。技术回放与净值博率页的固定费用假设分开。历史表现仅供参考。</p>
    </details>
    </>}
  </section>
}
