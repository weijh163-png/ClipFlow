import { createRoot } from "react-dom/client"
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { listen, type UnlistenFn } from "@tauri-apps/api/event"
import { open } from "@tauri-apps/plugin-dialog"
import {
  Bar, Brush, CartesianGrid, ComposedChart, Line, ReferenceArea, ReferenceDot, ReferenceLine, Tooltip, XAxis, YAxis,
  usePlotArea, type BarShapeProps,
} from "recharts"
import { chartPoints, chartRangeIndexes, changeLabel, percentChange, sessionMinute, minuteSessions, sessionBase, sessionPlot, type ChartView, type ChartRange, type ChartPoint, type Point } from "./stock-chart-data"
import { ChartContainer } from "@/components/ui/chart"
import { CouncilMessageBubble } from "@/components/council/message-bubble"
import { assessPrice, historicalPosition, horizons, referenceParams, type ClosePosition, type Horizon, type ValueData, type ValueHistory } from "./stock-value-engine"
import { ValueSummary, ValueWorkbench } from "./stock-value-workbench"
import { StockClosingOdds } from "./stock-odds"
import { simpleDecision, simpleLabels, type SimpleDecision, type SimpleHolding } from "./stock-simple"
import type { Row } from "./stock-selection-engine"
import { StockScreen, ScreenDetails, keys as screenKeys, disciplineAlerts, mergePool, readLocal, screenSettings, writeLocal,
  type HotScan, type Ledger, type ScanScope, type ScreenRow, type ScreenSettings, type WatchItem, type WatchScanResult } from "./stock-screening"
import { MarketScreen, type MarketMode, type MarketProgress, type MarketResult, type MarketScope } from "./stock-market-screen"
import { setupName, setupTag } from "./stock-selection-engine"
import { currentObservation, StructureAdvice, useStructureStudy, type StructureFocus, type StructurePeriod } from "./stock-structure"
import { OfficeSettings, useStockOffice } from "./stock-office"
import { StockMobileSettings, StockSnapshotQr, stockSummaryCard, useStockMobile } from "./stock-mobile"
import "./index.css"
import "./components/council/council.css"
import "./stock-research.css"
import { EtfWatch } from "./stock-etf-watch"

const grains: Record<string, string> = { m1: "1 分钟 K", m5: "5 分钟", m15: "15 分钟", m30: "30 分钟", m60: "60 分钟", day: "日 K", week: "周 K", month: "月 K", rawDay: "不复权日 K", valueDay: "历史前复权日 K", valueMonth: "历史前复权月 K" }
const tabs = ["买卖点研判", "值博率研判", "专家意见", "专家群聊", "技术分析", "基本面", "风险提示", "数据来源"]
const analystNames = {
  market: "市场分析师", social: "舆情分析师", news: "新闻分析师", fundamentals: "基本面分析师",
  policy: "政策分析师", hot_money: "游资追踪师", lockup: "解禁监控师",
}
const roleNames = {
  ...analystNames, quality_gate: "质量复核", bull: "多头研究员", bear: "空头研究员",
  research_manager: "研究主管", trader: "交易分析员", risk_aggressive: "激进型风险专家",
  risk_neutral: "中立型风险专家", risk_conservative: "保守型风险专家", portfolio_manager: "投资组合经理",
}
const defaults = {
  quickModel: "", deepModel: "", debateRounds: 1, riskRounds: 1, deepBudget: 80,
  analysts: Object.keys(analystNames), roleModels: {} as Record<string, string>,
}
type StockModel = { id: string; label: string }
type Status = {
  installed: boolean; problem?: string; configured: boolean
  models: StockModel[]; quick_default: string; deep_default: string
}
type ModelAssessment = {
  id: string; eligible: boolean; tool_ms: number | null; analysis_ms: number | null
  numbers: number; evidence: number; decision: number; issue: string
}
type ModelMatch = { tested_at: string; models: ModelAssessment[]; roles: Record<string, string>; cached?: boolean }
type Series = { source: string; endpoint?: string; adjust: string; volume_unit: string; bars: Point[] }
type Quote = {
  name?: string; price?: number; open?: number; high?: number; low?: number; last_close?: number
  change_pct?: number; amount_wan?: number; limit_up?: number; limit_down?: number; is_stale?: boolean; stale_reason?: string
  minute_volume?: number; minute_volume_unit?: string
  provider_time?: string; pe_ttm?: number; pb?: number; total_mcap_yi?: number
}
type QuoteFeed = { code: string; quote: Quote }
type Snapshot = {
  code: string; name?: string; exchange: string; observed: string; quote: Quote
  series: Record<string, Series>; missing: string[]; phase?: string; live: boolean; quote_source: string; quote_delay: string
  intraday?: { phase: string; live: boolean; cards?: Cards; signal?: string; observation?: IntradayObservation | null }
}
type PriceCard = { low: number; high: number; condition: string; basis: string; evidence?: string }
type Cards = Partial<Record<"buy" | "sell" | "risk", PriceCard>>
type IntradayObservation = { cards: Cards; asOf: string; source: string }
type Expert = { kind: "expert"; role: string; text: string; at?: string }
type ExpertStage = { kind: "expert_stage"; role: string; activity: string }
type ExpertConclusion = { kind: "expert_conclusion"; status: "final" | "partial"; text: string }
type Report = {
  kind: "report"; conclusion: string; markdown: string; degraded: boolean; data: Snapshot
  conclusion_status?: ExpertConclusion["status"] | "unavailable"
  native_markdown?: string
  response_notes?: string[]
  value?: ValueData; screening?: ScreenRow; run?: { period: string; deep: boolean; mode?: string; cached?: boolean; cachedAt?: string }
  cards: Cards; sections: Record<string, string>
  usage?: {
    attempts: number; responses: number; input: number | null; output: number | null
    reasoning: number | null; models: string[]; cost: number | null; seconds: number
    fallbacks?: { from: string; to: string; reason: string }[]
  }
}
type Event = Expert | ExpertStage | ExpertConclusion | Report | { kind: "snapshot"; data: Snapshot; cards?: Cards }
  | { kind: "value"; data: ValueData; period: string; keep_history?: boolean }
  | { kind: "screen" | "scan_row"; data: ScreenRow }
  | { kind: "hot_row"; data: ScreenRow }
  | { kind: "hot_list"; count: number; fetchedAt: string; warnings: string[] }
  | MarketProgress
  | { kind: "progress"; text: string; bytes?: number; completed?: number; total?: number }
  | { kind: "error"; text: string }
type HistoryRow = { id: string; date: string; code: string; name?: string }
type PrimaryTask = "research" | "maintenance" | "other"
type ScreenRun = { cancelled: boolean; watchKey?: string; cancelRequest?: Promise<void> }

function dateLabel(value: string) {
  return new Intl.DateTimeFormat("zh-CN", {
    timeZone: "Asia/Shanghai", dateStyle: "short", timeStyle: "medium", hour12: false,
  }).format(new Date(value))
}

function formatted(value: number | null | undefined, suffix = "") {
  return value == null ? "—" : value.toLocaleString("zh-CN", { maximumFractionDigits: 3 }) + suffix
}

function ExpertFeed({ events, stage, progress, busy, mode, report, conclusion, archived, openSummary }: {
  events: Expert[]; stage?: ExpertStage; progress: string; busy: boolean; mode: "local" | "quick" | "deep"
  report?: Report; conclusion?: ExpertConclusion; archived: boolean; openSummary: () => void
}) {
  const scroll = useRef<HTMLDivElement>(null)
  const following = useRef(true)
  const complete = events.length ? events : Object.entries(report?.sections || {}).flatMap(([role,text]): Expert[] =>
    text.trim() && !(role === "风险评估总结" && text === report?.sections["投资组合经理"])
      ? [{kind:"expert",role,text}] : [])
  useEffect(() => {
    const body = scroll.current
    if (body && following.current) body.scrollTop = body.scrollHeight
  }, [complete.length])
  const summary = busy ? conclusion ? "结论已可查看 · 正在完成报告" : stage ? `${stage.role} · ${stage.activity}` : progress || "正在准备专家研判"
    : report?.run?.cached ? "复用本地专家快照"
    : complete.length ? archived ? "已保存的专家发言" : report?.degraded || !report ? "已保留收到的专家发言" : "专家研判结束"
    : mode === "local" && !archived ? "极速分析使用本地规则。使用「专家深度研判」可查看多位专家发言。"
    : "本次暂无已保存的专家发言。"
  return <section className="sr-panel sr-expert-feed" aria-label="专家群聊">
    <div className="sr-heading"><h2>专家群聊</h2>
      <button type="button" className="sr-button" onClick={openSummary}>查看结论</button></div>
    <p className="sr-meta" role="status">{summary}{complete.length > 0 && ` · ${complete.length} 条发言`}</p>
    {busy && mode==="deep" && <p className="sr-meta">每位专家完成一个环节后，发言会自动出现在这里。</p>}
    {complete.length > 0 && <div className="sr-experts" ref={scroll} tabIndex={0}
      aria-label="专家发言记录" onScroll={event=>{
        const body=event.currentTarget
        following.current=body.scrollHeight-body.scrollTop-body.clientHeight<52
      }}>
      {complete.map((message,index)=><CouncilMessageBubble key={index} speaker={message.role} tone="bg-slate-600">
        <div className="cv-chat-speaker"><strong>{message.role}</strong>
          {message.at && Number.isFinite(Date.parse(message.at)) && <small> · {dateLabel(message.at)}</small>}</div>
        <div className="cv-chat-content">{message.text}</div>
      </CouncilMessageBubble>)}
    </div>}
  </section>
}

function Candle({ x, y, width, height, payload }: BarShapeProps) {
  const bar = payload as Point | undefined
  if (!bar || x == null || y == null || width == null || height == null) return null
  const center = x + width / 2
  const bodyWidth = Math.min(12, Math.max(1, width * .75))
  const color = bar.close >= bar.open ? "#b73846" : "#127450"
  const pixels = (height || 0) / (bar.high - bar.low || 1)
  return <g stroke={color} fill={color}>
    <line x1={center} x2={center} y1={y} y2={y + height} />
    <rect x={center - bodyWidth / 2} y={y + (bar.high - Math.max(bar.open, bar.close)) * pixels}
      width={bodyWidth} height={Math.max(1, Math.abs(bar.open - bar.close) * pixels)} />
  </g>
}

const recentChartWindows = [20, 60, 120, 250]
const maxChartCandles = 320
const noBars: Point[] = []
const noCards: Cards = {}
const chartTimeLabel = (time: string) => time.length > 10 ? time.slice(11,16) : time.slice(5,10)

const changeColor = (change: number | null) => change == null || Math.abs(change) < .005 ? "#617184" : change > 0 ? "#b73846" : "#127450"

function ChangeStrip({points}: {points: ChartPoint[]}) {
  const area = usePlotArea()
  if (!area || !points.length || !area.width) return null
  const step = area.width / points.length
  // Keep the label row separate from highs, lows and trading signals.
  const stagger = step < 56 && step >= 28
  const stride = stagger ? 1 : Math.max(1, Math.ceil(56 / step))
  return <g className="sr-change-strip" pointerEvents="none" textAnchor="middle" fontSize={11} fontWeight={600}>
    {points.map((bar,i) => {
      const offset = points.length - 1 - i
      if (offset % stride) return null
      const x = area.x + step * (i + .5)
      return <g key={bar.time}>
        <text x={x} y={stagger && offset % 2 ? 27 : 13} fill={changeColor(bar.change)}>{changeLabel(bar.change)}</text>
        <line x1={x} x2={x} y1={stagger ? 30 : 17} y2={stagger ? 34 : 22} stroke="#bac7d4" />
      </g>
    })}
  </g>
}

