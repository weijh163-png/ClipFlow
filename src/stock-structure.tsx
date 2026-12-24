import { reviewLines, setupName, setupTag } from "./stock-selection-engine"
import { useEffect, useMemo, useState } from "react"
import { OddsHeader, ClosingOdds, OddsAmount, type Basis, type Ranked, type PinnedOdds } from "./stock-odds"
import { invoke } from "@tauri-apps/api/core"
import { defaultDrawdown, drawdownPeriods, type DrawdownPeriod } from "./stock-drawdown"

export type StructurePeriod = "day" | "week" | "m5" | "m15" | "m30" | "m60"
type Stats = {
  raw: number; settled: number; pending: number; missing: number; unfilled: number; overlap: number
  win?: number | null; wilson?: number | null; mean?: number | null; median?: number | null
  avgWin?: number | null; avgLoss?: number | null; avgDraw?: number | null; tailDraw?: number | null
  worst?: number | null; fillRate?: number | null
}
export type StructureEvent = {
  id: string; code: string; exchange: string; period: StructurePeriod; kind: string; level: string; state: string
  occurred: string; confirmed: string; confirmedAt?: string; changedAt: string; evidence: string; reason: string
  entry?: number | null; ceiling?: number | null; target?: number | null; stop?: number | null; net?: number | null
  screening?:{closePosition:number;roundTrip:number;priority:boolean;shares?:number;patientBid?:number;review?:{
    group:string;split:string;training:number;holdout:number;days:number
    trainDayMean?:number|null;testDayMean?:number|null;trainGross?:number|null;testGross?:number|null
  }}
  outOfSampleMean?:number|null; dailyConsistent?:boolean
  earliest?: string | null; expires?: string | null; statistics?: Stats | null; executable?: boolean
  replay?: { status: string; entered?: string | null; exited?: string | null; netReturn?: number | null; reason: string; fill?:{shares:number;open:number;exit:number;deferred:boolean} }
  comparisons?: {horizon:number;netReturn?:number|null;reason:string}[]
}
type Study = { from?:string|null; through?: string | null; events: StructureEvent[]; statistics: Stats; issue: string; checks?: {name:string;state:string;definition:string}[]
  research?:{from?:string;through:string;full:Stats;forward:Stats;warmup:number}|null }
type CandleInput = { time: string; open: number; high: number; low: number; close: number; volume: number }
export type StructureFilter = {
  level: "any" | "up" | "bplus" | "b"; period: StructurePeriod
  window: "active" | "today" | "last" | "3" | "5" | "10"; history: boolean; executable: boolean
  oversold: boolean; combine: boolean; sort: "signal" | "odds" | "rank"
  steady?:boolean; valuationBoth?:boolean; oddsMode?:"any"|"fixed"|"percentile"|"both"; percent?:number; minimum?:number
  strict?:boolean; positiveOnly?:boolean
  dipPeriod?:DrawdownPeriod; dipThresholds?:Partial<Record<DrawdownPeriod,number>>
}
export const structureDefaults: StructureFilter = {level:"any",period:"day",window:"active",history:false,executable:false,oversold:false,combine:false,sort:"signal"}
export const steadyDefaults:StructureFilter={...structureDefaults,steady:true,level:"up",oddsMode:"fixed",minimum:1.2,percent:15}
export const structurePeriods: Record<StructurePeriod, string> = {day:"日K",week:"周K",m5:"5分钟",m15:"15分钟",m30:"30分钟",m60:"60分钟"}
export type StructureFocus = Pick<StructureEvent, "id" | "confirmed" | "code" | "period" | "state" | "level"> & {pinned?:PinnedOdds;daily?:boolean;simple?:boolean}

export function useStructureStudy({code, exchange, period, observed, bars, raw, major, archived, enabled, confirmations,unadjusted,daily,fullHistory}: {
  daily:boolean; fullHistory:boolean
  code:string; exchange:string; period?: StructurePeriod; observed:string; bars?:CandleInput[]
  raw:boolean; major:boolean; archived:boolean; enabled:boolean
  confirmations:Partial<Record<StructurePeriod,CandleInput[]>>; unadjusted?:CandleInput[]
}) {
  const [result,setResult] = useState<{key:string; bars:CandleInput[]; study?:Study; error?:string}>()
  const key = `${exchange}:${code}:${period}:${observed}:${raw}:${major}:${archived}:${bars?.length}:${bars?.at(-1)?.time}:${daily}:${fullHistory}`
  useEffect(() => {
    if (!enabled || !period || !bars?.length) return
    let active = true
    void invoke<Study>("stock_structure_chart",{input:{code,exchange,period,observed,bars,raw,major,archived,confirmations,unadjusted,daily,fullHistory}})
      .then(study=>{ if(active)setResult({key,bars,study}) })
      .catch(error=>{ if(active)setResult({key,bars,error:String(error)}) })
    return ()=>{ active = false }
  },[key,enabled,period,bars,code,exchange,observed,raw,major,archived,confirmations,unadjusted,daily,fullHistory])
  const current = result?.key === key && result.bars === bars ? result : undefined
  return {study:enabled ? current?.study : undefined, error:enabled ? current?.error : undefined,
    pending:enabled && !!period && !!bars?.length && !current}
}