const buyLabel = (level:string, kind:string) => level==="结构" ? setupName(kind)+" · 结构观察" : level === "买形" ? setupName(kind)+" · 技术买点" : level+" · "+kind
const PriceChart = memo(function PriceChart({ snapshot, cards, value, major, archived, focus, minutes, sessions, openSession,
  simpleHolding, saveSimpleHolding, simpleRevision }: {
  minutes?: Series; sessions: Map<string,Point[]>; openSession: (day?: string) => void
  snapshot: Snapshot; cards: Cards; value?: ValueData; major: boolean; archived: boolean; focus?: StructureFocus
  simpleHolding?:SimpleHolding; saveSimpleHolding?:(holding?:SimpleHolding)=>void; simpleRevision?:string
}) {
  const history = value?.history
  const historyBars = history?.bars
  const months = useMemo(() => {
    const result: Point[] = []
    for (const bar of historyBars ?? []) {
      const previous = result.at(-1)
      if (previous && previous.time.slice(0, 7) === bar.time.slice(0, 7)) {
        previous.time = bar.time; previous.close = bar.close; previous.volume += bar.volume
        previous.high = Math.max(previous.high, bar.high); previous.low = Math.min(previous.low, bar.low)
      } else result.push({...bar})
    }
    return result
  }, [historyBars])
  const metadata = {source:history?.source ?? "", adjust:"前复权", volume_unit:/^68[89]/.test(snapshot.code) ? "股" : "手"}
  const series = history?.bars.length ? {...snapshot.series,
    valueMonth:{...metadata, bars:months}, valueDay:{...metadata, bars:history.bars}} : snapshot.series
  const choices = Object.keys(series)
  if (minutes && !choices.includes("m1")) choices.push("m1")
  const viewKey = `stock-chart-view:${snapshot.exchange}:${snapshot.code}`
  const [view, setView] = useState<ChartView>(() => readLocal(viewKey, {}) || {})
  const grain = view.grain && choices.includes(view.grain) ? view.grain : history?.bars.length ? "valueMonth" : choices[0]
  const [showCandles, setShowCandles] = useState(true)
  const [sessionNotice,setSessionNotice] = useState("")
  const [guides, setGuides] = useState(false)
  const [structureOn,setStructureOn] = useState(()=>readLocal("stock-structure-markers",true))
  const [simpleOn,setSimpleOn] = useState<boolean>(()=>focus?.simple ?? (focus?.id ? false : readLocal<boolean>("stock-simple-markers",true)))
  const [simpleResult,setSimpleResult] = useState<{code:string;session?:string;fresh:boolean;ready:boolean;rows:Row[]}>()
  const [showStructures,setShowStructures] = useState(true)
  const [showObservations,setShowObservations] = useState(false)
  useEffect(()=>{
    if(!focus || (focus.simple===undefined && !focus.id))return
    setSimpleOn(focus.simple===true)
    setStructureOn(true)
  },[focus])
  useEffect(()=>{
    if(!simpleOn || !structureOn || archived)return
    let active=true
    let pending=false
    const code=snapshot.code
    async function refresh(){
      if(pending)return
      pending=true
      try {
        const data=await invoke<{session?:string;fresh:boolean;ready:boolean;rows:Row[]}>("stock_quick_selection",
          {pool:{scope:"watch",symbols:[code],period:"day",daily:true}})
        if(active)setSimpleResult({...data,code})
      } catch {
        if(active)setSimpleResult(undefined)
      } finally {pending=false}
    }
    void refresh()
    const timer=window.setInterval(()=>{if(!document.hidden)void refresh()},60_000)
    return ()=>{active=false;window.clearInterval(timer)}
  },[snapshot.code,snapshot.observed,simpleOn,structureOn,archived,simpleRevision])
  const simpleData=!archived && simpleResult?.code===snapshot.code
    && (!simpleResult.session || simpleResult.session<=snapshot.observed.slice(0,10)) ? simpleResult : undefined
  const currentSimpleRow=simpleData?.rows.find(row=>row.code===snapshot.code)
  const simpleSignal:SimpleDecision=major && !archived ? {status:"sell",reason:"存在需核查的重大风险"} :
    simpleDecision(currentSimpleRow,!!simpleData?.ready,!!simpleData?.fresh,simpleHolding)
  const chartPanel = useRef<HTMLElement>(null)
  const pendingBrush = useRef<number>(undefined)
  const entry = grain === "m1" ? minutes ?? series.m1 : series[grain]
  const bars = entry?.bars ?? noBars
  const range = view.ranges?.[grain]
  const {startIndex,endIndex} = chartRangeIndexes(bars, grain, range)
  const bucketSize = Math.max(1, Math.ceil((endIndex - startIndex + 1) / maxChartCandles))
  const points = useMemo(() => chartPoints(bars, startIndex, endIndex, bucketSize), [bars, startIndex, endIndex, bucketSize])
  const structurePeriod: StructurePeriod | undefined = grain === "valueDay" || grain === "valueMonth" || grain === "rawDay" ? "day"
    : grain === "day" || grain === "week" || grain === "m5" || grain === "m15" || grain === "m30" || grain === "m60" ? grain : undefined
  const historical = grain === "valueDay" || grain === "valueMonth"
  const adjustedDaily = historical || grain === "day" && entry?.adjust === "前复权"
  const chartDays = adjustedDaily && historyBars?.length && historyBars.at(-1)!.time >= (entry?.bars.at(-1)?.time ?? "")
    ? historyBars : entry?.bars
  const confirmations = useMemo(()=>Object.fromEntries((["week","m60","m15","m5"] as const).flatMap(period=>{
    const available = snapshot.series[period]?.bars
    return available?.length ? [[period,available.slice(-512)] as const] : []
  })),[snapshot.series])
  const structure = useStructureStudy({code:snapshot.code,exchange:snapshot.exchange,period:structurePeriod,
    observed:snapshot.observed,bars:chartDays,
    unadjusted:structurePeriod==="day" && snapshot.series.rawDay?.adjust==="不复权" ? snapshot.series.rawDay.bars : undefined,
    raw:entry?.adjust==="不复权",major,archived,enabled:structureOn&&!simpleOn,confirmations,daily:focus?.daily??true,
    fullHistory:adjustedDaily})
  const markers = useMemo(()=>{
    type Event=NonNullable<typeof structure.study>["events"][number]
    const found = new Map<string,{event:Event; time:string; y:number; index:number; sell:boolean}>()
    const details=new Map<string,Event[]>()
    const structural=(event:Event)=>event.level==="结构" || (!event.screening && currentObservation(event,structure.study?.through))
    const priced=(event:Event)=>event.level==="买形" || (!!event.screening && currentObservation(event,structure.study?.through))
    const rank=(event:Event)=>event.id===focus?.id?10:priced(event)?5:structural(event)?1:["观察","结构","风险","S","S+","买形","B","B+"].indexOf(event.level)
    let structures=0,patterns=0,graded=0,sells=0,totalBuys=0
    for (const event of structure.study?.events ?? []) {
      if(structural(event) && !showStructures && event.id!==focus?.id)continue
      if(structural(event) || priced(event) || event.level.startsWith("B"))totalBuys++
      if (event.level==="观察" && !showObservations && event.id!==focus?.id && !currentObservation(event,structure.study?.through)) continue
      const stamp=(value:string)=>grain==="valueMonth"?value.slice(0,7):value
      const date=stamp(event.confirmed)
      let lo=0,hi=points.length
      while(lo<hi){const mid=(lo+hi)>>>1;if(stamp(points[mid].time)<date)lo=mid+1;else hi=mid}
      const point=points[lo]
      if(!point || stamp(point.from)>date)continue
      const events=details.get(point.time)??[]
      events.push(event)
      details.set(point.time,events)
      const sell=!structural(event) && event.level!=="观察" && event.level!=="买形" && !event.level.startsWith("B")
      if(structural(event))structures++
      if(priced(event))patterns++
      if(event.level.startsWith("B"))graded++
      if(event.level.startsWith("S"))sells++
      const key = `${point.time}:${sell}`
      const previous = found.get(key)
      if (previous && rank(previous.event)>rank(event)) continue
      found.set(key,{event,time:point.time,y:sell ? point.high : point.low,index:lo,sell})
    }
    const labels=new Set<string>()
    const gap=Math.max(1,Math.ceil(points.length/30))
    const last=[-gap,-gap]
    // Keep every bucket in the tooltip. Thin only overlapping labels on the same side.
    const dots=[...found.values()].sort((a,b)=>a.index-b.index)
    for(const dot of dots){
      const side=Number(dot.sell)
      if(dot.index-last[side]<gap && rank(dot.event)<6)continue
      if(rank(dot.event)<6 && dots.some(other=>other.sell===dot.sell && Math.abs(other.index-dot.index)<gap && rank(other.event)>rank(dot.event)))continue
      labels.add(dot.event.id)
      last[side]=dot.index
    }
    return {dots,labels,details,structures,patterns,graded,sells,totalBuys}
  },[structure.study,points,grain,focus?.id,showObservations,showStructures])
  useEffect(()=>{
    if (!focus?.id || focus.code!==snapshot.code) return
    const target = focus.period==="day" ? historyBars?.length ? "valueDay" : snapshot.series.day ? "day" : "rawDay" : focus.period
    const targetBars = target==="valueDay" ? historyBars : snapshot.series[target]?.bars
    const index = targetBars?.findIndex(bar=>bar.time===focus.confirmed) ?? -1
    if (!targetBars?.length) return
    setStructureOn(true)
    if (index >= 0) {
      const from = targetBars[Math.max(0,index-35)].time
      const through = targetBars[Math.min(targetBars.length-1,index+12)].time
      setView(previous=>({grain:target,ranges:{...previous.ranges,[target]:{from,through}}}))
    } else setView(previous=>previous.grain===target ? previous : {...previous,grain:target})
    chartPanel.current?.scrollIntoView({block:"start"})
  },[focus,historyBars,snapshot.code,snapshot.series])
  useEffect(() => { writeLocal(viewKey, view) }, [viewKey, view])
  useEffect(() => () => window.clearTimeout(pendingBrush.current), [grain, bars, range])
  const quantiles = useMemo(() => historical && history && guides
    ? historicalPosition(history,{label:"近 3 年",years:3}) : undefined, [historical, history, guides])
  if (!entry) return null
  const plan = value?.plans?.base?.fields
  const overlays: [string, number | undefined][] = entry.adjust === "不复权" && guides ? [
    ["第一目标",plan?.target?.value], ["第二目标",plan?.target2?.value], ["执行止损",plan?.stop?.value],
    ["下行参考",plan?.downside?.value],
  ] : []
  if (quantiles) overlays.push(...quantiles.q.map((point, index): [string,number] =>
    [`${[20,50,80][index]}% 历史分位价`,point]))
  const chooseRange = (nextGrain: string, nextRange: ChartRange) => {
    window.clearTimeout(pendingBrush.current)
    setView(previous => ({ grain:nextGrain, ranges:{...previous.ranges,[nextGrain]:nextRange} }))
  }
  const applyBrush = ({startIndex:first, endIndex:last}: {startIndex?: number; endIndex?: number}) => {
    window.clearTimeout(pendingBrush.current)
    if (first == null || last == null || (first === startIndex && last === endIndex)) return
    const from = bars[first]?.time, through = bars[last]?.time
    if (from && through) chooseRange(grain, {from,through})
  }
  const intraday = grain === "m1"
  const daily = grain === "day" || grain === "valueDay" || grain === "rawDay"
  const inspect = (bar?: ChartPoint) => {
    if (!bar) return
    if (bar.from !== bar.time) {
      chooseRange(grain,{from:bar.from,through:bar.time})
    } else if (daily) {
      const day = bar.time.slice(0,10)
      setSessionNotice(sessions.has(day) ? "" : day + " 没有分钟记录，请选择有分时数据的日期。")
      if (sessions.has(day)) openSession(day)
    }
  }
  const tail = points.at(-1)
  const simpleDot = simpleOn && structureOn && adjustedDaily && simpleData?.fresh && simpleData.session && simpleSignal.status!=="wait"
    ? points.find(point=>point.from<=simpleData.session! && point.time>=simpleData.session!) : undefined
  return <section id="stock-kline" ref={chartPanel} className="sr-panel sr-market-chart" aria-label="行情图">
    <div className="sr-heading">
      <div className="sr-segments" aria-label="行情粒度">
        <button type="button" onClick={()=>{setSessionNotice(""); openSession()}}>分时线</button>
        {choices.map(choice => <button key={choice} aria-pressed={grain === choice} onClick={() => {setSessionNotice("");setView(previous=>({...previous,grain:choice}))}}>{grains[choice]}</button>)}
      </div>
      {intraday && <button className="sr-button" onClick={() => setShowCandles(!showCandles)}>{showCandles ? "分钟收盘连线" : "切换 K 线"}</button>}
      {(historical || entry.adjust === "不复权" && value) &&
        <button className="sr-button" aria-pressed={guides} onClick={() => setGuides(!guides)}>参考线</button>}
      <button className="sr-button" type="button" aria-pressed={structureOn} onClick={()=>{
        setStructureOn(!structureOn)
        writeLocal("stock-structure-markers",!structureOn)
      }}>智能买卖点 · {structureOn?"开":"关"}</button>
      {structureOn && <button type="button" className="sr-button" aria-pressed={simpleOn} onClick={()=>{
        setSimpleOn(!simpleOn);writeLocal("stock-simple-markers",!simpleOn)
      }}>{simpleOn?"极简买卖 · 开":"极简买卖 · 关"}</button>}
      {structureOn && !simpleOn && adjustedDaily && <button type="button" className="sr-button" aria-pressed={showStructures}
        onClick={()=>setShowStructures(value=>!value)}>结构 B 点 · {showStructures?"开":"关"}</button>}
      {structureOn && !simpleOn && <button type="button" className="sr-button" aria-pressed={showObservations}
        onClick={()=>setShowObservations(enabled=>!enabled)}>其他观察</button>}
    </div>
    {structureOn && simpleOn && <div className="sr-value-summary-details" aria-label="极简收盘信号">
      <p><strong className={"sq-simple-"+simpleSignal.status}>{simpleLabels[simpleSignal.status]}</strong>
        {" · "}{archived?"历史报告，等待当前行情":simpleSignal.reason}
        {simpleData?.session && <small> · {simpleData.session} 收盘</small>}</p>
      {(simpleSignal.plan || simpleHolding) && <p className="sr-meta">
        {!simpleHolding && simpleSignal.plan && <>买入上限 {formatted(simpleSignal.plan.ceiling," 元")} · </>}
        目标 {formatted(simpleHolding?.target??simpleSignal.plan?.target," 元")} · 失效 {formatted(simpleHolding?.stop??simpleSignal.plan?.stop," 元")}
        {simpleSignal.plan && !simpleHolding && <> · 扣费后盈亏比 {simpleSignal.plan.net.toFixed(2)} 倍</>}
      </p>}
      {simpleSignal.validation && <details><summary>查看历史技术验证</summary>
        <p>前段 {simpleSignal.validation.training} 笔，平均 {formatted(simpleSignal.validation.trainMean==null?undefined:simpleSignal.validation.trainMean*100,"%")}，留出期 {simpleSignal.validation.holdout} 笔，平均 {formatted(simpleSignal.validation.testMean==null?undefined:simpleSignal.validation.testMean*100,"%")}。</p>
      </details>}
      {simpleSignal.status==="buy" && simpleSignal.plan && simpleData?.session && saveSimpleHolding &&
        <button className="sr-button" onClick={()=>saveSimpleHolding({session:simpleData.session!,target:simpleSignal.plan!.target,stop:simpleSignal.plan!.stop})}>跟踪买入计划</button>}
      {simpleHolding && !archived && saveSimpleHolding && <button className="sr-button" onClick={()=>saveSimpleHolding(undefined)}>结束跟踪</button>}
      <small className="sr-meta">收盘研究信号。买入前复核次日价格，未来收益存在风险。</small>
    </div>}
    {structureOn && !simpleOn && <StructureAdvice {...structure} period={structurePeriod} major={major} focus={focus} />}
    {historical && <div className="sr-segments sr-chart-windows" aria-label="历史图表范围">
      {recentChartWindows.map(days=><button key={days} type="button"
        aria-pressed={grain === "valueDay" && !!range && "days" in range && range.days === days}
        onClick={()=>chooseRange("valueDay", {days})}>近 {days} 个交易日</button>)}
      <button type="button" aria-pressed={startIndex === 0 && endIndex === entry.bars.length - 1}
        onClick={()=>chooseRange(grain, {all:true})}>全区间</button>
    </div>}
    {adjustedDaily && structureOn && !simpleOn && structure.study && <div className="sr-meta">
      <div className="sr-actions">本区间
        <strong style={{color:"#3973a5"}}>◇ 结构观察 {markers.structures} 个</strong>
        <strong style={{color:"#ae3544"}}>△ 价位达标 {markers.patterns} 个</strong>
        <span>▲ B / B+ 验证记录 {markers.graded} 个</span>
        <strong style={{color:"#147455"}}>▼ 卖出提醒 {markers.sells}</strong>
      </div>
      <p>B1 下跌减弱 · B2 回踩企稳 · B3 突破回踩。标在确认日，◇ 只说明走出了形态，△ 另过了技术价位门槛，▲ 才有验证记录。</p>
      {markers.structures+markers.graded+markers.patterns===0 && (markers.totalBuys>0
        ? <button type="button" className="sr-button" onClick={()=>chooseRange(historyBars?.length?"valueDay":"day",{all:true})}>查看全区间 {markers.totalBuys} 个标记</button>
        : <p>这段数据没有符合条件的买点。可打开「其他观察」查看未达标的形态。</p>)}
    </div>}
    {adjustedDaily && structureOn && !simpleOn && markers.structures+markers.graded+markers.patterns>0 && <details>
      <summary>按日期定位 B 点和形态</summary>
      <div className="sr-actions">{[...markers.details.values()].flat().filter(e=>e.level==="结构" || currentObservation(e,structure.study?.through) || e.level==="买形" || e.level.startsWith("B")).map(e=>
        <button type="button" key={e.id} className="sr-button" onClick={()=>{
          const daily=chartDays??[]
          const i=daily.findIndex(b=>b.time===e.confirmed)
          if(i>=0)chooseRange(historyBars===chartDays?"valueDay":"day",{from:daily[Math.max(0,i-39)].time,through:daily[Math.min(daily.length-1,i+20)].time})
        }}>{e.confirmed} · {buyLabel(e.level,e.kind)}</button>)}</div>
    </details>}
    <div className="sr-actions sr-change-summary">
      {tail && <strong>{tail.from !== tail.time && tail.from + " 至 "}{tail.time}　收 {formatted(tail.close)}　
        <span style={{color:changeColor(tail.change)}}>{tail.from === tail.time ? "涨跌幅" : "区间涨跌幅"} {changeLabel(tail.change)}</span></strong>}
      <button type="button" className="sr-button" onClick={()=>chooseRange(grain,{days:12})}>近 12 根</button>
      {!historical && <button type="button" className="sr-button" onClick={()=>chooseRange(grain,{all:true})}>全区间</button>}
    </div>
    <p className="sr-meta">{bucketSize > 1 ? "全景显示区间涨跌幅，点击聚合柱放大。" : "涨跌幅按上根收盘价计算，悬停查看每根明细。"}
      {daily && bucketSize === 1 && sessions.size > 0 && "点击日 K 查看分时线，已有 " + [...sessions.keys()].join("、") + " 的分钟数据。"}
    </p>
    {daily && sessionNotice && <p className="sr-meta" role="status">{sessionNotice}</p>}
    {/* Overlay volume and price on the same time slot so the wick, change and tooltip align. */}
    <ChartContainer config={{}} className="sr-chart">
      <ComposedChart key={grain} data={points} barCategoryGap="10%" barGap="-80%" margin={{ top: 45, right: 32, left: 0, bottom: 14 }}
        onClick={({activeTooltipIndex:index})=>{if(index != null) inspect(points[Number(index)])}}>
        <ChangeStrip points={points} />
        <CartesianGrid vertical={false} stroke="#e3e8ee" />
        <XAxis dataKey="time" minTickGap={48}
          tickFormatter={historical && (bucketSize > 1 || grain==="valueMonth") ? (label: string) => label.slice(0, 7) : chartTimeLabel} />
        <YAxis yAxisId="price" width={62} tickFormatter={(v:number)=>Number(v).toFixed(2)} domain={["dataMin", "dataMax"]} />
        <YAxis yAxisId="volume" hide domain={[0, (max: number) => max * 5 || 1]} />
        <Tooltip cursor={{ stroke: "#91a4b8" }} content={({ active, payload }) => {
          const bar = payload?.[0]?.payload as ChartPoint | undefined
          if (!active || !bar) return null
          return <div className="sr-tooltip">
            <strong>{bar.from === bar.time ? bar.time : `${bar.from} 至 ${bar.time}`}</strong>
            <div style={{color:changeColor(bar.change)}}><strong>{bar.from === bar.time ? "涨跌幅" : "区间涨跌幅"} {changeLabel(bar.change)}</strong>
              {bar.change == null ? " · 缺少有效前收" : " · 前收 " + formatted(bar.base)}</div>
            <div>开 {formatted(bar.open)} · 收 {formatted(bar.close)}</div>
            <div>高 {formatted(bar.high)} · 低 {formatted(bar.low)}</div>
            <div>量 {formatted(bar.volume)}（{entry.volume_unit}）</div>
            {markers.details.get(bar.time)?.map(e=><div key={e.id}>
              {e.confirmed} · {buyLabel(e.level,e.kind)} · {e.state}
              {e.net!=null && <> · 净盈亏比 {e.net.toFixed(2)} 倍</>}
              {(e.level==="买形" || e.level.startsWith("B")) && <> · 目标 {formatted(e.target??undefined)} · 失效 {formatted(e.stop??undefined)}</>}
              {setupTag(e.kind) && <><p>{e.evidence}</p><p>{e.reason}</p></>}
            </div>)}
          </div>
        }} />
        <Bar yAxisId="volume" dataKey="volume" fill="#cbd6e0" maxBarSize={16} isAnimationActive={false} />
        {intraday && !showCandles
          ? <Line yAxisId="price" dataKey="close" stroke="#4b729b" dot={points.length === 1} isAnimationActive={false} />
          : <Bar yAxisId="price" dataKey="range" shape={Candle} isAnimationActive={false} />}
        <Line yAxisId="price" dataKey="ma" stroke="#927538" strokeDasharray="5 3" dot={false} isAnimationActive={false} />
        {entry.adjust === "不复权" && Object.entries(cards).map(([key, card]) =>
          <ReferenceArea key={key} yAxisId="price" y1={card.low} y2={card.high} fill="#5478a4" fillOpacity={.14} />
        )}
        {overlays.map(([label, y]) => y != null && <ReferenceLine key={label} yAxisId="price" y={y} ifOverflow="extendDomain"
          stroke="#667e96" strokeDasharray="4 4" label={{ value: label, position: "insideTopRight", fontSize: 10 }} />)}
        {markers.dots.map(({event,time,y,sell})=>{
          const buy = !sell
          const shape = event.level==="结构" || (!event.screening && currentObservation(event,structure.study?.through))
          const priced = event.level==="买形" || (!!event.screening && currentObservation(event,structure.study?.through))
          const color = shape ? "#3973a5" : priced ? "#b53642" : event.state==="已失效" || event.state==="已过期" ? "#77838d"
            : event.level==="观察" ? "#607284" : buy ? "#b53642" : event.level==="S+" ? "#13735b" : event.level==="S" ? "#a65c12" : "#745304"
          const tag = event.period==="day" ? setupTag(event.kind) : undefined
          const label = shape ? "◇ "+(tag??"B") : priced ? "△ "+(tag??"B") : event.level==="风险" ? "⚠ 风险" : event.level==="观察" ? "○ "+(tag??"")+"观察" : `${buy?"▲":"▼"} ${event.level}`
          return <ReferenceDot key={event.id} yAxisId="price" x={time} y={y} r={event.id===focus?.id ? 5 : 3}
            fill={shape || priced?"white":color} stroke={color} label={markers.labels.has(event.id)?{value:label,position:buy?"bottom":"top",fill:color,fontSize:11}:undefined} />
        })}
        {simpleDot && <ReferenceDot yAxisId="price" x={simpleDot.time}
          y={simpleSignal.status==="buy"?simpleDot.low:simpleDot.high} r={5}
          fill={simpleSignal.status==="buy"?"#b22d3b":"#147455"}
          label={{value:simpleSignal.status==="buy"?"B":"S",position:simpleSignal.status==="buy"?"bottom":"top",
            fill:simpleSignal.status==="buy"?"#b22d3b":"#147455",fontSize:13}}/>}
      </ComposedChart>
    </ChartContainer>
    {bars.length > 1 && <ChartContainer config={{}} className="sr-chart-range">
      <ComposedChart key={grain} data={bars} margin={{ top: 0, right: 20, left: 54, bottom: 0 }}>
        <Brush dataKey="time" height={26} stroke="#adc0d3" startIndex={startIndex} endIndex={endIndex}
          onChange={indexes => {
            window.clearTimeout(pendingBrush.current)
            pendingBrush.current = window.setTimeout(() => applyBrush(indexes), 160)
          }}
          onDragEnd={applyBrush} />
      </ComposedChart>
    </ChartContainer>}
    {bars[startIndex] && bars[endIndex] && <p className="sr-meta">当前区间 {bars[startIndex].time} 至 {bars[endIndex].time} · {endIndex - startIndex + 1} 根
      {bucketSize > 1 && ` · 全景聚合，每根最多 ${bucketSize} 个周期`}</p>}
    <p className="sr-meta">{entry.source} · {entry.adjust} · 5 根均线 · 成交量单位：{entry.volume_unit}</p>
    {historical && history && <p className="sr-meta">{history.from} 至 {history.through} · {history.bars.length.toLocaleString("zh-CN")} 根日线 ·
      {history.fullCoverage ? " 已覆盖上市日" : ` ${history.issue || "上市以来范围待核对"}`}</p>}
  </section>
})

function PriceCards({ cards }: { cards: Cards }) {
  return <div className="sr-cards">
    {([["buy", "买入观察区"], ["sell", "卖出观察区"], ["risk", "风险警戒位"]] as const).map(([key, title]) => {
      const card = cards[key]
      return <div className="sr-panel sr-price-card" key={key}>
        <h3>{title}</h3>
        {card ? <>
          <strong>{formatted(card.low)}{card.low !== card.high && `–${formatted(card.high)}`} 元</strong>
          <p>{card.condition}</p><p className="sr-meta">{card.basis}</p>
          {card.evidence && <p className="sr-meta">行情核对 · {card.evidence}</p>}
        </> : <p className="sr-meta">暂不具备有效研判条件</p>}
      </div>
    })}
  </div>
}

const sessionTicks = new Map([[0,"09:30"], [60,"10:30"], [120,"11:30 / 13:00"], [181,"14:00"], [241,"15:00"]])
const intradayColors = { buy: "#24785e", sell: "#a5701f", risk: "#b22d3b" } as const

function intradayPollingWindow() {
  const beijing = new Date(Date.now() + 28_800_000)
  const minute = beijing.getUTCHours() * 60 + beijing.getUTCMinutes()
  return beijing.getUTCDay() > 0 && beijing.getUTCDay() < 6 &&
    ((minute >= 570 && minute <= 690) || (minute >= 780 && minute <= 900))
}