const pct = (value?:number|null) => value == null ? "—" : `${(value * 100).toFixed(1)}%`
const price = (value?:number|null) => value == null ? "—" : value.toFixed(2)

export function currentObservation(event:StructureEvent, through?:string|null) {
  return event.period==="day" && event.confirmed===through && event.level==="观察" &&
    (event.state==="观察" || event.state==="回放未通过") && !!setupTag(event.kind)
}

export function StructureAdvice({study, error, pending, period, major, focus}: {
  study?:Study; error?:string; pending:boolean; period?:StructurePeriod; major:boolean; focus?:StructureFocus
}) {
  if (!period) return <p className="sr-meta">当前图表粒度暂无同周期的结构信号。</p>
  if (error || pending || !study) return <p role="status" className="sr-meta">{error || (pending ? "正在验证结构信号…" : "数据不足，暂无此周期的完整K线。")}</p>
  const valid = study.events.filter(event=>(event.state==="已确认"||event.state==="日线通过") && event.confirmed===study.through)
  const active = ["风险","S+","S","B+","B"].map(level=>valid.find(event=>event.level===level)).find(Boolean)
  const candidate = !active && study.events.find(e=>currentObservation(e,study.through))
  const review = reviewLines(active || candidate || undefined)
  const history = focus ? study.events.find(event=>event.id===focus.id) : undefined
  const reconstructed = study.events.some(e=>e.level==="结构" || e.level==="买形" || e.state==="历史评级")
  const checked = reconstructed ? study.statistics : study.research?.full ?? study.statistics
  return <div className="sr-value-summary-details" aria-label="智能买卖点建议">
    <p><strong>{major || active?.level==="风险" ? "风险提示，复核持仓与支撑"
      : active?.level==="S+" ? "有持仓时评估减仓或退出" : active?.level==="S" ? "有持仓时关注止盈"
      : active?.state==="日线通过" ? "日线 "+active.level+" · 只作技术复核" : active?.executable ? "可考虑买入" : active?.level.startsWith("B") ? "下一交易日观察" : candidate ? setupName(candidate.kind)+" · 仅观察" : "继续等待"}</strong>
      {" · "}{major ? "存在需核查的重大风险" : active?.state==="日线通过"?active.reason:active?.evidence || (candidate && candidate.reason) || study.issue}</p>
    {review.length>0 && <details>
      <summary>同类买点的盈利验证</summary>
      {review.map(line=><p className="sr-meta" key={line}>{line}</p>)}
      <p className="sr-meta">前段至少 60 笔，留出期至少 20 笔，合计至少 30 个信号日。前后两段按笔和按日的平均净收益都要大于零，前段最差 5% 附近的浮亏不能超过 15%。</p>
    </details>}
    <p className="sr-meta">结构策略 · {structurePeriods[period]} · 数据截至 {study.through || "—"} ·
      本股{reconstructed?"前复权模拟":study.research?"不复权":""}回放 {checked.settled} 笔已结清 · 净盈利率 {pct(checked.win)} · 平均净收益 {pct(checked.mean)} ·
      平均最大浮亏 {pct(checked.avgDraw)} · 信号净盈亏比 {price(active?.net ?? (candidate ? candidate.net : null))}</p>
    {focus?.id && (!history || history.state!==focus.state || history.level!==focus.level) &&
      <p className="sr-meta">信号状态已更新 · {history?.reason || "当前快照没有对应记录"}</p>}
    {(study.events.length > 0 || !!study.checks?.length) && <details>
      <summary>查看确认时间与回放证据</summary>
      {study.research && <p>本股不复权日线研究截至 {study.research.through} · 前 {study.research.warmup} 笔结清后向前观察，
        后续结清 {study.research.forward.settled} 笔 · 盈利率下限 {pct(study.research.forward.wilson)} · 平均净收益 {pct(study.research.forward.mean)}。
        仅用于复盘，未通过全市场可比样本验证。</p>}
      {study.checks?.length ? <dl>{study.checks.map(check=><div key={check.name}><dt>{check.name} · {check.state}</dt><dd>{check.definition}</dd></div>)}</dl> : null}
      <ul>{(focus && history ? [history,...study.events.slice(-12).filter(event=>event.id!==history.id)] : study.events.slice(-12).reverse())
        .map(event=><li key={event.id} id={`structure-${event.id}`}>
          {event.level==="买形"?"B形态":event.level} · {event.period==="day"?setupName(event.kind):event.kind} · {event.state} · 结构 {event.occurred} · 确认 {event.confirmedAt || event.confirmed} · {event.evidence} · {event.reason}
          {event.replay && <> · 模拟重建 · 入 {event.replay.entered || "—"} · 出 {event.replay.exited || "—"}{event.replay.fill && <> · {event.replay.fill.shares} 股 · 买入参考 {price(event.replay.fill.open)} 元 · 退出参考 {price(event.replay.fill.exit)} 元</>} · 净收益 {pct(event.replay.netReturn)} · {event.replay.reason}</>}
          {event.comparisons?.map(sample=><span key={sample.horizon}> · {sample.horizon}日对照 {pct(sample.netReturn)}（{sample.reason}）</span>)}
        </li>)}</ul>
      <p className="sr-meta">研究样本期 {(reconstructed?study.from:study.research?.from) || study.from || "—"} 至 {study.through || "—"} · 原始候选 {checked.raw} · 重叠剔除 {checked.overlap} · 未成交 {checked.unfilled} · 未结清 {checked.pending} · 缺资料 {checked.missing} · 条件内成交率 {pct(checked.fillRate)} ·
        Wilson 研究下限 {pct(checked.wilson)} · 中位收益 {pct(checked.median)} · 平均盈利 {pct(checked.avgWin)} · 平均亏损 {pct(checked.avgLoss)} · 尾部浮亏 {pct(checked.tailDraw)} · 最差单笔 {pct(checked.worst)}</p>
    </details>}
  </div>
}