function IntradayPanel({ snapshot, quote, archived, now, feedError, observation, sessions, selected, select, rawDays, retry, retrying }: {
  retry?: () => void; retrying: boolean
  sessions: Map<string,Point[]>; selected?: string; select: (day?: string) => void; rawDays: Point[]
  snapshot: Snapshot; quote: Quote; archived: boolean; now: number; feedError?: string; observation?: IntradayObservation | null
}) {
  const [sellable, setSellable] = useState(false)
  const series = snapshot.series.m1
  const latest = [...sessions.keys()].at(-1)
  const day = selected && sessions.has(selected) ? selected : latest
  const reviewing = day !== latest
  const rows = day ? sessions.get(day) ?? noBars : noBars
  const last = rows.at(-1)
  const points = useMemo(() => sessionPlot(rows), [rows])
  const delay = last ? now - Date.parse(last.time.replace(" ", "T") + ":00+08:00") : Infinity
  const session = snapshot.intraday
  const clock = new Date(now + 28_800_000)
  const minute = clock.getUTCHours() * 60 + clock.getUTCMinutes()
  const stillTrading = session?.phase === "上午连续竞价" && minute >= 570 && minute < 690
    || session?.phase === "下午连续竞价" && minute >= 780 && minute < 897
  const live = !reviewing && !archived && !!session?.live && stillTrading && delay >= 0 && delay <= 180_000
  const cards = live ? session.cards ?? {} : {}
  const dailyObservation = session?.observation ?? observation
  const observationAge = dailyObservation?.asOf
    ? now + 28_800_000 - Date.parse(dailyObservation.asOf + "T00:00:00Z") : Infinity
  const showObservation = dailyObservation && (archived || observationAge >= 0 && observationAge < 8 * 86_400_000)
  const sameDay = day === snapshot.observed.slice(0, 10)
  const previousClose = day ? sessionBase(day,quote,rawDays) : undefined
  const change = last && percentChange(last.close,previousClose)
  const quoteTime = quote.provider_time ?? ""
  const quoteAge = now - Date.parse(quoteTime.replace(" ", "T") + "+08:00")
  const slot = sessionMinute(quoteTime)
  const marker = !archived && last && day === quoteTime.slice(0, 10) && quoteTime >= last.time &&
    slot >= 0 && quoteAge >= -3000 && quoteAge <= 45_000 && !quote.is_stale && typeof quote.price === "number"
    ? { x:Math.min(241, slot + Number(quoteTime.slice(17, 19))/60), y:quote.price } : undefined
  return <section id="stock-intraday" className="sr-panel sr-intraday" aria-label="个股分时走势与买卖点">
    <div className="sr-heading"><div className="sr-actions"><h2>分时线</h2>
      {sessions.size > 1 && <select aria-label="分时日期" className="sr-field" value={day} onChange={e=>select(e.target.value)}>
        {[...sessions.keys()].reverse().map(date=><option key={date} value={date}>{date}{date===latest?" · 最新":""}</option>)}
      </select>}
      {last && <strong style={{color:changeColor(change??null)}}>{formatted(last.close," 元")}　{change != null ? changeLabel(change) : "缺少昨收"}</strong>}
      <button type="button" className="sr-button" onClick={()=>document.getElementById("stock-kline")?.scrollIntoView()}>看 K 线</button>
    </div>
      <span className="sr-meta">{day ? `${day} · ${archived || !sameDay ? "历史分时" : "当日分时"} · 更新至 ${last?.time.slice(11)}` : "暂无分钟行情"}</span>
    </div>
    {!reviewing && !archived && snapshot.exchange !== "BJ" && <p className="sr-meta">交易时段报价约 3 秒更新，分钟线约 15 秒更新。{marker && ` 蓝点为最新报价 ${quoteTime.slice(11)}。`}{feedError && ` ${feedError}`}</p>}
    {series && last ? <>
      <ChartContainer config={{}} className="sr-chart sr-intraday-chart">
        <ComposedChart data={points} margin={{ top: 10, left: 0, right: 30, bottom: 0 }}>
          <CartesianGrid vertical={false} stroke="#e3e8ee" />
          <XAxis dataKey="minute" type="number" domain={[0, 241]} ticks={Array.from(sessionTicks.keys())}
            tickFormatter={(value: number) => sessionTicks.get(value) ?? ""} />
          <YAxis yAxisId="price" width={54} domain={["dataMin", "dataMax"]} />
          <YAxis yAxisId="volume" hide domain={[0, (max: number) => max * 5 || 1]} />
          <Tooltip filterNull cursor={{ stroke: "#91a4b8" }} content={({ active, payload }) => {
            const bar = payload?.[0]?.payload as Point | undefined
            const move = bar && percentChange(bar.close,previousClose)
            return active && bar?.time ? <div className="sr-tooltip"><strong>{bar.time}</strong>
              <div>价格 {formatted(bar.close, " 元")}</div>
              <strong style={{color:changeColor(move??null)}}>{move != null ? "较昨收 " + changeLabel(move) : "缺少昨收"}</strong>
              <div>成交量 {formatted(bar.volume, ` ${series.volume_unit}`)}</div>
            </div> : null
          }} />
          <Bar yAxisId="volume" dataKey="volume" fill="#cbd6e0" barSize={3} isAnimationActive={false} />
          <Line yAxisId="price" dataKey="close" stroke="#2869ae" strokeWidth={1.8} dot={rows.length === 1 ? {r:3} : false} activeDot={{ r: 3 }} isAnimationActive={false} />
          {marker && last && <ReferenceLine yAxisId="price" segment={[{x:sessionMinute(last.time),y:last.close},marker]}
            ifOverflow="extendDomain" stroke="#2563a8" strokeDasharray="4 3" />}
          {marker && <ReferenceDot yAxisId="price" x={marker.x} y={marker.y} r={4} ifOverflow="extendDomain" fill="#2563a8" stroke="#fff" />}
          {previousClose != null && <ReferenceLine yAxisId="price" y={previousClose} ifOverflow="extendDomain"
            stroke="#647689" strokeDasharray="5 3" label={{ value: "昨收 " + formatted(previousClose), position: "insideTopRight", fontSize: 11 }} />}
          {(["buy", "sell", "risk"] as const).map(key => {
            const card = cards[key]
            if (!card) return null
            return card.low === card.high ? <ReferenceLine key={key} yAxisId="price" y={card.low}
              ifOverflow="extendDomain" stroke={intradayColors[key]} strokeDasharray="4 3" />
              : <ReferenceArea key={key} yAxisId="price" y1={card.low} y2={card.high} ifOverflow="extendDomain"
                fill={intradayColors[key]} fillOpacity={.15} />
          })}
        </ComposedChart>
      </ChartContainer>
      <p className="sr-meta">{series.source} · 蓝线为每分钟收盘价 · 灰柱为成交量 · 不复权 · 北京时间 {rows[0]?.time.slice(11)} 至 {last.time.slice(11)}</p>
    </> : <p className="sr-meta">{snapshot.exchange === "BJ" ? "当前分时行情源暂未覆盖北交所。" : "暂未取得有效分时数据。"}
      {retry && <button type="button" disabled={retrying} className="sr-button" onClick={retry}>{retrying?"正在获取…":"重新获取分时线"}</button>}</p>}
    {reviewing ? <div className="sr-actions">
      <span className="sr-meta">正在回看历史分时，图中仅包含已取得的分钟数据。</span>
      <button className="sr-button" type="button" onClick={()=>select()}>返回最新分时</button>
    </div> : <div className="sr-intraday-analysis">
      <div className="sr-heading"><h3>分时买卖点判断</h3>
        <span className="sr-meta">{live ? "盘中本地规则" : archived ? "历史回看" : session?.live ? "等待刷新" : session?.phase || "等待有效盘中行情"}</span>
      </div>
      {live ? <>
        <p>{session.signal || "等待形成可核对的观察条件。"}</p>
        <label className="sr-select">持仓状态
          <select className="sr-field" value={sellable ? "held" : "new"} onChange={e => setSellable(e.target.value === "held")}>
            <option value="new">空仓或当日新买</option><option value="held">已有可卖持仓</option>
          </select>
        </label>
        <PriceCards cards={cards} />
        <p className="sr-meta">买入区为支撑观察，卖出区为压力观察。{sellable ? "持仓调整以券商显示的可卖数量为准。"
          : "普通 A 股当日新买股份受 T+1 约束，卖出区仅作压力参考。"}</p>
      </> : showObservation ? <>
        <p className="sr-meta">{archived ? "历史观察预案" : "下个交易时段观察预案"} · {dailyObservation.asOf} 已完成日线 · {dailyObservation.source}</p>
        <PriceCards cards={dailyObservation.cards} />
        <p className="sr-meta">按支撑、压力和失效条件复盘。盘中执行条件须等到连续竞价行情核实后确认。</p>
      </> : <p className="sr-meta">{archived ? "历史分钟线供复盘。实时买卖点需重新获取盘中行情。"
        : "缺少已核实的连续竞价行情，近期已完成日线也未形成可核对的观察价位。"}</p>}
    </div>}
  </section>
}

function QuotePanel({ snapshot, screening, position, update }: {
  snapshot: Snapshot; screening?: ScreenRow; position?: ClosePosition; update?: {run: () => void; busy: boolean}
}) {
  const quote = snapshot.quote
  const valuation = screening?.valuation?.stale ? undefined : screening?.valuation
  const cap = quote.total_mcap_yi || (valuation?.cap ? valuation.cap / 100_000_000 : undefined)
  const deltas = quote.change_pct == null ? "" : quote.change_pct > 0 ? " sr-rise" : quote.change_pct < 0 ? " sr-fall" : ""
  return <section className="sr-panel sr-quote">
    <div className="sr-heading">
      <div><h2>{snapshot.name || snapshot.code}</h2><p className="sr-meta">{snapshot.exchange} {snapshot.code} {snapshot.phase && ` · ${snapshot.phase}`}</p></div>
      <div className={`sr-last${deltas}`}><strong>{formatted(quote.price, " 元")}</strong><span>{formatted(quote.change_pct, "%")}</span></div>
    </div>
    <dl className="sr-quote-core">
      <div><dt>市盈率（TTM）</dt><dd>{formatted(quote.pe_ttm || valuation?.pe, " 倍")}</dd></div>
      <div><dt>市净率（PB）</dt><dd>{formatted(quote.pb || valuation?.pb, " 倍")}</dd></div>
      <div><dt>总市值</dt><dd>{formatted(cap, " 亿元")}</dd></div>
      <div><dt>上市以来股价分位（前复权）</dt><dd>{position ? `${(position.percentile*100).toFixed(2)}%` : "待核实"}</dd></div>
    </dl>
    <div className="sr-heading sr-quote-position">
      <p className="sr-meta">{position
        ? `${position.through} 收盘 ${formatted(position.price, " 元")} · 自 ${position.from} 起 ${position.samples.toLocaleString("zh-CN")} 根已收盘日 K`
        : snapshot.exchange === "BJ" ? "当前行情源的北交所上市以来前复权日线待核对。" : "上市以来日线与复权基准核实后显示。"}
      </p>
      {update && snapshot.exchange !== "BJ" && <button className="sr-button" type="button" disabled={update.busy} onClick={update.run}>更新历史分位</button>}
    </div>
    {position && <details><summary>分位怎么算</summary><p className="sr-meta">以已收盘价为基准，低于它的 {position.below.toLocaleString("zh-CN")} 根日 K 计 1，相同的 {position.equal.toLocaleString("zh-CN")} 根计半数，再除以全部样本。盘中报价单独刷新。</p></details>}
    <details><summary>行情与估值明细</summary><dl>{([
      ["昨收", quote.last_close], ["今开", quote.open], ["最高", quote.high], ["最低", quote.low], ["成交额", quote.amount_wan, " 万元"],
      ["分时成交量（样本）", quote.minute_volume, quote.minute_volume_unit ? ` ${quote.minute_volume_unit}` : ""],
      ["涨停价", quote.limit_up], ["跌停价", quote.limit_down],
    ] as const).map(([label, value, suffix]) => <div key={label}><dt>{label}</dt><dd>{formatted(value, suffix)}</dd></div>)}</dl></details>
    <p className="sr-meta">{dateLabel(snapshot.observed)}（北京时间取数） · {snapshot.quote_delay}{quote.stale_reason ? ` · ${quote.stale_reason}` : ""}</p>
  </section>
}

function TradingDiscipline({ open, onToggle }: { open: boolean; onToggle: (open: boolean) => void }) {
  return <details className="sr-panel sr-discipline" id="stock-discipline" open={open} onToggle={event=>onToggle(event.currentTarget.open)}>
    <summary>买卖纪律宝典 · 宁可错过，不可买贵</summary>
    <dl className="sr-discipline-rules">
      <div><dt>先算赚多少、亏多少，算不清就不买</dt><dd>10 元买，估计涨到 13 元能赚 3 元，看错跌到 8 元会亏 2 元。涨跌各按一半算，先不计费用，3 ÷ 2 = 1.5 倍。软件默认用 50% 对 50% 比较这两笔账。这是算账用的假设，实际涨跌概率仍然未知。</dd></div>
      <div><dt>再好的公司，也只买在自己肯付的价内</dt><dd>同一家公司，买得越贵，剩下能赚的越少，跌下去可能亏得越多。把买卖费用算进去，先定最多肯付多少钱。涨过这个价就等。错过还有下一次，买贵了，本金和时间都可能被套住。</dd></div>
      <div><dt>大家越兴奋，越要管住追高的手</dt><dd>平时不聊股的人开始问代码，群里都在晒收益，自己也开始说“这次不一样”，就停下来重算。连着赚钱也要翻一遍持仓。想晒盈利或想发亏损截图求安慰，都可以当作检查情绪的提醒。要短炒，就先定小仓位，写下亏到哪儿退出。</dd></div>
      <div><dt>想清楚，这笔钱靠谁来赚</dt><dd>目标价靠公司利润增长撑起来，还是只能等下一个人出更高的价？股价跌得多，高股息也可能只是跌出来的。查查分红的钱是生意赚来的，还是靠借钱撑着。理由说不清，就先放在自选里看。</dd></div>
      <div><dt>生活费先留好，分几次买都要算总账</dt><dd>工资和存款先撑住日常开销，免得家里急用钱时被迫低价卖。本金小的时候，多存钱比硬追高收益更实在。买前把可能亏的钱换成实际金额，即使分批买，合起来也要在自己亏得起的范围内。</dd></div>
      <div><dt>到了想买的价，先看当初的理由还在不在</dt><dd>看一眼最新公告和公司的经营情况。要是生意变差、原来估的下跌价也守不住，就停下来重算，别因为越跌越便宜就一路补仓。</dd></div>
      <div><dt>用今天的价决定留不留，卖飞也别急着追回来</dt><dd>问自己，如果今天手里一股都没有，我还愿意用这个价买吗？到了目标价，重算还剩多少赚头。跌到事先定好的退出价，或买入理由已经变了，就按计划考虑退出。卖完又涨，也用新价格算一遍。</dd></div>
    </dl>
    <p className="sr-meta">根据春夏秋冬又一春的《猫笔刀的值博率：宁可错过，不可买贵》整理。</p>
  </details>
}

function App() {
  const [status, setStatus] = useState<Status>()
  const [ready, setReady] = useState(false)
  const [primaryTask, setPrimaryTask] = useState<PrimaryTask>()
  const primaryRun = useRef<PrimaryTask>(undefined)
  const busy = !!primaryTask
  const [scanBusy, setScanBusy] = useState(false)
  const [scanCancelling, setScanCancelling] = useState(false)
  const [scanProgress, setScanProgress] = useState("")
  const [scanError, setScanError] = useState("")
  const screenRun = useRef<ScreenRun>(undefined)
  const [screenScope, setScreenScope] = useState<ScanScope>(()=>readLocal<ScanScope>("stock-screen-v2-scope","watch"))
  const [structureFocus, setStructureFocus] = useState<StructureFocus>()
  const screenReturnScroll = useRef<number>(undefined)
  const [marketResults,setMarketResults] = useState<Partial<Record<MarketScope,MarketResult|null>>>({})
  const [marketProgress,setMarketProgress] = useState<MarketProgress>()
  const [pricesReady,setPricesReady]=useState(false)
  const [marketMode,setMarketMode] = useState<MarketMode>()
  const [marketScope,setMarketScope] = useState<MarketScope>()
  const [marketNotice,setMarketNotice] = useState("")
  const [archiveRevision,setArchiveRevision] = useState(0)
  const marketRunning = useRef(false)
  const [watchScan,setWatchScan] = useState<WatchScanResult>()
  const [settings, setSettings] = useState(false)
  const [accountModels, setAccountModels] = useState<string[]>()
  const [checkingModels, setCheckingModels] = useState(false)
  const [modelNotice, setModelNotice] = useState("")
  const [modelMatch, setModelMatch] = useState<ModelMatch>()
  const [progress, setProgress] = useState("")
  const [error, setError] = useState("")
  const [archive, setArchive] = useState("")
  const [archiveSize, setArchiveSize] = useState<number>()
  const [digest, setDigest] = useState("")
  const [symbol, setSymbol] = useState("")
  const [period, setPeriod] = useState<Horizon>("swingTrade")
  const [view, setView] = useState<"screen"|"stock"|"pool"|"history"|"etf">("screen")
  const [mode, setMode] = useState<"local"|"quick"|"deep">("local")
  const [tab, setTab] = useState("买卖点研判")
  const [disciplineOpen, setDisciplineOpen] = useState(false)
  const [chartsOpen, setChartsOpen] = useState(true)
  const reportPanel = useRef<HTMLElement>(null)
  const [full, setFull] = useState<"summary" | "experts" | "original">("summary")
  const [snapshot, setSnapshot] = useState<Snapshot>()
  const [intradayFeed, setIntradayFeed] = useState<Snapshot>()
  const [intradayError, setIntradayError] = useState<string>()
  const [loadingMinutes,setLoadingMinutes] = useState(false)
  const retryMinutes = useRef<() => void>(undefined)
  const [quoteFeed, setQuoteFeed] = useState<QuoteFeed>()
  const [quoteError, setQuoteError] = useState<string>()
  const [previewCards, setPreviewCards] = useState<Cards>({})
  const [report, setReport] = useState<Report>()
  const [valueEvent, setValueEvent] = useState<Extract<Event, {kind:"value"}>>()
  const [refreshedHistory, setRefreshedHistory] = useState<{code: string; history: ValueHistory}>()
  const [screenEvent, setScreenEvent] = useState<ScreenRow>()
  const [screenPrefs,setScreenPrefs] = useState<ScreenSettings>(screenSettings)
  const [watch,setWatch] = useState<WatchItem[]>(()=>readLocal(screenKeys.watch,[]))
  const [scanRows,setScanRows] = useState<ScreenRow[]>(()=>readLocal(screenKeys.rows,[]))
  const [hotScan,setHotScan] = useState<HotScan>({rows:[],count:0})
  const [ledger,setLedger] = useState<Ledger>(()=>readLocal(screenKeys.ledger,{}))
  const [attention,setAttention] = useState("")
  const [experts, setExperts] = useState<Expert[]>([])
  const [expertStage, setExpertStage] = useState<ExpertStage>()
  const [expertConclusion, setExpertConclusion] = useState<ExpertConclusion>()
  const [history, setHistory] = useState<HistoryRow[] | null>(null)
  const [archived, setArchived] = useState(false)
  const [roleSetting, setRoleSetting] = useState("market")
  const [now, setNow] = useState(Date.now)
  const [models, setModels] = useState(() => {
    try { return { ...defaults, ...JSON.parse(localStorage.getItem("stock-research-models") || "{}") } as typeof defaults }
    catch { return defaults }
  })

  const refresh = async () => {
    const next = await invoke<Status>("stock_status")
    setStatus(next)
    return next
  }
  const showError = (reason: unknown) => setError(String(reason))

  async function checkModels(forceRefresh = false) {
    setCheckingModels(true)
    setModelNotice("")
    try {
      setAccountModels(await invoke<string[]>("stock_check_models", {forceRefresh}))
    } catch (reason) {
      setAccountModels(undefined)
      setModelNotice(String(reason))
    } finally {
      setCheckingModels(false)
    }
  }

  useEffect(() => {
    if (settings && status?.configured) void checkModels()
  }, [settings, status?.configured])

  useEffect(() => {
    let stopped = false
    const stops: UnlistenFn[] = []
    const listener = listen<Event>("stock-research-event", ({ payload }) => {
      if (payload.kind === "expert") setExperts(items => [...items, payload])
      if (payload.kind === "expert_stage") setExpertStage(payload)
      if (payload.kind === "expert_conclusion") setExpertConclusion(payload)
      if (payload.kind === "value") setValueEvent(previous => payload.keep_history
        ? {...payload, data: {...payload.data, history:previous?.data.history}} : payload)
      if (payload.kind === "screen") setScreenEvent(payload.data)
      if (payload.kind === "market_progress") setMarketProgress(payload)
      if (payload.kind === "snapshot") {
        setSnapshot(payload.data)
        setPreviewCards(payload.cards || {})
      }
      if (payload.kind === "progress") setProgress([
        payload.text,
        payload.total ? `${payload.completed} / ${payload.total} 个文件` : "",
        payload.bytes ? `${(payload.bytes / 1024 ** 2).toFixed(1)} MiB` : "",
      ].filter(Boolean).join(" · "))
    })
    const screenListener = listen<Event>("stock-screen-event", ({ payload }) => {
      const run = screenRun.current
      if (!run) return
      if (payload.kind === "progress" && !run.cancelled) setScanProgress(payload.text)
      if (payload.kind === "scan_row") {
        const row = payload.data
        setScanRows(rows => [row,...rows.filter(previous=>previous.code!==row.code)].slice(0,300))
        const symbols = run.watchKey
        if (symbols) setWatchScan(previous => previous?.symbols === symbols
          ? {symbols,rows:[...previous.rows.filter(item=>item.code!==row.code),row]} : previous)
      }
      if (payload.kind === "hot_list") setHotScan(scan => ({...scan,count:payload.count,fetchedAt:payload.fetchedAt,warnings:payload.warnings}))
      if (payload.kind === "hot_row") setHotScan(scan => ({...scan,rows:[...scan.rows.filter(row=>row.code!==payload.data.code),payload.data]}))
    })
    for (const subscription of [listener, screenListener]) {
      void subscription.then(unlisten => { if (stopped) unlisten(); else stops.push(unlisten) }).catch(showError)
    }
    Promise.all([listener, screenListener, refresh()]).then(() => { if (!stopped) setReady(true) }).catch(showError)
    return () => { stopped = true; stops.forEach(stop => stop()) }
  }, [])

  const visibleCards = report?.cards || previewCards
  const currentCode = snapshot?.code
  const currentExchange = snapshot?.exchange
  const screenData = report?.screening || screenEvent
  const office = useStockOffice()
  const [privacySettings, setPrivacySettings] = useState(false)
  const mobileQuote = (!archived && quoteFeed?.code === currentCode) ? quoteFeed?.quote : undefined
  const mobileRow = useMemo(() => {
    if (archived || !screenData || screenData.code !== currentCode) return undefined
    const time = mobileQuote?.provider_time
    return time && time >= (screenData.time || "") && mobileQuote?.price && !mobileQuote.is_stale
      ? {...screenData, price:mobileQuote.price, time, stale:false}
      : screenData
  }, [screenData, currentCode, archived, mobileQuote])
  const mobile = useStockMobile({watch, scanRows, current:mobileRow,
    currentCode:archived ? undefined : currentCode, currentName:snapshot?.name,
    reportFinished:!archived && report?.data.code === currentCode && !report?.degraded && !!report?.run?.deep,
    settings:screenPrefs})
  const mobilePolling = !!mobile.status?.url && !!currentCode && mobile.shared.includes(currentCode)
  useEffect(() => {
    const foreground = view === "stock" && !settings
    if ((!foreground && !mobilePolling) || !currentCode || currentExchange === "BJ" || !status?.installed || archived) return
    let active = true
    let holiday: string | undefined
    setIntradayError(undefined)
    setQuoteError(undefined)
    function poll(interval: number, background: boolean, fetch: () => Promise<void>, setFailure: (text: string) => void, message: string, minutes = false) {
      let timer = 0
      let failures = 0
      let running = false
      const step = async (forceOnce = false) => {
        if (!active || running) return
        window.clearTimeout(timer)
        const hidden = document.visibilityState !== "visible" || !foreground
        if (!forceOnce && ((hidden && !background) || !intradayPollingWindow() ||
            holiday === new Date(Date.now() + 28_800_000).toISOString().slice(0, 10))) {
          timer = window.setTimeout(step, interval)
          return
        }
        const started = Date.now()
        running = true
        if (minutes) setLoadingMinutes(true)
        try { await fetch(); failures = 0 }
        catch { failures = Math.min(failures + 1, 4); if (active) setFailure(message) }
        running = false
        if (active && minutes) setLoadingMinutes(false)
        const cadence = hidden ? 15000 : interval
        const delay = failures ? Math.min(60_000, cadence * 2 ** failures) : Math.max(300, cadence - (Date.now() - started))
        if (active) timer = window.setTimeout(step, delay)
      }
      if (minutes) {
        setLoadingMinutes(false)
        retryMinutes.current = () => void step(true)
      }
      void step()
      return () => window.clearTimeout(timer)
    }
    const stopMinutes = poll(15_000, false, async () => {
      const {data} = await invoke<{data:Snapshot}>("stock_intraday_refresh", {symbol:currentCode,minutes:true})
      if (!active || data.code !== currentCode) return
      if (data.intraday?.phase?.startsWith("非交易日")) holiday = data.observed.slice(0, 10)
      if (!data.series.m1?.bars.length) throw new Error("No minute history")
      setIntradayFeed(previous=>previous?.code === data.code && previous.observed > data.observed ? previous : data)
      setIntradayError(undefined)
      setNow(Date.now())
    }, setIntradayError, "分钟线更新失败。", true)
    const stopQuotes = poll(3000, mobilePolling, async () => {
      const data = await invoke<QuoteFeed>("stock_intraday_refresh", {symbol:currentCode,minutes:false})
      if (!active || data.code !== currentCode) return
      setQuoteFeed(previous=>previous?.code === data.code && (previous.quote.provider_time ?? "") >= (data.quote.provider_time ?? "")
        ? previous : data)
      setQuoteError(undefined)
      setNow(Date.now())
    }, setQuoteError, "报价刷新失败，暂显示上次报价。")
    return () => { active = false; retryMinutes.current = undefined; stopMinutes(); stopQuotes() }
  }, [view, currentCode, currentExchange, status?.installed, archived, settings, mobilePolling])

  useEffect(() => {
    if (!intradayFeed?.intraday?.live && !snapshot?.intraday?.live && !Object.keys(visibleCards).length) return
    setNow(Date.now())
    const timer = window.setInterval(() => setNow(Date.now()), 15_000)
    return () => window.clearInterval(timer)
  }, [visibleCards, snapshot?.intraday?.live, intradayFeed?.intraday?.live])

  async function perform(action: () => Promise<void>, label: string, kind: PrimaryTask = "other") {
    if (primaryRun.current || (kind === "maintenance" && (screenRun.current || marketRunning.current))) return
    primaryRun.current = kind
    setError("")
    setProgress(label)
    setPrimaryTask(kind)
    try { await action() } catch (reason) { showError(reason) }
    finally { primaryRun.current = undefined; setPrimaryTask(undefined); setProgress("") }
  }

  function testModels(forceRefresh: boolean) {
    void perform(async () => {
      const result = await invoke<ModelMatch>("stock_test_models", {forceRefresh})
      setModelMatch(result)
      setAccountModels(result.models.filter(model => model.eligible).map(model => model.id))
      setModelNotice("")
    }, forceRefresh ? "正在联网重新测试免费模型…" : "正在读取或测试免费模型…")
  }

  function changeSetting<K extends keyof typeof defaults>(field: K, value: typeof defaults[K]) {
    const updated = { ...models, [field]: value }
    setModels(updated)
    localStorage.setItem("stock-research-models", JSON.stringify(updated))
  }

  const validModel = (value: string) => status?.models.some(model => model.id === value)
  const quickModel = validModel(models.quickModel) ? models.quickModel : status?.quick_default
  const deepModel = validModel(models.deepModel) ? models.deepModel : status?.deep_default

  function research(quoteOnly: boolean, requested:"local"|"quick"|"deep"="local", input=symbol, refreshAI=false, selectedPeriod=period, focus?:StructureFocus) {
    if (!status?.installed || !ready || primaryRun.current || !input.trim()) return
    setView("stock")
    setStructureFocus(focus)
    setSymbol(input)
    setMode(requested)
    const same=!!snapshot && !archived && [snapshot.code,snapshot.name].includes(input.trim()) && (report?.run?.period || valueEvent?.period)===selectedPeriod
    if (!same) {
      setChartsOpen(true)
      setRefreshedHistory(undefined)
      setSnapshot(undefined)
      setPreviewCards({})
      setValueEvent(undefined)
      setScreenEvent(undefined)
    }
    setReport(undefined)
    setExperts([])
    setExpertStage(undefined)
    setExpertConclusion(undefined)
    setHistory(null)
    setArchived(false)
    setTab(requested==="deep" && !quoteOnly ? "专家群聊" : "买卖点研判")
    setFull("summary")
    void perform(async () => {
      const deep=requested==="deep"
      const result = await invoke<Report>("stock_run", {
        request: {
          symbol:input, period:selectedPeriod, deep, quick_model: quickModel || "", deep_model: deepModel || "",
          quote_only: quoteOnly, debate_rounds: deep ? models.debateRounds : 1, risk_rounds: deep ? models.riskRounds : 1,
          local_only:requested==="local",refresh_ai:refreshAI,threshold:screenPrefs.drawdown/100,peak_window:screenPrefs.window,
          call_budget: deep ? models.deepBudget : 3,
          analysts: models.analysts,
          role_models: Object.fromEntries(Object.entries(models.roleModels).filter(([, model]) => validModel(model))),
        },
      })
      setSnapshot(result.data)
      setReport(result)
      if (result.screening) {
        const latest=result.screening
        setScanRows(rows=>[latest,...rows.filter(row=>row.code!==latest.code)].slice(0,300))
      }
    }, "启动股票组件…", "research")
  }

  async function performScan(action: (run: ScreenRun) => Promise<void>, label: string, watchKey?: string) {
    if (!status?.installed || !ready || screenRun.current || primaryRun.current === "maintenance") return
    const run: ScreenRun = {cancelled:false, watchKey}
    screenRun.current = run
    setScanBusy(true)
    setScanError("")
    setScanProgress(label)
    try {
      await action(run)
    } catch (reason) {
      if (!run.cancelled) setScanError(String(reason))
    } finally {
      if (run.cancelRequest) await run.cancelRequest
      if (run.cancelled) setScanError("选股已停止，保留已扫描结果。")
      screenRun.current = undefined
      setScanBusy(false)
      setScanCancelling(false)
      setScanProgress("")
    }
  }

  function cancelScan() {
    const run = screenRun.current
    if (!run || run.cancelled) return
    run.cancelled = true
    setScanCancelling(true)
    run.cancelRequest = invoke<void>("stock_cancel", {screen:true}).catch(reason => {
      if (screenRun.current === run) {
        setScanError(String(reason))
      }
    })
  }

  function scan(symbols:string[],refresh:boolean,capture=false) {
    if (!symbols.length || symbols.length>240) return
    const watchKey = capture ? symbols.join("\n") : undefined
    void performScan(async run => {
      const skipped:string[]=[]
      if (watchKey) setWatchScan({symbols:watchKey,rows:[]})
      for (let offset=0;offset<symbols.length && !run.cancelled;offset+=24) {
        const result=await invoke<{skipped?:string[];rows?:ScreenRow[]}>("stock_screen",{symbols:symbols.slice(offset,offset+24),refresh,
          threshold:screenPrefs.drawdown/100,peakWindow:screenPrefs.window})
        skipped.push(...result.skipped||[])
        if (watchKey && result.rows?.length) {
          const received = result.rows
          setWatchScan(previous => previous?.symbols === watchKey
            ? {symbols:watchKey,rows:[...new Map([...previous.rows,...received].map(row=>[row.code,row])).values()]}
            : previous)
        }
      }
      if(!run.cancelled && skipped.length)setAttention(`已扫描有效股票。未识别 ${skipped.length} 项：${skipped.slice(0,8).join("、")}`)
    }, "正在准备自选行情…", watchKey)
  }

  function scanHot() {
    void performScan(async () => {
      setHotScan({rows:[],count:0})
      const {rows} = await invoke<{rows:ScreenRow[]}>("stock_screen",{symbols:[],hot:true,refresh:false,
        threshold:screenPrefs.drawdown/100,peakWindow:screenPrefs.window})
      setHotScan(scan=>({...scan,rows}))
    }, "正在取得市场热门股…")
  }

  async function runMarket(mode:MarketMode, minimum:number, scope:MarketScope) {
    if (!status?.installed || !ready || marketRunning.current || primaryRun.current === "maintenance") return
    marketRunning.current=true
    setMarketMode(mode)
    setMarketScope(scope)
    setMarketNotice("")
    setMarketProgress(undefined)
    try {
      if(mode==="archive") {
        const {data}=await invoke<{data:{added:number;failed:number;completed:number}}>("stock_market_screen",{mode,minimum,scope})
        setMarketNotice(`新增 ${data.added} 根历史日线，${data.completed} 只已到数据源可取起点，${data.failed} 只待补。已保存进度。`)
        return
      }
      let result=await invoke<{data:MarketResult|null}>("stock_market_screen",{mode,minimum,scope})
      if(mode==="local" && !result.data?.session && !localStorage.getItem("stock-first-library-v2")){
        localStorage.setItem("stock-first-library-v2","1")
        mode="update"
        setMarketMode(mode)
        result=await invoke<{data:MarketResult|null}>("stock_market_screen",{mode,minimum,scope})
      }
      if(result.data?.session && mode!=="saved"){
        try {
          await invoke("stock_odds_reference",{codes:[],prepare:true})
          if(mode==="update" && !result.data.update?.warning)setPricesReady(true)
        }
        catch(reason){ setMarketNotice("收盘排名待更新 · "+String(reason)) }
      }
      setMarketResults(previous=>({...previous,[scope]:result.data}))
      if(mode==="update" && result.data?.session && !result.data.update?.warning) {
        setMarketProgress({kind:"market_progress",stage:"本地识别买入形态",completed:0,total:result.data.total,downloaded:0,failed:0,session:result.data.session})
        const evidence=await invoke<{data:{downloaded:number;failed:number}}>("stock_market_screen",{mode:"evidence",minimum,scope})
        if(evidence.data.failed) setMarketNotice("买点资料有 "+evidence.data.failed+" 只未取全，已保留可用记录。")
      }
    } catch (reason) {
      setMarketNotice(String(reason).includes("取消") ? "已停止。已保存的日线下次可继续使用。" : String(reason))
    } finally {
      if(mode==="archive") setArchiveRevision(value=>value+1)
      marketRunning.current=false
      setPricesReady(false)
      setMarketMode(undefined)
    }
  }

  function applySettings(value:ScreenSettings) {
    setScreenPrefs(value)
    writeLocal(screenKeys.settings,value)
  }

  function updateWatch(items:WatchItem[]) {
    setWatch(items)
    writeLocal(screenKeys.watch,items)
  }

  useEffect(()=>{
    writeLocal(screenKeys.rows,scanRows)
    setLedger(previous=>{
      const watchMap=new Map(watch.map(item=>[item.symbol,item]))
      let next=previous
      for (const row of scanRows.slice(0,150)) next=mergePool(next,row,screenPrefs,watchMap.get(row.code))
      writeLocal(screenKeys.ledger,next)
      return next
    })
  },[scanRows,screenPrefs,watch])

  useEffect(()=>{
    const newest=Object.entries(ledger).flatMap(([code,item])=>item.entries.map(entry=>({code,...entry})))
      .filter(entry=>disciplineAlerts.includes(entry.kind)).sort((a,b)=>b.time.localeCompare(a.time))[0]
    if (!newest || Date.now()-Date.parse(newest.time)>180000) return
    const marker=`${newest.code}:${newest.kind}:${newest.time}`
    if (readLocal("stock-screen-alert-seen","")===marker) return
    writeLocal("stock-screen-alert-seen",marker)
    setAttention(`${newest.code} · ${newest.kind} · ${newest.text}`)
  },[ledger])

  useEffect(()=>{
    if (!status?.installed || !ready || !screenPrefs.automatic || !watch.length || scanBusy || primaryTask === "maintenance") return
    const attempt=()=>{
      const parts=new Intl.DateTimeFormat("en-CA",{timeZone:"Asia/Shanghai",weekday:"short",year:"numeric",month:"2-digit",day:"2-digit",
        hour:"2-digit",minute:"2-digit",hourCycle:"h23"}).formatToParts(new Date())
      const get=(name:string)=>parts.find(x=>x.type===name)?.value||""
      const id=[get("year"),get("month"),get("day")].join("-")
      const minute=Number(get("hour"))*60+Number(get("minute"))
      if (["Sat","Sun"].includes(get("weekday")) || minute<15*60+20 || minute>=20*60 ||
          readLocal("stock-screen-last-auto","")===id) return
      writeLocal("stock-screen-last-auto",id)
      scan(watch.map(item=>item.symbol),false)
    }
    const timer=window.setInterval(attempt,60000)
    return ()=>window.clearInterval(timer)
  },[status?.installed,ready,screenPrefs,watch,scanBusy,primaryTask])

  async function showHistory() {
    setHistory(await invoke<HistoryRow[]>("stock_history", { reportId: null }))
  }

  async function loadReport(id: string) {
    if (primaryRun.current) return
    const events = await invoke<Event[]>("stock_history", { reportId: id })
    if (primaryRun.current) return
    const saved = events.findLast((event): event is Report => event.kind === "report")
    const data = events.find((event): event is Extract<Event, {kind: "snapshot"}> => event.kind === "snapshot")
    setArchived(true)
    setChartsOpen(true)
    setRefreshedHistory(undefined)
    setView("stock")
    setSnapshot(saved?.data || data?.data)
    setPreviewCards(data?.cards || {})
    setReport(saved)
    setScreenEvent(saved?.screening)
    setValueEvent(events.find((event): event is Extract<Event, {kind:"value"}> => event.kind === "value"))
    const received=events.filter((event): event is Expert => event.kind === "expert")
    setExperts(received)
    setExpertStage(undefined)
    setExpertConclusion(events.findLast((event): event is ExpertConclusion => event.kind === "expert_conclusion"))
    const deep=saved?.run?.deep===true || received.length>1
    setMode(deep?"deep":saved?.run?.mode==="local"?"local":"quick")
    setTab(deep || !saved ? "专家群聊" : "买卖点研判")
    setFull("summary")
  }

  const lastMinute = snapshot?.series.m1?.bars.at(-1)?.time
  const quotedSnapshot = !archived && snapshot && intradayFeed?.code === snapshot.code && intradayFeed.observed >= snapshot.observed
    ? intradayFeed : snapshot
  const minuteSource = quotedSnapshot?.series.m1
  const sessions = useMemo(()=>minuteSessions(minuteSource?.bars ?? noBars,quotedSnapshot?.observed ?? ""),[minuteSource,quotedSnapshot?.observed])
  const minutes = useMemo(()=>minuteSource && {...minuteSource,bars:[...sessions.values()].flat()},[minuteSource,sessions])
  const [sessionDay,setSessionDay] = useState<string>()
  useEffect(()=>setSessionDay(undefined),[snapshot])
  const openSession = useCallback((day?: string)=>{
    setSessionDay(day)
    document.getElementById("stock-intraday")?.scrollIntoView({block:"start"})
  },[])
  const latestQuote = !archived && quotedSnapshot && quoteFeed?.code === quotedSnapshot.code &&
    (quoteFeed.quote.provider_time ?? "") >= (quotedSnapshot.quote.provider_time ?? "") ? quoteFeed.quote : undefined
  const isFresh = !snapshot?.phase || (lastMinute && now - new Date(lastMinute.replace(" ", "T") + ":00+08:00").getTime() <= 180_000)
  const cards = archived || isFresh ? visibleCards : noCards
  const valueData = report?.value || valueEvent?.data
  const updatedHistory = !archived && refreshedHistory?.code === snapshot?.code && refreshedHistory &&
    refreshedHistory.history.through >= (valueData?.history?.through ?? "") ? refreshedHistory.history : undefined
  const chartValue = useMemo(() => updatedHistory ? {...valueData, plans:valueData?.plans ?? {}, history:updatedHistory} : valueData,
    [updatedHistory, valueData])
  const closePosition = updatedHistory?.position ?? valueData?.closePosition ?? valueData?.history?.position
  const updateHistory = () => {
    if (!ready || busy || !snapshot || archived) return
    const code = snapshot.code
    void perform(async () => {
      const result = await invoke<{code: string; history: ValueHistory}>("stock_update_history", {symbol:code})
      if (result.code === code && result.history.position) setRefreshedHistory(result)
    }, "正在更新上市以来的前复权日线…")
  }
  const valuePeriod = report?.run?.period || valueEvent?.period || period
  const ticketParams=referenceParams(valueData?.plans.base)
  const ticketReview=assessPrice(ticketParams,valueData?.price,screenPrefs.ratio)
  const ticketCeiling=ticketReview.ceiling
  const riskLine=ticketReview.risk
  const lockedWatch=snapshot && watch.find(item=>item.symbol===snapshot.code)?.ticket
  const ticketReady=!!snapshot && !!screenData && screenData.risk!=="major" && !screenData.stale && !archived && !busy
    && ticketCeiling!=null && riskLine!=null && ticketCeiling>riskLine
    && (ticketReview.state==="价高继续等" || ticketReview.state==="价格达标待复核")
  const saveWatchPrice = () => {
    if (!ticketReady || !snapshot || ticketCeiling==null || riskLine==null || ticketParams.target==null) return
    const previous=watch.find(item=>item.symbol===snapshot.code)
    const end=new Date(snapshot.observed.slice(0,10)+"T00:00:00Z")
    let days=Math.max(1,Math.min(260,Math.ceil(ticketParams.days||1)))
    while (days>0) {
      end.setUTCDate(end.getUTCDate()+1)
      if (end.getUTCDay()!==0 && end.getUTCDay()!==6) days--
    }
    const ticket={until:end.toISOString().slice(0,10), target:ticketParams.target, downside:ticketParams.downside,
      risk:riskLine, ceiling:ticketCeiling, cost:ticketParams.cost, minimum:screenPrefs.ratio, savedAt:new Date().toISOString()}
    updateWatch([...watch.filter(item=>item.symbol!==snapshot.code),{...previous,symbol:snapshot.code,name:snapshot.name,ticket}])
    setAttention(`${snapshot.name || snapshot.code} 已锁定上限 ${formatted(ticketCeiling," 元")}，到价后复核。`)
  }
  const modelOption = ({ id, label }: StockModel) => <option key={id} value={id} title={id}>{label}</option>
  const modelOptions = accountModels ? <>
    <optgroup label="当前账号目录">
      {status?.models.filter(model => accountModels.includes(model.id)).map(modelOption)}
    </optgroup>
    <optgroup label="当前账号目录未列出">
      {status?.models.filter(model => !accountModels.includes(model.id)).map(modelOption)}
    </optgroup>
  </> : status?.models.map(modelOption)
  const modelLabel = (id: string) => status?.models.find(model => model.id === id)?.label ?? id
  const recommendedRoles = Object.entries(roleNames).flatMap(([role, label]) => {
    const model = modelMatch?.roles[role]
    return model ? [{ role, label, model }] : []
  })
  const distinctModels = new Set(recommendedRoles.map(({ model }) => model)).size
  const applied = recommendedRoles.length > 0
    && recommendedRoles.every(({ role, model }) => models.roleModels[role] === model)
  const snapshotCard = snapshot ? stockSummaryCard({code:snapshot.code, name:snapshot.name || snapshot.code,
    row:archived ? screenData : mobileRow, watch:watch.find(item=>item.symbol===snapshot.code),
    reportFinished:!!report?.run?.deep && !report.degraded}, screenPrefs) : undefined
  const scanCard = snapshotCard && snapshot ? {...snapshotCard,
    price:snapshotCard.price ?? snapshot.quote.price ?? null,
    observed:snapshotCard.observed || snapshot.observed} : undefined
  const mobileCards = mobile.sharedCards.length ? mobile.sharedCards : scanCard ? [scanCard] : []
  const historicalManager = archived ? experts.findLast(item => item.role === "投资组合经理")?.text : undefined
  const legacyConclusion = historicalManager || report?.sections[mode === "deep" ? "投资组合经理" : "市场分析师"]
  const conclusionStatus = expertConclusion?.status ?? report?.conclusion_status ?? (legacyConclusion ? "final" : undefined)
  const conclusionText = (expertConclusion?.text || legacyConclusion || report?.conclusion || "").trim()
  const partialOpinions = useMemo(() => {
    if (mode !== "deep" || conclusionStatus === "final" || conclusionStatus === "partial") return []
    const opinions = new Map(experts.map(({role, text}) => [role, text]))
    for (const [role, text] of Object.entries(report?.sections ?? {})) {
      if (text.trim()) opinions.set(role, text)
    }
    const preferred = ["研究主管", "交易分析员", "风险评估总结", "保守型风险专家", "多头研究员", "空头研究员", "市场分析师", "基本面分析师"]
    return [...new Set([...preferred, ...opinions.keys()])]
      .filter(role => opinions.get(role)?.trim()).slice(0, 3)
      .map(role => ({role, text: opinions.get(role)?.trim() ?? ""}))
  }, [experts, mode, report, conclusionStatus])
  const componentBusy = busy || scanBusy || !!marketMode
  const screeningUnavailable = !ready || primaryTask === "maintenance"
  return <main className="sr-page">
    <header className="sr-heading sr-header">
      <h1>{office.covered ? "研判窗口已遮挡" : "AI 股票研判"}</h1>
      <div className="sr-actions">
        {!office.covered && !privacySettings && <StockSnapshotQr primary label="开启扫码" cards={mobileCards} />}
        <button className="sr-button" aria-expanded={privacySettings && !office.covered} onClick={() => {
          if (office.covered) office.setRevealed(true)
          setPrivacySettings(!privacySettings || office.covered)
        }}>{office.covered ? "打开隐私设置" : "隐私与手机摘要"}</button>
        {office.enabled && <button className="sr-button" onClick={() => office.setRevealed(office.covered)}>
          {office.covered ? "临时查看" : "立即遮挡"}
        </button>}
        <button className="sr-button" onClick={office.hide}>收起窗口</button>
        {!office.covered &&
        <button className="sr-button" aria-expanded={settings} onClick={() => setSettings(!settings)}>研判设置</button>
        }
        {!office.covered && <button className="sr-button" onClick={() => void invoke("stock_v2_open").catch(reason => showError(String(reason)))}>智能买卖点 V2</button>}
      </div>
    </header>
    {office.covered && <section className="sr-panel">
      <p className="sr-meta">内容已遮挡，正在运行的任务继续。临时查看时，切出窗口会重新遮挡。</p>
      {office.shortcut && <p className="sr-meta">全局快捷键 {office.shortcut} 可收起或恢复此窗口。</p>}
    </section>}
    <div className="sr-stock-contents" hidden={office.covered}>
    {privacySettings && <><OfficeSettings office={office} /><StockMobileSettings state={mobile} cards={mobileCards} covered={office.covered} /></>}
    <nav className="sr-segments sr-stock-nav" aria-label="股票模块">
      {([["screen","极速选股"],["etf","国家队观察"],["stock","个股研判"],["pool","股票观察池"],["history","分析记录"]] as const)
        .map(([id,label])=><button key={id} aria-pressed={view===id} onClick={()=>{
          setView(id)
          if (id==="screen" && screenReturnScroll.current!==undefined) {
            const top = screenReturnScroll.current
            screenReturnScroll.current=undefined
            requestAnimationFrame(()=>document.getElementById("root")?.scrollTo({top}))
          }
          if (id==="history") void showHistory().catch(showError)
        }}>{label}</button>)}
    </nav>
    {primaryTask && <div className="sr-panel sr-heading sr-progress">
      <span role="status">{primaryTask === "research" ? `个股研判 · ${symbol}${progress ? ` · ${progress}` : ""}` : progress}</span>
      <button className="sr-button" onClick={() => void invoke("stock_cancel").catch(showError)}>
        {primaryTask === "research" ? "取消研判" : "取消任务"}
      </button>
    </div>}
    {scanBusy && <div className="sr-panel sr-heading sr-progress">
      <span role="status">{scanCancelling ? "正在停止选股…" : `极速选股 · ${scanProgress}`}</span>
      <button className="sr-button" disabled={scanCancelling} onClick={cancelScan}>取消选股</button>
    </div>}
    {scanError && <p className="sr-meta" role="status">{scanError}</p>}
    {(marketMode==="update" || marketMode==="archive") && view!=="screen" && <p className="sr-meta" role="status">
      全市场行情正在后台更新{marketProgress ? ` · ${marketProgress.completed} / ${marketProgress.total}` : ""}
    </p>}
    {view==="etf" && status?.installed && <EtfWatch active={!office.covered && !settings && primaryTask!=="maintenance"}/>}
    {view!=="etf" && <TradingDiscipline open={disciplineOpen} onToggle={setDisciplineOpen}/>}
    {attention && <div className="sr-panel sr-heading"><span role="status">{attention}</span>
      <button className="sr-button" onClick={()=>setAttention("")}>关闭提醒</button></div>}
    {!status && !error && <div className="sr-panel" role="status">正在检查本机股票组件…</div>}

    {(!status?.installed || settings) && status && <section className="sr-panel sr-settings">
      <h2>{status.installed ? "股票组件与 AI 设置" : "安装股票研判组件"}</h2>
      <p className="sr-meta">{status.installed ? "已找到与当前程序匹配的组件。" : "请选择发布方提供的 Windows 股票组件 ZIP 和对应的 SHA-256。"}</p>
      {status.problem && <p role="alert">{status.problem}</p>}
      <div className="sr-actions">
        <button className="sr-button" disabled={busy || !ready} onClick={async () => {
          try {
            const file = await open({ multiple: false, filters: [{ name: "股票组件 ZIP", extensions: ["zip"] }] })
            if (typeof file === "string") {
              const bytes = await invoke<number>("stock_archive_size", { archive: file })
              setArchive(file)
              setArchiveSize(bytes)
            }
          } catch (reason) { showError(reason) }
        }}>选择组件 ZIP</button>
        {archive && <span className="sr-file" title={archive}>{archive.split(/[\\/]/).at(-1)}</span>}
        {archiveSize != null && <span className="sr-meta">{(archiveSize / 1024 ** 2).toFixed(1)} MiB</span>}
        <input aria-label="组件发布方提供的 SHA-256" className="sr-field" value={digest} maxLength={64} spellCheck={false}
          placeholder="发布方提供的 SHA-256" disabled={busy} onChange={event => setDigest(event.target.value.trim())} />
        <button className="sr-primary" disabled={componentBusy || !ready || !archive || !/^[a-f0-9]{64}$/i.test(digest)} onClick={() => void perform(async () => {
          await invoke("stock_install", { archive, sha256: digest })
          await refresh()
          setSettings(false)
        }, "准备安装组件…", "maintenance")}>{status.installed ? "更新 / 修复" : "安装组件"}</button>
      </div>
      {status.installed && <div className="sr-actions">
        <button className="sr-button" disabled={componentBusy} onClick={() => void perform(async () => {
          await invoke("stock_remove", { cacheOnly: true })
        }, "清理个股临时缓存…", "maintenance")}>清理个股临时缓存</button>
        <button className="sr-button" disabled={componentBusy} onClick={() => {
          if (!window.confirm("卸载股票组件？本地历史研判仍可查看。")) return
          void perform(async () => {
            await invoke("stock_remove", { cacheOnly: false })
            await refresh()
          }, "卸载股票组件…", "maintenance")
        }}>卸载组件</button>
      </div>}
      {settings && <>
        <p className="sr-meta">OpenRouter 免费模型 · {status.configured ? "已读取全局密钥" : "请先在主窗口的 AI 设置保存 OpenRouter API Key"}</p>
        <p className="sr-meta">
          {checkingModels ? "正在核对账号目录" : accountModels
            ? `${status.models.length} 个候选 · 当前账号目录有 ${accountModels.length} 个`
            : modelNotice || `${status.models.length} 个候选`}
          {" · 模型不可用时自动切换免费候补"}
        </p>
        <div className="sr-actions">
          <button className="sr-button" disabled={busy || checkingModels} onClick={() => {
            setError("")
            void refresh().then(next => {
              if (next.configured && status.configured) return checkModels(true)
            }).catch(showError)
          }}>检查配置状态</button>
          {(["quickModel", "deepModel"] as const).map((field, index) =>
            <label key={field}>{index === 0 ? "快速模型 " : "深度综合模型 "}
              <select className="sr-field" disabled={busy} value={index === 0 ? quickModel : deepModel} onChange={event => changeSetting(field, event.target.value)}>
                {modelOptions}
              </select>
            </label>)}
        </div>
        <div className="sr-actions">
          <button className="sr-button" disabled={busy || checkingModels || !status.configured}
            onClick={() => testModels(false)}>测试可用模型</button>
          {modelMatch && <button className="sr-button" disabled={busy || checkingModels || !status.configured}
            onClick={() => testModels(true)}>联网重测</button>}
          <button className="sr-button" disabled={busy || !modelMatch || !recommendedRoles.length || applied} onClick={() => {
            if (modelMatch) changeSetting("roleModels", { ...models.roleModels, ...modelMatch.roles })
          }}>{applied ? "已应用智能匹配" : "一键智能匹配角色"}</button>
        </div>
        {modelMatch && <>
          <details className="sr-model-results">
            <summary>{dateLabel(modelMatch.tested_at)} {modelMatch.cached ? "已复用的测试结果" : "测试结果"} · {modelMatch.models.filter(model => model.tool_ms != null && model.analysis_ms != null).length} 款通过工具和中文格式</summary>
            <table>
              <thead><tr><th scope="col">免费模型</th><th scope="col">工具调用</th><th scope="col">计算 / 核实 / 风险</th><th scope="col">文本响应</th></tr></thead>
              <tbody>{modelMatch.models.map(model => <tr key={model.id}>
                <th scope="row">{modelLabel(model.id)}{model.issue && <p className="sr-meta">{model.issue}</p>}</th>
                <td>{model.tool_ms == null ? "—" : `${(model.tool_ms / 1000).toFixed(1)} 秒`}</td>
                <td>{model.analysis_ms == null ? "—" : `${model.numbers} / ${model.evidence} / ${model.decision}`}</td>
                <td>{model.analysis_ms == null ? "—" : `${(model.analysis_ms / 1000).toFixed(1)} 秒`}</td>
              </tr>)}</tbody>
            </table>
            <p className="sr-meta">使用模拟行情测试，三项各 3 分。</p>
          </details>
          {recommendedRoles.length > 0 ? <details className="sr-model-results">
            <summary>{recommendedRoles.length} 个角色 · {distinctModels} 款不同模型</summary>
            <dl>{recommendedRoles.map(({ role, label, model }) => <div key={role}>
              <dt>{label}</dt><dd>{modelLabel(model)}</dd>
            </div>)}</dl>
          </details> : <p className="sr-meta">本次没有通过角色要求的模型。现有专家设置可继续使用。</p>}
        </>}
        <details>
          <summary>深度研判专家设置</summary>
          <div className="sr-actions sr-role-options">
            {Object.entries(analystNames).map(([key, label]) => <label key={key}>
              <input type="checkbox" checked={models.analysts.includes(key)} disabled={busy || key === "market"} onChange={event =>
                changeSetting("analysts", event.target.checked ? [...models.analysts, key] : models.analysts.filter(role => role !== key))
              } /> {label}
            </label>)}
          </div>
          <div className="sr-actions">
            <label>专家 <select className="sr-field" value={roleSetting} disabled={busy} onChange={event => setRoleSetting(event.target.value)}>
              {Object.entries(roleNames).map(([key, name]) => <option key={key} value={key}>{name}</option>)}
            </select></label>
            <label>模型 <select className="sr-field" value={validModel(models.roleModels[roleSetting]) ? models.roleModels[roleSetting] : ""} disabled={busy} onChange={event => {
              const updated = { ...models.roleModels }
              if (event.target.value) updated[roleSetting] = event.target.value
              else delete updated[roleSetting]
              changeSetting("roleModels", updated)
            }}>
              <option value="">使用默认分档模型</option>
              {modelOptions}
            </select></label>
          </div>
        </details>
        <div className="sr-actions">
          {([
            ["debateRounds", "深度多空轮次", [1, 2, 3]], ["riskRounds", "深度风险轮次", [1, 2, 3]],
            ["deepBudget", "深度调用预算", [50, 80, 120]],
          ] as const).map(([field, label, values]) => <label key={field}>{label}{" "}
            <select className="sr-field" disabled={busy} value={models[field]} onChange={event => changeSetting(field, Number(event.target.value))}>
              {values.map(value => <option key={value}>{value}</option>)}
            </select>
          </label>)}
        </div>
      </>}
    </section>}

    {view==="screen" && !marketMode && marketNotice &&
      <p className="sr-meta" role="status">{marketNotice}</p>}
    {status?.installed && (view==="screen" || view==="pool" || !!structureFocus) &&
      <div hidden={view!=="screen" && view!=="pool"}><StockScreen key={view==="pool"?"pool":"screen"} rows={scanRows} watchScan={watchScan} hotScan={hotScan} settings={screenPrefs} setSettings={applySettings} watch={watch}
        updateWatch={updateWatch} openStock={(value,requested)=>research(false,requested,value)} onScan={scan}
        onScanHot={scanHot} scanBusy={scanBusy||screeningUnavailable} stockBusy={busy||!ready} ledger={ledger} pool={view==="pool"}
        scanScope={screenScope} setScanScope={next=>{setScreenScope(next);writeLocal("stock-screen-v2-scope",next)}} pricesReady={pricesReady} marketBusy={!!marketMode||screeningUnavailable}
        structureRefresh={`${marketResults.market?.createdAt ?? ""}:${marketResults.decline?.createdAt ?? ""}:${archiveRevision}`}
        openStructure={focus=>{
          if (!ready || primaryRun.current) return
          screenReturnScroll.current=document.getElementById("root")?.scrollTop
          research(false,"local",focus.code,false,"swingTrade",focus)
        }}
        onEnterMarket={(scope,minimum)=>{if(marketResults[scope]===undefined)void runMarket("saved",minimum,scope)}}
        onMarketFilter={(scope,minimum,refresh,archive)=>void runMarket(archive?"archive":refresh?"update":"local",minimum,scope)}
        marketPanel={(scope,progressOnly)=><MarketScreen key={`${scope}:${marketResults[scope]?.createdAt ?? ""}`}
          scope={scope} result={progressOnly || marketMode && (screenPrefs.structure?.oddsMode || (screenPrefs.structure && screenPrefs.structure.level!=="any")) ? undefined : marketResults[scope]} active={marketScope===scope ? marketMode : undefined}
          progress={marketScope===scope ? marketProgress : undefined} notice={marketScope===scope ? marketNotice : ""}
          onCancel={()=>void invoke("stock_cancel",{market:true}).catch(reason=>setMarketNotice(String(reason)))}
          stockBusy={busy||!ready} configured={status.configured}
          openStock={(code,mode)=>{setPeriod("swingTrade");research(false,mode,code,false,"swingTrade")}}/>}/></div>}

    {view==="history" && <section className="sr-panel">
      <h2>本地历史研判</h2>
      {history?.length ? <ul className="sr-history">{history.map(item =>
        <li key={item.id}><button className="sr-button" disabled={busy} onClick={() => void loadReport(item.id).catch(showError)}>
          {item.name || item.code} · {item.code} · {dateLabel(item.date)}
        </button></li>)}</ul> : <p className="sr-meta">暂无历史研判。</p>}
    </section>}

    {status?.installed && view==="stock" && <form className="sr-panel sr-form" onSubmit={event => { event.preventDefault(); research(false) }}>
      <div className="sr-actions">
        <input className="sr-field sr-symbol" aria-label="股票代码或名称" placeholder="输入 A 股代码或名称" maxLength={32} value={symbol}
          onChange={event => setSymbol(event.target.value)} required disabled={busy} />
        <button className="sr-primary" disabled={busy || !ready || !symbol.trim()}>极速分析</button>
        <button type="button" className="sr-button" disabled={busy || !ready || !symbol.trim()} onClick={() => research(true)}>刷新行情</button>
      </div>
      <label className="sr-select">研判周期
        <select className="sr-field" value={period} disabled={busy} onChange={event => setPeriod(event.target.value as Horizon)}>
          {Object.entries(horizons).map(([key, horizon]) => <option key={key} value={key}>{horizon.label}</option>)}
        </select>
      </label>
      <div className="sr-actions" aria-label="专业分析入口">
        <button type="button" className="sr-button" disabled={busy || !status.configured || !symbol.trim()}
          onClick={()=>research(false,"quick")}>AI 快速研判</button>
        <button type="button" className="sr-button" disabled={busy || !status.configured || !symbol.trim()}
          onClick={()=>research(false,"deep")}>专家深度研判</button>
        {report?.run?.cached && report.run.mode!=="local" && <button type="button" className="sr-button" disabled={busy || !status.configured}
          onClick={()=>research(false,report.run?.deep?"deep":"quick",symbol,true)}>重新请求 AI</button>}
      </div>
      <p className="sr-meta">当前模式 {mode==="deep"?"专家深度研判":mode==="quick"?"AI 快速研判":"极速分析"}
        {report?.run?.cached && ` · 已复用 ${report.run.cachedAt || "已有"} 的研判快照`}</p>
      {!status.configured && <p className="sr-meta">极速分析可直接使用。AI 研判需要在主窗口设置 OpenRouter 密钥。</p>}
    </form>}

    {error && <div className="sr-error" role="alert">{error}</div>}
    {archived && <p className="sr-meta">历史行情快照 · {snapshot ? dateLabel(snapshot.observed) : ""}</p>}

    {view==="stock" && snapshot && <>
      {!office.covered && scanCard && <div className="sr-actions">
        <StockSnapshotQr key={scanCard.code} cards={[scanCard]} />
      </div>}
      <QuotePanel snapshot={latestQuote && quotedSnapshot ? {...quotedSnapshot, quote:{...quotedSnapshot.quote,...latestQuote},
        quote_delay:`腾讯报送时间 ${latestQuote.provider_time}`} : quotedSnapshot ?? snapshot}
        screening={screenData} position={closePosition} update={archived ? undefined : {run:updateHistory,busy:busy||!ready}} />
      <details id="stock-charts" className="sr-panel sr-stock-charts" open={chartsOpen}
        onToggle={event=>setChartsOpen(event.currentTarget.open)}>
        <summary>分时买卖点与 K 线</summary>
        {chartsOpen && <>
          <IntradayPanel key={snapshot.code} retrying={loadingMinutes}
            retry={!archived && status?.installed && snapshot.exchange!=="BJ" ? ()=>retryMinutes.current?.() : undefined}
            sessions={sessions} selected={sessionDay} select={openSession} rawDays={snapshot.series.rawDay?.bars??noBars}
            snapshot={quotedSnapshot ?? snapshot} quote={latestQuote ?? quotedSnapshot?.quote ?? snapshot.quote}
            archived={archived} now={now} observation={snapshot.intraday?.observation} feedError={[quoteError,intradayError].filter(Boolean).join(" ")} />
          <PriceChart key={`${snapshot.exchange}:${snapshot.code}`} minutes={minutes} sessions={sessions} openSession={openSession}
            snapshot={snapshot} cards={cards} value={chartValue}
            major={screenData?.risk==="major"} archived={archived} focus={structureFocus}
            simpleHolding={watch.find(item=>item.symbol.split(".")[0]===snapshot.code)?.simpleHolding}
            simpleRevision={`${marketResults.market?.createdAt??""}:${archiveRevision}:${screenData?.time??""}`}
            saveSimpleHolding={holding=>{
              const item=watch.find(w=>w.symbol.split(".")[0]===snapshot.code)
              if(item)updateWatch(watch.map(w=>w===item?{...w,simpleHolding:holding}:w))
              else if(holding)updateWatch([...watch,{symbol:snapshot.code,name:snapshot.name,simpleHolding:holding}])
            }} />
        </>}
      </details>
      <StockClosingOdds code={snapshot.code} observed={snapshot.observed} archived={archived} pinned={structureFocus?.code===snapshot.code ? structureFocus.pinned : undefined}/>
      <ValueSummary name={snapshot.name} code={snapshot.code} data={valueData} screen={screenData}
        period={valuePeriod} asOf={snapshot.observed} archived={archived} pending={busy}
        minimum={screenPrefs.ratio} onWatch={ticketReady ? saveWatchPrice : undefined}
        onOpen={() => {
          setTab("值博率研判")
          requestAnimationFrame(() => {
            reportPanel.current?.focus({ preventScroll: true })
            reportPanel.current?.scrollIntoView({ block: "start" })
          })
        }}
        live={snapshot.live && !!isFresh && !archived} />
      {lockedWatch && <p className="sr-meta">观察池已保存上限 {formatted(lockedWatch.ceiling," 元")} · 风险线 {formatted(lockedWatch.risk," 元")} · 复核截止 {lockedWatch.until}</p>}
      {screenData && <ScreenDetails row={screenData} settings={screenPrefs}/>}
      <div className="sr-actions">
        {screenData && !archived &&
        <button className="sr-button" disabled={watch.some(item=>item.symbol===screenData.code)}
          onClick={()=>updateWatch([...watch,{symbol:screenData.code,name:screenData.name}])}>加入自选</button>}
        {status?.configured && !busy && !archived && <button className="sr-button" type="button"
          onClick={()=>research(false,"quick",snapshot.code,true)}>AI 更新参考价位</button>}
        {mode==="deep" && tab!=="专家群聊" && <button className="sr-button" type="button"
          onClick={()=>setTab("专家群聊")}>查看专家群聊{experts.length>0 && ` · ${experts.length} 条`}</button>}
      </div>
    </>}
    {view==="stock" && tab==="专家群聊" && <ExpertFeed events={experts} stage={expertStage} progress={progress}
      busy={busy} mode={mode} report={report} conclusion={expertConclusion} archived={archived} openSummary={()=>{
        setTab("专家意见")
        requestAnimationFrame(()=>reportPanel.current?.scrollIntoView({block:"start"}))
      }}/>}
    {view==="stock" && (snapshot || experts.length > 0 || expertConclusion || primaryTask === "research") && <section className="sr-panel sr-results" ref={reportPanel} tabIndex={-1}>
      <div className="sr-actions">
        <label className="sr-select">报告章节
          <select className="sr-field" value={tab} onChange={event => setTab(event.target.value)}>
            {tabs.map(item => <option key={item}>{item}</option>)}
          </select>
        </label>
      </div>
      <div hidden={tab !== "值博率研判"}>
        {snapshot && valueData
          ? <ValueWorkbench key={`${snapshot.code}:${valuePeriod}`} data={valueData} symbol={snapshot.code}
            period={valuePeriod} asOf={snapshot.observed} minimum={screenPrefs.ratio} live={snapshot.live && !!isFresh && !archived} />
          : <p className="sr-meta">{busy ? "正在核对行情与前复权日线。" : "此报告没有值博率数据，重新研判可生成。"}</p>}
      </div>
      {tab === "专家意见" && <>
        {report?.degraded && <p className="sr-meta">专家意见有缺项，行情与价位结论见上方。</p>}
        {(report?.markdown || report?.native_markdown) && <div className="sr-segments" aria-label="专家报告版本">
          <button aria-pressed={full === "summary"} onClick={() => setFull("summary")}>专家结论</button>
          <button aria-pressed={full === "experts"} onClick={() => setFull("experts")}>完整专家报告</button>
          {report.native_markdown && <button aria-pressed={full === "original"} onClick={() => setFull("original")}>上游原始 Markdown</button>}
        </div>}
        {full === "original" && report?.native_markdown ? <p className="sr-copy">{report.native_markdown}</p>
          : full === "experts" && report?.markdown ? <p className="sr-copy">{report.markdown}</p>
          : conclusionText && (conclusionStatus === "final" || conclusionStatus === "partial") ? <>
            <h2>{conclusionStatus === "partial" ? "阶段综合意见" : "专家结论"}</h2>
            <p className="sr-copy">{conclusionText.replace(/```json[\s\S]*?```/gi, "").trim() || conclusionText}</p>
          </> : partialOpinions.length ? <>
            <h2>阶段意见摘录</h2>
            <p className="sr-meta">{primaryTask === "research" ? "综合结论生成中，当前可查看已完成的专家意见。" : "本轮综合未完成，已保留以下专家意见。"}</p>
            {partialOpinions.map(({role, text}) => <details className="sr-value-summary-details" key={role} open={role === partialOpinions[0].role}>
              <summary>{role}</summary><p className="sr-copy">{text}</p>
            </details>)}
          </> : <p className="sr-meta">{primaryTask === "research"
            ? expertStage ? `${expertStage.role} · ${expertStage.activity}` : "正在生成专家意见。"
            : report?.run?.mode !== "local" && conclusionText ? conclusionText : "本次暂无专家意见，可查看行情与价位依据。"}</p>}
        {report && (report.usage || !!report.response_notes?.length) && <details className="sr-value-summary-details">
          <summary>模型调用详情</summary>
          {report.response_notes?.map(note => <p className="sr-meta" key={note}>{note}</p>)}
          {report.usage && <p className="sr-meta">
          模型请求尝试 {report.usage.attempts} 次 · 响应 {report.usage.responses} 次 · 输入 {report.usage.input ?? "未知"} Token · 输出 {report.usage.output ?? "未知"} Token
          · 推理 {report.usage.reasoning ?? "未知"} Token · {report.usage.seconds} 秒 · 实际费用 {report.usage.cost ?? "未知"}
          <br />{report.usage.models.join(" · ")}
        </p>}
        {report?.usage?.fallbacks?.map(({ from, to, reason }) => <p className="sr-meta" key={JSON.stringify([from, to, reason])}>
          免费候补 {modelLabel(from)} → {modelLabel(to)}（{reason}）
        </p>)}
        </details>}
      </>}
      {tab === "买卖点研判" && <>
        <a className="sr-button sr-intraday-link" href="#stock-discipline" onClick={()=>setDisciplineOpen(true)}>查看买卖纪律宝典</a>
        {valuePeriod === "intraday"
          ? <a className="sr-button sr-intraday-link" href="#stock-charts" onClick={()=>setChartsOpen(true)}>查看分时图与盘中买卖点</a>
          : Object.keys(cards).length > 0 && <details className="sr-value-summary-details">
            <summary>查看技术观察价位</summary><PriceCards cards={cards} />
          </details>}
      </>}
      {tab === "技术分析" && <p className="sr-copy">{report?.sections["市场分析师"] || "暂无技术分析报告。"}</p>}
      {tab === "基本面" && <p className="sr-copy">{report?.sections["基本面分析师"] || "暂无基本面报告。"}</p>}
      {tab === "风险提示" && <p className="sr-copy">{report?.sections["风险评估总结"] || "暂无风险评估报告。"}</p>}
      {tab === "数据来源" && snapshot && <>
        <p className="sr-meta">报价 · {snapshot.quote_source} · {snapshot.quote_delay}</p>
        <ul>{Object.entries(snapshot.series).map(([key, entry]) =>
          <li key={key} className="sr-source">{grains[key]} · {entry.source} · {entry.adjust} · 最后数据 {entry.bars.at(-1)?.time}
            {entry.endpoint && <small>{entry.endpoint}</small>}
          </li>)}</ul>
        {snapshot.missing.length > 0 && <ul>{snapshot.missing.map(item => <li className="sr-source" key={item}>{item}</li>)}</ul>}
      </>}
      <p className="sr-meta">供投资研究参考。请以交易所公布的规则和实际行情为准。</p>
    </section>}
    </div>
  </main>
}

createRoot(document.getElementById("root")!).render(<App />)