type Candidate = { code:string; signal?:StructureEvent; name:string; odds?:number|null; marketRank?:Ranked; past?:Basis
  evidence?:{pe?:number;pb?:number;peHit:boolean;pbHit:boolean;drawdown:number}
  risk?:{period:string;notices:string;fetched:number}; score?:number; parts?:number[] }
type IndexResult = Basis & {archiveFailed?:boolean;total:number; scopeCount:number; reviewed:number; completed:number; insufficient:number; failed:number; pending:number
  dailySummary?:{stocks:number;bars:number;from:string;extended:number;signals:number;qualified:number;settled:number;pending:number;overlap:number;unfilled:number
    groups:Record<string,{dates:number;history:Stats;test:Stats;split:string;historyDaily?:number;testDaily?:number}>}
  rows:Candidate[]; observations:Candidate[]; noSignal:number; session?:string; checked:string; weights:number[]; remaining:number[]; technical:number; rejected:Record<string,number>
  rankWaiting:boolean; rankCount?:number; rankCutoff?:number; passedOdds:number; refresh:string[] }

export function StructureFilterPanel({filter,setFilter,scope,symbols,minimum,drawdown,drawdownWindow,refreshKey,openStock,onMissingDaily,onOddsOnly,
  busy,scanBusy,onEnrich,onWindow,refreshQuery,stockBusy,onWatch}: {
  filter:StructureFilter; setFilter:(filter:StructureFilter)=>void; scope:string; symbols:string[]
  minimum:number; drawdown:number; drawdownWindow:120|250; refreshKey:string; openStock:(signal:StructureFocus)=>void; onMissingDaily:()=>void
  busy:boolean; scanBusy:boolean; onEnrich:(codes:string[])=>void; onWindow:(value:120|250)=>void; refreshQuery:number
  stockBusy:boolean; onWatch:(code:string,name:string)=>void; onOddsOnly:()=>void
}) {
  const [progress,setProgress] = useState<{key:string; next:number; total:number}>()
  const [result,setResult] = useState<{key:string; data?:IndexResult; error?:string}>()
  const [paused,setPaused] = useState(false)
  const [resume,setResume] = useState(0)
  const [page,setPage] = useState(0)
  const [checkedBootstrap,setCheckedBootstrap] = useState("")
  const [showAll,setShowAll] = useState(false)
  const [riskCheck,setRiskCheck] = useState(0)
  const symbolsKey = JSON.stringify(symbols)
  const needsSignals=filter.level!=="any"
  const daily=needsSignals && filter.period==="day" && !filter.steady && !filter.history && !filter.strict
  const active=needsSignals || !!filter.oddsMode
  const withPercent=filter.oddsMode==="percentile" || filter.oddsMode==="both"
  const withFloor=filter.oddsMode==="fixed" || filter.oddsMode==="both"
  const custom=!!filter.steady && (!withFloor || minimum!==1.2)
  const [prepared,setPrepared]=useState<{key:string;error?:string}>()
  const canUpdate=scope==="market" || scope==="decline" || symbols.length>0
  const prepKey=JSON.stringify([refreshKey,resume])
  useEffect(()=>{
    if (!active || busy || (paused && needsSignals) || prepared?.key===prepKey || filter.history) return
    let live=true
    const timer=window.setTimeout(()=>{void invoke<Basis>("stock_odds_reference",{codes:[],prepare:true})
      .then(()=>{if(live)setPrepared({key:prepKey})})
      .catch(error=>{if(live)setPrepared({key:prepKey,error:String(error)})})},120)
    return ()=>{live=false;window.clearTimeout(timer)}
  },[active,busy,paused,needsSignals,prepKey,prepared?.key,filter.history])
  const pool = useMemo(()=>({scope,symbols:JSON.parse(symbolsKey) as string[],period:filter.period,daily}),[scope,symbolsKey,filter.period,daily])
  const key = JSON.stringify([pool,refreshKey,resume])
  const next = progress?.key===key ? progress.next : 0
  const total = progress?.key===key ? progress.total : undefined
  const dipPeriod=daily && filter.oversold ? filter.dipPeriod??drawdownWindow : drawdownWindow
  const dipDrop=daily ? filter.dipThresholds?.[dipPeriod]??defaultDrawdown[dipPeriod] : 30
  const criteria = useMemo(()=>({level:filter.level,window:filter.window,history:filter.history,executable:!daily && filter.executable,
    oversold:filter.oversold,ratio:(filter.oddsMode ? withFloor : filter.combine) ? minimum : null,
    steady:!!filter.steady,custom,valuationBoth:!!filter.valuationBoth,useReference:!!filter.oddsMode,
    rankPercent:withPercent ? filter.percent??15 : null,drawdown:filter.oversold ? dipDrop/100 : drawdown,drawdownWindow:dipPeriod,
    positiveOnly:daily && !!filter.positiveOnly,sort:filter.sort}),[daily,filter.positiveOnly,filter.level,filter.window,filter.history,filter.executable,filter.oversold,filter.combine,filter.sort,minimum,
      drawdown,dipDrop,dipPeriod,filter.steady,custom,filter.valuationBoth,filter.oddsMode,filter.percent,withFloor,withPercent])
  // Refresh on the first and last batches and periodically, never once per symbol.
  const checkpoint=next===total ? next : Math.floor(next/960)*960
  const queryKey = JSON.stringify([key,criteria,checkpoint,prepared?.key,refreshQuery,scanBusy,busy,riskCheck])
  useEffect(()=>{
    if (!needsSignals || paused || busy || daily && prepared?.key!==prepKey) return
    let live = true
    let timer = 0
    const batch = async (cursor:number, failures = 0) => {
      try {
        const value = await invoke<{next:number;total:number}>("stock_structure_update",{pool,cursor})
        if (!live) return
        setProgress({key,...value})
        if (value.next < value.total) timer = window.setTimeout(()=>void batch(value.next),60)
      } catch (error) {
        if (!live) return
        setResult({key:queryKey,error:String(error)})
        if (failures < 2) timer = window.setTimeout(()=>void batch(cursor,failures+1),1000*(1<<failures))
      }
    }
    void batch(progress?.key===key ? progress.next : 0)
    return ()=>{ live=false; window.clearTimeout(timer) }
    // One background producer per selected stock pool. Filter edits only repeat the read-only query.
  },[key,pool,paused,needsSignals,busy,daily,prepared?.key,prepKey])
  useEffect(()=>{
    if (!active) return
    let live = true
    void invoke<IndexResult>("stock_structure_candidates",{pool,filter:criteria,reviewed:next})
      .then(data=>{if(live)setResult({key:queryKey,data})})
      .catch(error=>{if(live)setResult({key:queryKey,error:String(error)})})
    return ()=>{ live=false }
  },[active,pool,criteria,queryKey])
  useEffect(()=>{
    if (!active || busy || !needsSignals || filter.history || !result?.data?.rows.length) return
    // Recheck expiring risk evidence locally, never trigger downloads.
    const timer = window.setTimeout(()=>setRiskCheck(value=>value+1),60_000)
    return ()=>window.clearTimeout(timer)
  },[active,busy,needsSignals,filter.history,result])
  useEffect(()=>setPage(0),[pool,criteria])
  const current = result?.key===queryKey ? result : undefined
  const data = current?.data
  useEffect(()=>{
    const bootstrapKey = "stock-first-library-v2"
    if (!active || filter.history || !canUpdate || paused || busy || prepared?.key!==prepKey || filter.period!=="day" || checkedBootstrap || !data || data.session || localStorage.getItem(bootstrapKey)) return
    localStorage.setItem(bootstrapKey,"1")
    setCheckedBootstrap(bootstrapKey)
    onMissingDaily()
  },[active,canUpdate,needsSignals,paused,busy,prepared,prepKey,filter.period,checkedBootstrap,withPercent,data,onMissingDaily])
  const change = (value:Partial<StructureFilter>)=>setFilter({...filter,...value})
  const pageSize = 40
  const currentPage = Math.min(page,Math.max(0,Math.ceil((data?.rows.length || 0)/pageSize)-1))
  const waiting=busy || (!filter.history && (prepared?.key!==prepKey || !!prepared?.error)) || !data || data.rankWaiting || (daily && !data.dailySummary) ||
    (needsSignals && !filter.history && !data.fresh && !(daily && filter.window==="last")) ||
    (!filter.history && !!filter.oddsMode && filter.oddsMode!=="any" && !data.fresh)
  const percent=(p:number)=>change({oddsMode:"percentile",percent:p,combine:false})
  const open=(row:Candidate)=>{
    if(!data)return
    const {header,previous,complete,fresh}=data
    const pinned={basis:row.past??{header,previous,complete,fresh},row:row.marketRank}
    const signal=row.signal
    openStock({id:signal?.id??"",code:row.code,confirmed:signal?.confirmed??data.session??"",period:signal?.period??"day",
      state:signal?.state??"",level:signal?.level??"",pinned,daily})
  }
  return <section className="sr-market-scan" aria-label="智能买点筛选">
    {data?.archiveFailed && <p className="sr-meta">本次 B 评级未保存到历史记录。当前筛选结果仍可查看。</p>}
    <div className="sr-actions">
      <button type="button" className={filter.steady&&!custom?"sr-primary":"sr-button"} onClick={()=>setFilter(steadyDefaults)}>稳健低吸</button>
      <button type="button" className={daily?"sr-primary":"sr-button"} onClick={()=>setFilter({...structureDefaults,level:"up"})}>智能买点 · 日线 B/B+</button>
      <button type="button" className={filter.strict&&!filter.steady?"sr-primary":"sr-button"} onClick={()=>setFilter({...structureDefaults,level:"up",strict:true})}>多源严选 · 原规则</button>
      <button type="button" className="sr-button" onClick={()=>setFilter({...structureDefaults,level:"bplus"})}>只看强买点</button>
      <button type="button" className="sr-button" onClick={()=>setFilter({...structureDefaults,level:"up",oversold:true})}>超跌低吸</button>
      <button type="button" className="sr-button" onClick={()=>setFilter(structureDefaults)}>原版筛选</button>
    </div>
    <div className="sr-actions">
      <label>原值博率 <select className="sr-field" value={filter.oddsMode??"legacy"} onChange={e=>{
        const value=e.target.value
        if(value==="legacy"){change({oddsMode:undefined,steady:false,combine:false,minimum:undefined});return}
        change({oddsMode:value as StructureFilter["oddsMode"],percent:filter.percent??15,combine:false})
      }}>
        <option value="legacy">沿用原方案</option><option value="any">不限</option><option value="fixed">仅固定倍数</option>
        <option value="percentile">仅全市场分位</option><option value="both">倍数与分位同时满足</option>
      </select></label>
      {withPercent && <label>全市场前 <input className="sr-field sr-net-threshold" type="number" min="0" max="100" step="any"
        key={filter.percent} defaultValue={filter.percent??15} onKeyDown={e=>{if(e.key==="Enter")e.currentTarget.blur()}}
        onBlur={e=>{const value=e.currentTarget.valueAsNumber;if(value>0 && value<=100)change({percent:value});else e.currentTarget.value=String(filter.percent??15)}}/> %</label>}
      <label>智能买点 <select className="sr-field" value={filter.level} onChange={e=>change({level:e.target.value as StructureFilter["level"],steady:false,
        ...(e.target.value==="any"?{history:false,executable:false,oversold:false,period:"day" as const}:{})})}>
        <option value="any">不限</option><option value="up">B及以上</option><option value="bplus">仅B+</option><option value="b">仅B</option>
      </select></label>
      {active && <label>排序 <select className="sr-field" value={filter.sort} onChange={e=>change({sort:e.target.value as StructureFilter["sort"]})}>
        <option value="signal">{filter.steady?"综合分":needsSignals?"按买点":"按代码"}</option>
        <option value="odds">原值博率从高到低</option><option value="rank">收盘排名从前到后</option></select></label>}
    </div>
    <details open={withPercent || undefined}><summary>全市场分位快捷条件</summary>
      <div className="sr-actions">{[5,10,15,20,25].map(p=><button type="button" key={p} className="sr-button"
        onClick={()=>change({percent:p,oddsMode:withPercent?filter.oddsMode:"percentile",combine:false})}>前{p}%</button>)}</div>
      <div className="sr-actions">{([["提前埋伏",25],["仅分位",15],["极致精选",5]] as const).map(([name,p])=>
        <button type="button" key={p} className="sr-button" onClick={()=>percent(p)}>{name} · 前{p}%</button>)}</div>
    </details>
    {active && <>
      {needsSignals && !filter.history && <p className="sr-meta" role="status">
        <strong>{filter.level==="up"?"B 及以上":filter.level==="bplus"?"仅 B+":"仅 B"}</strong>
        {daily?" · 日线 B 要求确认买入形态、技术净盈亏比至少 1.5 倍、失效价距离不超过 8%，同板块同形态前后两段按笔和按日平均净收益均为正，样本量和回撤达标。B+ 另需至少 2 倍、两段按日等权也盈利及更严格的风险核查。":filter.period==="day"?" · 原规则要求多周期确认、历史表现与风险核查全部达标。":" · 本地市场库仅支持日线评级，其他周期可在个股图查看。"}
        {!filter.oddsMode && (filter.combine?" 同时要求原净值博率大于 "+minimum+" 倍。":" 上方净值博率未参与本次筛选。")}
        日常筛选只读缓存。首次可点「补齐全市场历史日线」，耗时较长，可停止续传。之后点「更新行情并筛选」追加近期数据。
      </p>}
      {filter.steady ? <>
        <p><strong>{custom?"自定义低吸":"稳健低吸"}</strong> · 收盘回撤 ≥ 30% · 五年估值分位 ≤ 30% ·
          {withFloor?" 原值博率 ≥ "+minimum+" 倍 · ":" "}{withPercent?"全市场前 "+filter.percent+"% · ":""}当前日线 B 或 B+ · 最新风险核查通过</p>
        <div className="sr-actions">
          <label>前复权最高收盘价窗口 <select className="sr-field" value={drawdownWindow} onChange={e=>onWindow(Number(e.target.value) as 120|250)}>
            <option value="120">120 个交易日</option><option value="250">250 个交易日</option></select></label>
          <label>五年 PE-TTM / PB <select className="sr-field" value={filter.valuationBoth?"both":"either"} onChange={e=>change({valuationBoth:e.target.value==="both"})}>
            <option value="either">任一达标</option><option value="both">两项都达标</option></select></label>
        </div>
        <p className="sr-meta">回撤从窗口内最高收盘价算起。估值与本股过去五年比较，只看有效正值，每项至少 750 天。原值博率与买点技术净盈亏比分开判断。</p>
      </> : needsSignals && <div className="sr-actions">
        <label>周期 <select className="sr-field" value={filter.period} onChange={e=>change({period:e.target.value as StructurePeriod})}>{Object.entries(structurePeriods).map(([value,label])=><option key={value} value={value}>{label}</option>)}</select></label>
        <label>确认范围 <select className="sr-field" value={filter.window} onChange={e=>change({window:e.target.value as StructureFilter["window"]})}>
          <option value="active">当前有效</option><option value="today">今日新确认</option><option value="last">最近交易日</option>
          <option value="3">近3个交易日</option><option value="5">近5个交易日</option><option value="10">近10个交易日</option>
        </select></label>
        <label><input type="checkbox" checked={filter.history} onChange={e=>change({history:e.target.checked,executable:false})}/> 查看已失效历史</label>
        {daily ? <label><input type="checkbox" checked={!!filter.positiveOnly} onChange={e=>change({positiveOnly:e.target.checked})}/> 只看前后两段按信号日等权也盈利</label>
          : <label><input type="checkbox" checked={filter.executable} onChange={e=>change({executable:e.target.checked,history:false})}/> 仅看当前可执行</label>}
        {!filter.oddsMode && <label><input type="checkbox" checked={filter.combine} onChange={e=>change({combine:e.target.checked})}/> 同时按原值博率筛选</label>}
        <label><input type="checkbox" checked={filter.oversold} onChange={e=>change({oversold:e.target.checked})}/> {daily?"叠加超跌回撤":"二买且近"+drawdownWindow+"根日线回撤≥30%"}</label>
        {daily && filter.oversold && <div className="sr-select">
          <select aria-label="超跌高点周期" className="sr-field" value={dipPeriod} onChange={e=>change({dipPeriod:Number(e.target.value) as DrawdownPeriod})}>
            {drawdownPeriods.map(n=><option key={n} value={n}>{n} 日高点</option>)}
          </select>
          <label>回撤 ≥ <input className="sr-field sr-net-threshold" key={dipPeriod+"-"+dipDrop} type="number" min="0" max="100" step="any"
            defaultValue={dipDrop} onKeyDown={e=>{if(e.key==="Enter")e.currentTarget.blur()}} onBlur={e=>{
              const n=e.target.valueAsNumber
              if(n>=0 && n<=100)change({dipThresholds:{...filter.dipThresholds,[dipPeriod]:n}})
              else e.target.value=String(dipDrop)
            }}/> %</label>
        </div>}
      </div>}
      <div className="sr-actions">
        {needsSignals && <button type="button" className="sr-button" onClick={()=>setPaused(!paused)}>{paused?"继续建立索引":"暂停建立索引"}</button>}
        <button type="button" className="sr-button" disabled={busy || (needsSignals && paused)} onClick={()=>setResume(v=>v+1)}>更新本地索引</button>
        {filter.steady && !!data?.refresh.length && <button type="button" className="sr-button" disabled={scanBusy}
          onClick={()=>onEnrich(data.refresh)}>补充估值与公告（本批 {data.refresh.length} 只）</button>}
      </div>
      {!filter.history && prepared?.key===prepKey && prepared.error && <p role="alert">收盘基准更新失败 · {prepared.error}</p>}
      {current?.error && <p role="alert">{current.error}</p>}
      {busy ? <p role="status">正在更新行情，等待发布收盘基准。</p> : !filter.history && prepared?.key!==prepKey && !paused ? <p role="status">正在核对本地收盘基准…</p> : null}
      {filter.history ? <p className="sr-meta">只看已失效或过期记录。逐条按信号确认前已发布的完整快照比较，不补入今天的排名。</p> : data && !busy && <OddsHeader basis={data}/>}
      <p role="status" className="sr-meta">当前股票池 {data?.total ?? total ?? "—"} · 已检查 {data?.reviewed ?? next} ·
        {needsSignals?"已算结构":"有收盘值"} {data?.completed ?? "—"} · {needsSignals?"日线缺失或不足":"无有效值"} {data?.insufficient ?? "—"} · 待计算 {data?.pending ?? "—"} ·
        失败 {data?.failed ?? "—"} · 命中 {waiting?"待核对":data?.rows.length || (data?.pending || data?.insufficient || data?.failed ? "暂无确认" : 0)} · 行情截至 {data?.session || "未接到市场日线"}</p>
      {data && !waiting && withPercent && !filter.history && <p>全市场有效 {data.header?.valid} → 前{filter.percent}% 有 {data.rankCount} 只（名额 {Math.ceil((data.header?.valid??0)*(filter.percent??15)/100)}，截止 {data.rankCutoff} 倍，含并列） → 当前池与价格条件交集 {data.passedOdds} → 最终 {data.rows.length}</p>}
      {scope==="decline" && <p className="sr-meta">已核实满足近10个交易日下跌超过30%的股票 {data?.scopeCount ?? "—"} 只。</p>}
      {data && !busy && <>
        {!data.total && <p>当前范围尚无可识别股票，可加入自选或切换范围。</p>}
        {filter.steady && !waiting && <div className="sr-meta"><strong>筛选过程 · 核查截至 {data.checked}</strong>
          <p>{["范围","回撤","估值","值博率","有效买点","风险核查","样本外统计"].map((name,i)=>
            <span key={name}>{i>0?" → ":""}{name} {data.remaining[i]}{i>0?"（排除 "+(data.remaining[i-1]-data.remaining[i])+"）":""}</span>)}</p>
          <p>技术净盈亏比另查 · 当前二买低于 B 的 2 倍门槛 {data.technical} 只。B+ 要求至少 2.5 倍。</p>
          <p>入围后按样本外盈利率保守下限、样本外平均净收益、原值博率相对分排序，权重 {data.weights.map(w=>Math.round(w*100)+"%").join(" / ")}。综合分不代表胜率。</p>
        </div>}
        <p className="sr-meta">{Object.entries(data.rejected).map(([reason,count])=>reason+" "+count+" 只").join(" · ")}</p>
      </>}
      {daily && !busy && data?.session && !data.dailySummary && <p role="status">{paused?"已暂停":"正在回放全市场日线"} · {next} / {total??"—"}，首次完成后复用本地结果。</p>}
      {daily && !busy && data?.dailySummary && <section className="sr-value-summary-details">
        <strong>{data.session} · {data.fresh?"日线技术验证":"历史收盘复盘"} {data.rows.length} 只</strong>
        {!data.fresh && filter.window!=="last" && !filter.oddsMode && <button type="button" className="sr-button" onClick={()=>change({window:"last"})}>只看缓存日的技术形态</button>}
        <p>{!data.fresh?"行情已过期。旧形态仅供复盘，点更新行情后再看当前买点。":!data.rows.length?"当前条件下没有通过者。":
          data.rows.some(row=>row.signal?.dailyConsistent===false)?"部分日线 B 按信号日等权后未能持续盈利，仅观察。请逐只查看回放依据。":"日线通过只说明技术条件满足。请逐只核对历史收益和公告风险。"}</p>
        <details><summary>回放依据 · {data.dailySummary.stocks} 只 · {data.dailySummary.bars.toLocaleString("zh-CN")} 根日线 · 结清 {data.dailySummary.settled} 笔</summary>
          <p>最早从 {data.dailySummary.from} 开始，各股长度不同，超过 260 根的有 {data.dailySummary.extended} 只。共发现买入形态 {data.dailySummary.signals} 次，初筛 {data.dailySummary.qualified} 次，重叠 {data.dailySummary.overlap} 次，未成交 {data.dailySummary.unfilled} 次，观察期不足 {data.dailySummary.pending} 次。</p>
          {Object.entries(data.dailySummary.groups).map(([board,group])=><p key={board}>{board} · 前段 {group.history.settled} 笔，平均净收益 {pct(group.history.mean)}，按日等权 {pct(group.historyDaily)} · 从 {group.split||"—"} 起留出 {group.test.settled} 笔，平均净收益 {pct(group.test.mean)}，按日等权 {pct(group.testDaily)}</p>)}
          <p>同板块类型按信号日期切分，前 70% 用于统计，后 30% 单独核验，跨界持仓不参与两段比较。B 要求前段至少 60 笔、总计至少 30 个信号日、后段至少 20 笔，前段最差 5% 附近的浮亏不超过 15%。</p>
          <p>按前复权日线模拟次日开盘成交，买入当日不卖。从可卖日起按前一交易日低点上移保护价，只升不降。最长 20 日，扣除费用和滑点。当前名录有幸存者偏差，无法还原历史公告、实际涨跌停和排队。统计反映同组表现。</p>
        </details>
      </section>}
      {data && !daily && needsSignals && (data.insufficient>0 || data.pending>0 || data.failed>0) && <p className="sr-meta">
        {paused?"索引已暂停。":data.pending?"正在建立本地索引。":"已完成本轮检查。"}历史验证只计算当时资料完整且后来已结清的样本。补日线不能还原当时的风险核查。</p>}
      {data && !busy && needsSignals && !filter.history && filter.period==="day" && <>
        <div className="sr-actions">
          <strong>本地观察 · {data.observations.length} 只</strong>
          {(scope==="market" || scope==="decline") && <button type="button" className="sr-button" onClick={onOddsOnly}>只按净值博率大于 {minimum} 倍筛选</button>}
          {(filter.steady || filter.oversold || filter.combine || filter.oddsMode) && <button type="button" className="sr-button" onClick={()=>setFilter({...structureDefaults,level:"up"})}>查看本范围全部买入形态</button>}
        </div>
        <p className="sr-meta">{data.session} 收盘 · {data.noSignal} 只没有新买入形态。观察名单仅供复核，不计入 B / B+，不表示当前可买。
          {!data.fresh && " 行情待更新，以下为历史快照。"}</p>
        {!!data.observations.length && <details><summary>查看未通过的形态及原因</summary><div className="sr-value-table"><table>
          <thead><tr><th>股票</th><th>原净值博率</th><th>技术净盈亏比</th><th>收盘 / 目标 / 失效价</th><th>未通过原因</th><th>操作</th></tr></thead>
          <tbody>{data.observations.slice(0,showAll?undefined:10).map(row=><tr key={row.code}>
            <th>{row.name} {row.code}</th><td>{price(row.odds)}</td><td>{price(row.signal?.net)}</td>
            <td>{price(row.signal?.entry)} / {price(row.signal?.target)} / {price(row.signal?.stop)}</td><td>{row.signal?.reason}</td>
            <td><button type="button" className="sr-button" disabled={stockBusy} onClick={()=>open(row)}>查看依据</button>
            <button type="button" className="sr-button" onClick={()=>onWatch(row.code,row.name)}>加入自选</button></td>
          </tr>)}</tbody>
        </table>{data.observations.length>10 && <button type="button" className="sr-button" onClick={()=>setShowAll(!showAll)}>{showAll?"收起":"查看全部观察"}</button>}</div></details>}
      </>}
      {data && !daily && data.total>0 && !waiting && !data.rows.length && <p>{needsSignals && data.observations.length ? "正式入围 0 只。观察名单仅展示待复核的形态。" : data.insufficient || data.pending || data.failed ?
        "目前没有可确认的入围股票，仍有资料待补齐。":needsSignals?"当前没有符合条件的智能买点。":"当前范围没有符合值博率条件的股票。"}</p>}
      {data && !waiting && !!data.rows.length && <div className="sr-value-table"><table>
        <thead><tr><th>股票</th><th>收盘原值博率与排名</th>{needsSignals && <><th>买点 / 周期 / 确认时间</th><th>状态与建议</th><th>{daily?"同组前段盈利率 / 笔数":"历史净盈利率 / 样本"}</th><th>技术净盈亏比</th></>}
          {filter.steady && <th>综合分 / 依据</th>}<th>操作</th></tr></thead>
        <tbody>{data.rows.slice(currentPage*pageSize,(currentPage+1)*pageSize).map(row=>{
          const {signal,code,name,evidence,risk}=row
          return <tr key={signal?.id??code}>
            <th>{name} {code}</th><td>{!filter.oddsMode && !row.past && <div>原方案 <OddsAmount value={row.odds}/></div>}<ClosingOdds basis={row.past??data} row={row.marketRank}/></td>
            {signal && <><td>{signal.level} · {structurePeriods[signal.period]} · {signal.confirmedAt || signal.confirmed}</td>
              <td>{signal.state} · {daily?signal.reason:filter.history?"仅供复盘":signal.executable?"复核买入区间":"待开盘确认"}
                {daily && <div>收盘 {price(signal.entry)} · 目标 {price(signal.target)} · 失效 {price(signal.stop)}</div>}</td>
              <td>{pct(signal.statistics?.win)} / {signal.statistics?.settled ?? "—"}</td><td>{price(signal.net)}</td></>}
            {filter.steady && <td><details><summary>{row.score?.toFixed(2)} 分</summary>
              <p>相对分 {row.parts?.map(v=>v.toFixed(2)).join(" / ")}</p>
              <p>回撤 {pct(evidence?.drawdown)} · 五年 PE {pct(evidence?.pe)}{evidence?.peHit?" 达标":""} · PB {pct(evidence?.pb)}{evidence?.pbHit?" 达标":""}</p>
              <p>公告核查 {risk?.fetched?new Date(risk.fetched*1000).toLocaleString():"—"} · 年报 {risk?.period}</p>
            </details></td>}
            <td><button className="sr-button" type="button" disabled={stockBusy} onClick={()=>open(row)}>个股依据</button>
            <button className="sr-button" type="button" onClick={()=>onWatch(code,name)}>加入自选</button></td>
          </tr>
        })}</tbody>
      </table></div>}
      {!waiting && !!data?.rows.length && data.rows.length>pageSize && <div className="sr-actions">
        <button type="button" className="sr-button" disabled={!currentPage} onClick={()=>setPage(currentPage-1)}>上一页</button>
        <span>{currentPage+1} / {Math.ceil(data.rows.length/pageSize)}</span>
        <button type="button" className="sr-button" disabled={(currentPage+1)*pageSize>=data.rows.length} onClick={()=>setPage(currentPage+1)}>下一页</button>
      </div>}
    </>}
  </section>
}

