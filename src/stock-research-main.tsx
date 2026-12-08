import { createRoot } from "react-dom/client"
import { memo, useEffect, useMemo, useRef, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { listen, type UnlistenFn } from "@tauri-apps/api/event"
import { open } from "@tauri-apps/plugin-dialog"
import {
  Bar, Brush, CartesianGrid, ComposedChart, Line, ReferenceArea, ReferenceDot, ReferenceLine, Tooltip, XAxis, YAxis,
  type BarShapeProps,
} from "recharts"
import { ChartContainer } from "@/components/ui/chart"
import { CouncilMessageBubble } from "@/components/council/message-bubble"
import { assessPrice, historicalPosition, horizons, referenceParams, type Horizon, type ValueData } from "./stock-value-engine"
import { ValueSummary, ValueWorkbench } from "./stock-value-workbench"
import { StockScreen, ScreenDetails, keys as screenKeys, disciplineAlerts, mergePool, readLocal, screenSettings, writeLocal,
  type HotScan, type Ledger, type ScreenRow, type ScreenSettings, type WatchItem, type WatchScanResult } from "./stock-screening"
import { MarketScreen, type MarketMode, type MarketProgress, type MarketResult, type MarketScope } from "./stock-market-screen"
import "./index.css"
import "./components/council/council.css"
import "./stock-research.css"

const grains: Record<string, string> = { m1: "1 分钟", m5: "5 分钟", m15: "15 分钟", m30: "30 分钟", m60: "60 分钟", day: "日 K", week: "周 K", month: "月 K", rawDay: "不复权日 K", valueDay: "历史前复权日 K", valueMonth: "历史前复权月 K" }
const tabs = ["买卖点研判", "值博率研判", "综合结论", "专家群聊", "技术分析", "基本面", "风险提示", "数据来源"]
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
type ModelMatch = { tested_at: string; models: ModelAssessment[]; roles: Record<string, string> }
type Point = { time: string; open: number; close: number; low: number; high: number; volume: number }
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
type Report = {
  kind: "report"; conclusion: string; markdown: string; degraded: boolean; data: Snapshot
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
type Event = Expert | ExpertStage | Report | { kind: "snapshot"; data: Snapshot; cards?: Cards }
  | { kind: "value"; data: ValueData; period: string }
  | { kind: "screen" | "scan_row"; data: ScreenRow }
  | { kind: "hot_row"; data: ScreenRow }
  | { kind: "hot_list"; count: number; fetchedAt: string; warnings: string[] }
  | MarketProgress
  | { kind: "progress"; text: string; bytes?: number; completed?: number; total?: number }
  | { kind: "error"; text: string }
type HistoryRow = { id: string; date: string; code: string; name?: string }

function dateLabel(value: string) {
  return new Intl.DateTimeFormat("zh-CN", {
    timeZone: "Asia/Shanghai", dateStyle: "short", timeStyle: "medium", hour12: false,
  }).format(new Date(value))
}

function formatted(value: number | null | undefined, suffix = "") {
  return value == null ? "—" : value.toLocaleString("zh-CN", { maximumFractionDigits: 3 }) + suffix
}

function ExpertFeed({ events, stage, progress, busy, mode, report, archived, openSummary }: {
  events: Expert[]; stage?: ExpertStage; progress: string; busy: boolean; mode: "local" | "quick" | "deep"
  report?: Report; archived: boolean; openSummary: () => void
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
  const summary = busy ? stage ? `${stage.role} · ${stage.activity}` : progress || "正在准备专家研判"
    : report?.run?.cached ? "复用本地专家快照"
    : complete.length ? archived ? "已保存的专家发言" : report?.degraded || !report ? "已保留收到的专家发言" : "专家研判结束"
    : mode === "local" && !archived ? "极速分析使用本地规则。使用「专家深度研判」可查看多位专家发言。"
    : "本次暂无已保存的专家发言。"
  return <section className="sr-panel sr-expert-feed" aria-label="专家群聊">
    <div className="sr-heading"><h2>专家群聊</h2>
      <button type="button" className="sr-button" onClick={openSummary}>查看综合结论</button></div>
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

type ChartRange = { days: number } | { from: string; through: string } | { all: true }
type ChartView = { grain?: string; ranges?: Record<string, ChartRange> }
type ChartPoint = Point & { from: string; range: [number, number]; ma: number | null }
const recentChartWindows = [20, 60, 120, 250]
const maxChartCandles = 320
const noBars: Point[] = []
const noCards: Cards = {}
const chartTimeLabel = (time: string) => time.length > 10 ? time.slice(11) : time.slice(5)

function chartRangeIndexes(bars: Point[], grain: string, range?: ChartRange) {
  const last = bars.length - 1
  if (last < 0) return { startIndex:0, endIndex:0 }
  if (range && "from" in range) {
    const length = grain === "valueMonth" ? 7 : range.from.length
    const first = bars.findIndex(bar => bar.time.slice(0,length) >= range.from.slice(0,length))
    const startIndex = first < 0 ? last : first
    const after = bars.findIndex(bar => bar.time.slice(0,length) > range.through.slice(0,length))
    return {startIndex, endIndex:after < 0 ? last : Math.max(startIndex, after - 1)}
  }
  const size = range && "days" in range ? range.days : grain === "valueDay" ? 300 : 100
  const showAll = range ? "all" in range : grain === "valueMonth"
  return {startIndex:showAll ? 0 : Math.max(0,last + 1 - size), endIndex:last}
}

function chartPoints(bars: Point[], start: number, end: number, bucketSize: number): ChartPoint[] {
  const points: ChartPoint[] = []
  for (let first = start; first <= end && first < bars.length; first += bucketSize) {
    const last = Math.min(end, first + bucketSize - 1)
    const open = bars[first]
    const close = bars[last]
    let { low, high, volume } = open
    for (let index = first + 1; index <= last; index++) {
      const bar = bars[index]
      low = Math.min(low, bar.low)
      high = Math.max(high, bar.high)
      volume += bar.volume
    }
    let ma = null
    if (last >= 4) {
      let sum = 0
      for (let index = last - 4; index <= last; index++) sum += bars[index].close
      ma = sum / 5
    }
    points.push({ time: close.time, from: open.time, open: open.open, close: close.close,
      low, high, volume, range: [low, high], ma })
  }
  return points
}

const PriceChart = memo(function PriceChart({ snapshot, cards, value }: { snapshot: Snapshot; cards: Cards; value?: ValueData }) {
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
  const viewKey = `stock-chart-view:${snapshot.exchange}:${snapshot.code}`
  const [view, setView] = useState<ChartView>(() => readLocal(viewKey, {}) || {})
  const grain = view.grain && choices.includes(view.grain) ? view.grain : history?.bars.length ? "valueMonth" : choices[0]
  const [showCandles, setShowCandles] = useState(false)
  const [guides, setGuides] = useState(false)
  const pendingBrush = useRef<number>(undefined)
  const entry = series[grain]
  const bars = entry?.bars ?? noBars
  const range = view.ranges?.[grain]
  const {startIndex,endIndex} = chartRangeIndexes(bars, grain, range)
  const bucketSize = Math.max(1, Math.ceil((endIndex - startIndex + 1) / maxChartCandles))
  const points = useMemo(() => chartPoints(bars, startIndex, endIndex, bucketSize), [bars, startIndex, endIndex, bucketSize])
  useEffect(() => { writeLocal(viewKey, view) }, [viewKey, view])
  useEffect(() => () => window.clearTimeout(pendingBrush.current), [grain, bars, range])
  const historical = grain === "valueDay" || grain === "valueMonth"
  const quantiles = useMemo(() => historical && history && guides
    ? historicalPosition(history,{label:"近 3 年",years:3}) : undefined, [historical, history, guides])
  if (!entry) return null
  const plan = value?.plans.base?.fields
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
  return <section className="sr-panel sr-market-chart" aria-label="行情图">
    <div className="sr-heading">
      <div className="sr-segments" aria-label="行情粒度">
        {choices.map(choice => <button key={choice} aria-pressed={grain === choice} onClick={() => setView(previous=>({...previous,grain:choice}))}>{grains[choice]}</button>)}
      </div>
      {intraday && <button className="sr-button" onClick={() => setShowCandles(!showCandles)}>{showCandles ? "切换分时线" : "切换 K 线"}</button>}
      {(historical || entry.adjust === "不复权" && value) &&
        <button className="sr-button" aria-pressed={guides} onClick={() => setGuides(!guides)}>参考线</button>}
    </div>
    {historical && <div className="sr-segments sr-chart-windows" aria-label="历史图表范围">
      {recentChartWindows.map(days=><button key={days} type="button"
        aria-pressed={grain === "valueDay" && !!range && "days" in range && range.days === days}
        onClick={()=>chooseRange("valueDay", {days})}>近 {days} 个交易日</button>)}
      <button type="button" aria-pressed={startIndex === 0 && endIndex === entry.bars.length - 1}
        onClick={()=>chooseRange(grain, {all:true})}>全区间</button>
    </div>}
    <ChartContainer config={{}} className="sr-chart">
      <ComposedChart key={grain} data={points} margin={{ top: 10, right: 20, left: 0, bottom: 0 }}>
        <CartesianGrid vertical={false} stroke="#e3e8ee" />
        <XAxis dataKey="time" minTickGap={48}
          tickFormatter={historical && bucketSize > 1 ? (label: string) => label.slice(0, 7) : chartTimeLabel} />
        <YAxis yAxisId="price" width={54} domain={["dataMin", "dataMax"]} />
        <YAxis yAxisId="volume" hide domain={[0, (max: number) => max * 5 || 1]} />
        <Tooltip cursor={{ stroke: "#91a4b8" }} content={({ active, payload }) => {
          const bar = payload?.[0]?.payload as ChartPoint | undefined
          if (!active || !bar) return null
          return <div className="sr-tooltip">
            <strong>{bar.from === bar.time ? bar.time : `${bar.from} 至 ${bar.time}`}</strong>
            <div>开 {formatted(bar.open)} · 收 {formatted(bar.close)}</div>
            <div>高 {formatted(bar.high)} · 低 {formatted(bar.low)}</div>
            <div>量 {formatted(bar.volume)}（{entry.volume_unit}）</div>
          </div>
        }} />
        <Bar yAxisId="volume" dataKey="volume" fill="#cbd6e0" isAnimationActive={false} />
        {intraday && !showCandles
          ? <Line yAxisId="price" dataKey="close" stroke="#4b729b" dot={false} isAnimationActive={false} />
          : <Bar yAxisId="price" dataKey="range" shape={Candle} isAnimationActive={false} />}
        <Line yAxisId="price" dataKey="ma" stroke="#927538" strokeDasharray="5 3" dot={false} isAnimationActive={false} />
        {entry.adjust === "不复权" && Object.entries(cards).map(([key, card]) =>
          <ReferenceArea key={key} yAxisId="price" y1={card.low} y2={card.high} fill="#5478a4" fillOpacity={.14} />
        )}
        {overlays.map(([label, y]) => y != null && <ReferenceLine key={label} yAxisId="price" y={y} ifOverflow="extendDomain"
          stroke="#667e96" strokeDasharray="4 4" label={{ value: label, position: "insideTopRight", fontSize: 10 }} />)}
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

function sessionMinute(time: string) {
  const minutes = Number(time.slice(11, 13)) * 60 + Number(time.slice(14, 16))
  if (minutes >= 570 && minutes <= 690) return minutes - 570
  if (minutes >= 780 && minutes <= 900) return minutes - 659
  return -1
}

const sessionTicks = new Map([[0,"09:30"], [60,"10:30"], [120,"11:30 / 13:00"], [181,"14:00"], [241,"15:00"]])
const intradayColors = { buy: "#24785e", sell: "#a5701f", risk: "#b22d3b" } as const

function intradayPollingWindow() {
  const beijing = new Date(Date.now() + 28_800_000)
  const minute = beijing.getUTCHours() * 60 + beijing.getUTCMinutes()
  return beijing.getUTCDay() > 0 && beijing.getUTCDay() < 6 &&
    ((minute >= 570 && minute <= 690) || (minute >= 780 && minute <= 900))
}

function IntradayPanel({ snapshot, quote, archived, now, feedError, observation }: {
  snapshot: Snapshot; quote: Quote; archived: boolean; now: number; feedError?: string; observation?: IntradayObservation | null
}) {
  const [sellable, setSellable] = useState(false)
  const series = snapshot.series.m1
  const { last, day, points } = useMemo(() => {
    const cutoff = snapshot.observed.slice(0, 16).replace("T", " ")
    const bars = series?.bars.filter(bar => sessionMinute(bar.time) >= 0 && bar.time <= cutoff) ?? []
    const last = bars.at(-1)
    const day = last?.time.slice(0, 10)
    const sessionBars = new Map(bars.filter(bar => bar.time.slice(0, 10) === day).map(bar => [sessionMinute(bar.time), bar]))
    const points = Array.from({ length: 242 }, (_, minute) => ({ minute, ...sessionBars.get(minute) }))
    return { last, day, points }
  }, [series, snapshot.observed])
  const delay = last ? now - Date.parse(last.time.replace(" ", "T") + ":00+08:00") : Infinity
  const session = snapshot.intraday
  const clock = new Date(now + 28_800_000)
  const minute = clock.getUTCHours() * 60 + clock.getUTCMinutes()
  const stillTrading = session?.phase === "上午连续竞价" && minute >= 570 && minute < 690
    || session?.phase === "下午连续竞价" && minute >= 780 && minute < 897
  const live = !archived && !!session?.live && stillTrading && delay >= 0 && delay <= 180_000
  const cards = live ? session.cards ?? {} : {}
  const dailyObservation = session?.observation ?? observation
  const observationAge = dailyObservation?.asOf
    ? now + 28_800_000 - Date.parse(dailyObservation.asOf + "T00:00:00Z") : Infinity
  const showObservation = dailyObservation && (archived || observationAge >= 0 && observationAge < 8 * 86_400_000)
  const sameDay = day === snapshot.observed.slice(0, 10)
  const previousClose = day === quote.provider_time?.slice(0, 10) ? quote.last_close : undefined
  const quoteTime = quote.provider_time ?? ""
  const quoteAge = now - Date.parse(quoteTime.replace(" ", "T") + "+08:00")
  const slot = sessionMinute(quoteTime)
  const marker = !archived && last && day === quoteTime.slice(0, 10) && quoteTime >= last.time &&
    slot >= 0 && quoteAge >= -3000 && quoteAge <= 45_000 && !quote.is_stale && typeof quote.price === "number"
    ? { x:Math.min(241, slot + Number(quoteTime.slice(17, 19))/60), y:quote.price } : undefined
  return <section id="stock-intraday" className="sr-panel sr-intraday" aria-label="个股分时走势与买卖点">
    <div className="sr-heading"><h2>分时走势</h2>
      <span className="sr-meta">{day ? `${day} · ${archived || !sameDay ? "历史分时" : "当日分时"} · 更新至 ${last?.time.slice(11)}` : "暂无分钟行情"}</span>
    </div>
    {!archived && snapshot.exchange !== "BJ" && <p className="sr-meta">交易时段报价约 3 秒更新，分钟线约 15 秒更新。{marker && ` 蓝点为最新报价 ${quoteTime.slice(11)}。`}{feedError && ` ${feedError}`}</p>}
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
            return active && bar?.time ? <div className="sr-tooltip"><strong>{bar.time}</strong>
              <div>价格 {formatted(bar.close, " 元")}</div><div>成交量 {formatted(bar.volume, ` ${series.volume_unit}`)}</div>
            </div> : null
          }} />
          <Bar yAxisId="volume" dataKey="volume" fill="#cbd6e0" barSize={3} isAnimationActive={false} />
          <Line yAxisId="price" dataKey="close" stroke="#365e87" dot={false} activeDot={{ r: 3 }} isAnimationActive={false} />
          {marker && last && <ReferenceLine yAxisId="price" segment={[{x:sessionMinute(last.time),y:last.close},marker]}
            ifOverflow="extendDomain" stroke="#2563a8" strokeDasharray="4 3" />}
          {marker && <ReferenceDot yAxisId="price" x={marker.x} y={marker.y} r={4} ifOverflow="extendDomain" fill="#2563a8" stroke="#fff" />}
          {previousClose != null && <ReferenceLine yAxisId="price" y={previousClose} ifOverflow="extendDomain"
            stroke="#647689" strokeDasharray="5 3" label={{ value: "昨收", position: "insideTopRight", fontSize: 11 }} />}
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
      <p className="sr-meta">{series.source} · 1 分钟不复权 · 灰柱为成交量 · 北京时间</p>
    </> : <p className="sr-meta">{snapshot.exchange === "BJ" ? "当前分时行情源暂未覆盖北交所。" : "暂未取得有效分时数据，可刷新行情重试。"}</p>}
    <div className="sr-intraday-analysis">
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
    </div>
  </section>
}

function QuotePanel({ snapshot }: { snapshot: Snapshot }) {
  const quote = snapshot.quote
  const deltas = quote.change_pct == null ? "" : quote.change_pct > 0 ? " sr-rise" : quote.change_pct < 0 ? " sr-fall" : ""
  return <section className="sr-panel sr-quote">
    <div className="sr-heading">
      <div><h2>{snapshot.name || snapshot.code}</h2><p className="sr-meta">{snapshot.exchange} {snapshot.code} {snapshot.phase && ` · ${snapshot.phase}`}</p></div>
      <div className={`sr-last${deltas}`}><strong>{formatted(quote.price, " 元")}</strong><span>{formatted(quote.change_pct, "%")}</span></div>
    </div>
    <details><summary>行情与估值明细</summary><dl>{([
      ["昨收", quote.last_close], ["今开", quote.open], ["最高", quote.high], ["最低", quote.low], ["成交额", quote.amount_wan, " 万元"],
      ["分时成交量（样本）", quote.minute_volume, quote.minute_volume_unit ? ` ${quote.minute_volume_unit}` : ""],
      ["涨停价", quote.limit_up], ["跌停价", quote.limit_down],
      ["市盈率（TTM）", quote.pe_ttm || undefined, " 倍"], ["市净率（PB）", quote.pb || undefined, " 倍"],
      ["总市值", quote.total_mcap_yi, " 亿元"],
    ] as const).map(([label, value, suffix]) => <div key={label}><dt>{label}</dt><dd>{formatted(value, suffix)}</dd></div>)}</dl></details>
    <p className="sr-meta">{dateLabel(snapshot.observed)}（北京时间取数） · {snapshot.quote_delay}{quote.stale_reason ? ` · ${quote.stale_reason}` : ""}</p>
  </section>
}

function TradingDiscipline({ open, onToggle }: { open: boolean; onToggle: (open: boolean) => void }) {
  return <details className="sr-panel sr-discipline" id="stock-discipline" open={open} onToggle={event=>onToggle(event.currentTarget.open)}>
    <summary>买卖纪律宝典 · 宁可错过，不可买贵</summary>
    <dl className="sr-discipline-rules">
      <div><dt>买入前先定上限</dt><dd>说清目标靠什么兑现、下行会到哪里，再把双向成本算进去。价格超上限就等。行情上涨时沿用原上限，证据变化后重新研判。</dd></div>
      <div><dt>证据薄弱就留在观察池</dt><dd>股价分位用来定位。盈利、经营现金流和公告用来核对目标价。人气只作为找候选的线索。股息要看经营现金流能否覆盖。</dd></div>
      <div><dt>到价还要过风险关</dt><dd>到价后核对最新行情、公告和原方案是否有效。若达标价已落在风险线以内，就退出这套买入方案。</dd></div>
      <div><dt>分批前先算总共能亏多少</dt><dd>先留足生活备用金，再按最坏情景确定可承受亏损。分批使用同一个总风险预算，风险条件破坏后重新评估。</dd></div>
      <div><dt>持有后用今天的价重算</dt><dd>到目标价时复核剩余上涨空间。触及风险线、出现重大风险或方案到期时，按可卖持仓、成交条件和最新证据复核退出计划。</dd></div>
    </dl>
    <p className="sr-meta">依据《猫笔刀的值博率：宁可错过，不可买贵》提炼。软件基准采用涨跌各 50% 的情景权重。</p>
  </details>
}

function App() {
  const [status, setStatus] = useState<Status>()
  const [ready, setReady] = useState(false)
  const [busy, setBusy] = useState(false)
  const [marketResults,setMarketResults] = useState<Partial<Record<MarketScope,MarketResult|null>>>({})
  const [marketProgress,setMarketProgress] = useState<MarketProgress>()
  const [marketMode,setMarketMode] = useState<MarketMode>()
  const [marketScope,setMarketScope] = useState<MarketScope>()
  const [marketNotice,setMarketNotice] = useState("")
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
  const [view, setView] = useState<"screen"|"stock"|"pool"|"history">("screen")
  const [mode, setMode] = useState<"local"|"quick"|"deep">("local")
  const [tab, setTab] = useState("买卖点研判")
  const [disciplineOpen, setDisciplineOpen] = useState(false)
  const reportPanel = useRef<HTMLElement>(null)
  const [full, setFull] = useState<"summary" | "experts" | "original">("summary")
  const [snapshot, setSnapshot] = useState<Snapshot>()
  const [intradayFeed, setIntradayFeed] = useState<Snapshot>()
  const [intradayError, setIntradayError] = useState<string>()
  const [quoteFeed, setQuoteFeed] = useState<QuoteFeed>()
  const [quoteError, setQuoteError] = useState<string>()
  const [previewCards, setPreviewCards] = useState<Cards>({})
  const [report, setReport] = useState<Report>()
  const [valueEvent, setValueEvent] = useState<Extract<Event, {kind:"value"}>>()
  const [screenEvent, setScreenEvent] = useState<ScreenRow>()
  const [screenPrefs,setScreenPrefs] = useState<ScreenSettings>(screenSettings)
  const [watch,setWatch] = useState<WatchItem[]>(()=>readLocal(screenKeys.watch,[]))
  const [scanRows,setScanRows] = useState<ScreenRow[]>(()=>readLocal(screenKeys.rows,[]))
  const [hotScan,setHotScan] = useState<HotScan>({rows:[],count:0})
  const [ledger,setLedger] = useState<Ledger>(()=>readLocal(screenKeys.ledger,{}))
  const [attention,setAttention] = useState("")
  const [experts, setExperts] = useState<Expert[]>([])
  const [expertStage, setExpertStage] = useState<ExpertStage>()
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

  async function checkModels() {
    setCheckingModels(true)
    setModelNotice("")
    try {
      setAccountModels(await invoke<string[]>("stock_check_models"))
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
    let stop: UnlistenFn | undefined
    const listener = listen<Event>("stock-research-event", ({ payload }) => {
      if (payload.kind === "expert") setExperts(items => [...items, payload])
      if (payload.kind === "expert_stage") setExpertStage(payload)
      if (payload.kind === "value") setValueEvent(payload)
      if (payload.kind === "screen") setScreenEvent(payload.data)
      if (payload.kind === "scan_row") setScanRows(rows => [payload.data,...rows.filter(row=>row.code!==payload.data.code)].slice(0,300))
      if (payload.kind === "hot_list") setHotScan(scan => ({...scan,count:payload.count,fetchedAt:payload.fetchedAt,warnings:payload.warnings}))
      if (payload.kind === "market_progress") setMarketProgress(payload)
      if (payload.kind === "hot_row") setHotScan(scan => ({...scan,rows:[...scan.rows.filter(row=>row.code!==payload.data.code),payload.data]}))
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
    Promise.all([listener, refresh()]).then(() => { if (!stopped) setReady(true) }).catch(showError)
    listener.then(unlisten => { if (stopped) unlisten(); else stop = unlisten }).catch(showError)
    return () => { stopped = true; stop?.() }
  }, [])

  const visibleCards = report?.cards || previewCards
  const currentCode = snapshot?.code
  const currentExchange = snapshot?.exchange
  useEffect(() => {
    if (view !== "stock" || !currentCode || currentExchange === "BJ" || !status?.installed || archived || settings) return
    let active = true
    let holiday: string | undefined
    setIntradayError(undefined)
    setQuoteError(undefined)
    function poll(interval: number, fetch: () => Promise<void>, setFailure: (text: string) => void, message: string) {
      let timer = 0
      let failures = 0
      const step = async () => {
        if (!active) return
        if (document.visibilityState !== "visible" || !intradayPollingWindow() ||
            holiday === new Date(Date.now() + 28_800_000).toISOString().slice(0, 10)) {
          timer = window.setTimeout(step, interval)
          return
        }
        const started = Date.now()
        try { await fetch(); failures = 0 }
        catch { failures = Math.min(failures + 1, 4); if (active) setFailure(message) }
        const delay = failures ? Math.min(60_000, interval * 2 ** failures) : Math.max(300, interval - (Date.now() - started))
        if (active) timer = window.setTimeout(step, delay)
      }
      void step()
      return () => window.clearTimeout(timer)
    }
    const stopMinutes = poll(15_000, async () => {
      const {data} = await invoke<{data:Snapshot}>("stock_intraday_refresh", {symbol:currentCode,minutes:true})
      if (!active || data.code !== currentCode) return
      if (data.intraday?.phase?.startsWith("非交易日")) holiday = data.observed.slice(0, 10)
      if (!data.series.m1?.bars.length) throw new Error("No minute history")
      setIntradayFeed(previous=>previous?.code === data.code && previous.observed > data.observed ? previous : data)
      setIntradayError(undefined)
      setNow(Date.now())
    }, setIntradayError, "分钟线更新失败，暂显示上次数据。")
    const stopQuotes = poll(3000, async () => {
      const data = await invoke<QuoteFeed>("stock_intraday_refresh", {symbol:currentCode,minutes:false})
      if (!active || data.code !== currentCode) return
      setQuoteFeed(previous=>previous?.code === data.code && (previous.quote.provider_time ?? "") >= (data.quote.provider_time ?? "")
        ? previous : data)
      setQuoteError(undefined)
      setNow(Date.now())
    }, setQuoteError, "报价刷新失败，暂显示上次报价。")
    return () => { active = false; stopMinutes(); stopQuotes() }
  }, [view, currentCode, currentExchange, status?.installed, archived, settings])

  useEffect(() => {
    if (!intradayFeed?.intraday?.live && !snapshot?.intraday?.live && !Object.keys(visibleCards).length) return
    setNow(Date.now())
    const timer = window.setInterval(() => setNow(Date.now()), 15_000)
    return () => window.clearInterval(timer)
  }, [visibleCards, snapshot?.intraday?.live, intradayFeed?.intraday?.live])

  async function perform(action: () => Promise<void>, label: string) {
    setError("")
    setProgress(label)
    setBusy(true)
    try { await action() } catch (reason) { showError(reason) }
    finally { setBusy(false); setProgress("") }
  }

  function changeSetting<K extends keyof typeof defaults>(field: K, value: typeof defaults[K]) {
    const updated = { ...models, [field]: value }
    setModels(updated)
    localStorage.setItem("stock-research-models", JSON.stringify(updated))
  }

  const validModel = (value: string) => status?.models.some(model => model.id === value)
  const quickModel = validModel(models.quickModel) ? models.quickModel : status?.quick_default
  const deepModel = validModel(models.deepModel) ? models.deepModel : status?.deep_default

  function research(quoteOnly: boolean, requested:"local"|"quick"|"deep"="local", input=symbol, refreshAI=false, selectedPeriod=period) {
    if (!status || busy || !input.trim()) return
    setView("stock")
    setSymbol(input)
    setMode(requested)
    const same=!!snapshot && !archived && [snapshot.code,snapshot.name].includes(input.trim()) && (report?.run?.period || valueEvent?.period)===selectedPeriod
    if (!same) {
      setSnapshot(undefined)
      setPreviewCards({})
      setValueEvent(undefined)
      setScreenEvent(undefined)
    }
    setReport(undefined)
    setExperts([])
    setExpertStage(undefined)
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
    }, "启动股票组件…")
  }

  function scan(symbols:string[],refresh:boolean,capture=false) {
    if (!status?.installed || busy || !symbols.length || symbols.length>240) return
    void perform(async () => {
      const skipped:string[]=[]
      const captured=new Map<string,ScreenRow>()
      if(capture)setWatchScan({symbols:symbols.join("\n"),rows:[]})
      for (let offset=0;offset<symbols.length;offset+=24) {
        const result=await invoke<{skipped?:string[];rows?:ScreenRow[]}>("stock_screen",{symbols:symbols.slice(offset,offset+24),refresh,
          threshold:screenPrefs.drawdown/100,peakWindow:screenPrefs.window})
        skipped.push(...result.skipped||[])
        if(capture){
          for(const row of result.rows ?? []) captured.set(row.code,row)
          setWatchScan({symbols:symbols.join("\n"),rows:[...captured.values()]})
        }
      }
      if(skipped.length)setAttention(`已扫描有效股票。未识别 ${skipped.length} 项：${skipped.slice(0,8).join("、")}`)
    }, "正在准备自选行情…")
  }

  function scanHot() {
    if (!status?.installed || busy) return
    setHotScan({rows:[],count:0})
    void perform(async () => {
      const {rows} = await invoke<{rows:ScreenRow[]}>("stock_screen",{symbols:[],hot:true,refresh:false,
        threshold:screenPrefs.drawdown/100,peakWindow:screenPrefs.window})
      setHotScan(scan=>({...scan,rows}))
    }, "正在取得市场热门股…")
  }

  async function runMarket(mode:MarketMode, minimum:number, scope:MarketScope) {
    if (!status?.installed || marketRunning.current) return
    marketRunning.current=true
    setMarketMode(mode)
    setMarketScope(scope)
    setMarketNotice("")
    setMarketProgress(undefined)
    try {
      let result=await invoke<{data:MarketResult|null}>("stock_market_screen",{mode,minimum,scope})
      if(mode==="local" && (!result.data?.cached || scope==="decline" && !result.data.comparisonDay)) {
        setMarketMode("update")
        result=await invoke<{data:MarketResult|null}>("stock_market_screen",{mode:"update",minimum,scope})
      }
      setMarketResults(previous=>({...previous,[scope]:result.data}))
    } catch (reason) {
      setMarketNotice(String(reason).includes("取消") ? "已停止。已保存的日线下次可继续使用。" : String(reason))
    } finally {
      marketRunning.current=false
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
    if (!status?.installed || !screenPrefs.automatic || !watch.length || busy) return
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
  },[status?.installed,screenPrefs,watch,busy])

  async function showHistory() {
    setHistory(await invoke<HistoryRow[]>("stock_history", { reportId: null }))
  }

  async function loadReport(id: string) {
    const events = await invoke<Event[]>("stock_history", { reportId: id })
    const saved = events.findLast((event): event is Report => event.kind === "report")
    const data = events.find((event): event is Extract<Event, {kind: "snapshot"}> => event.kind === "snapshot")
    setArchived(true)
    setView("stock")
    setSnapshot(saved?.data || data?.data)
    setPreviewCards(data?.cards || {})
    setReport(saved)
    setScreenEvent(saved?.screening)
    setValueEvent(events.find((event): event is Extract<Event, {kind:"value"}> => event.kind === "value"))
    const received=events.filter((event): event is Expert => event.kind === "expert")
    setExperts(received)
    setExpertStage(undefined)
    const deep=saved?.run?.deep===true || received.length>1
    setMode(deep?"deep":saved?.run?.mode==="local"?"local":"quick")
    setTab(deep || !saved ? "专家群聊" : "买卖点研判")
    setFull("summary")
  }

  const lastMinute = snapshot?.series.m1?.bars.at(-1)?.time
  const quotedSnapshot = !archived && snapshot && intradayFeed?.code === snapshot.code && intradayFeed.observed >= snapshot.observed
    ? intradayFeed : snapshot
  const latestQuote = !archived && quotedSnapshot && quoteFeed?.code === quotedSnapshot.code &&
    (quoteFeed.quote.provider_time ?? "") >= (quotedSnapshot.quote.provider_time ?? "") ? quoteFeed.quote : undefined
  const isFresh = !snapshot?.phase || (lastMinute && now - new Date(lastMinute.replace(" ", "T") + ":00+08:00").getTime() <= 180_000)
  const cards = archived || isFresh ? visibleCards : noCards
  const valueData = report?.value || valueEvent?.data
  const screenData = report?.screening || screenEvent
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
  return <main className="sr-page">
    <header className="sr-heading sr-header">
      <h1>AI 股票研判</h1>
      <div className="sr-actions">
        <button className="sr-button" aria-expanded={settings} onClick={() => setSettings(!settings)}>研判设置</button>
      </div>
    </header>
    <nav className="sr-segments sr-stock-nav" aria-label="股票模块">
      {([["screen","极速选股"],["stock","个股研判"],["pool","股票观察池"],["history","分析记录"]] as const)
        .map(([id,label])=><button key={id} aria-pressed={view===id} onClick={()=>{
          setView(id)
          if (id==="history"&&!history&&!busy) void showHistory().catch(showError)
        }}>{label}</button>)}
    </nav>
    {marketMode==="update" && view!=="screen" && <p className="sr-meta" role="status">
      全市场行情正在后台更新{marketProgress ? ` · ${marketProgress.completed} / ${marketProgress.total}` : ""}
    </p>}
    <TradingDiscipline open={disciplineOpen} onToggle={setDisciplineOpen}/>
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
        <button className="sr-primary" disabled={busy || !ready || !archive || !/^[a-f0-9]{64}$/i.test(digest)} onClick={() => void perform(async () => {
          await invoke("stock_install", { archive, sha256: digest })
          await refresh()
          setSettings(false)
        }, "准备安装组件…")}>{status.installed ? "更新 / 修复" : "安装组件"}</button>
      </div>
      {status.installed && <div className="sr-actions">
        <button className="sr-button" disabled={busy || !!marketMode} onClick={() => void perform(async () => {
          await invoke("stock_remove", { cacheOnly: true })
        }, "清理个股临时缓存…")}>清理个股临时缓存</button>
        <button className="sr-button" disabled={busy || !!marketMode} onClick={() => {
          if (!window.confirm("卸载股票组件？本地历史研判仍可查看。")) return
          void perform(async () => {
            await invoke("stock_remove", { cacheOnly: false })
            await refresh()
          }, "卸载股票组件…")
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
              if (next.configured && status.configured) return checkModels()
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
          <button className="sr-button" disabled={busy || checkingModels || !status.configured} onClick={() => void perform(async () => {
            setModelMatch(undefined)
            const result = await invoke<ModelMatch>("stock_test_models")
            setModelMatch(result)
            setAccountModels(result.models.filter(model => model.eligible).map(model => model.id))
            setModelNotice("")
          }, "正在核对账号并测试免费模型…")}>测试可用模型</button>
          <button className="sr-button" disabled={busy || !modelMatch || !recommendedRoles.length || applied} onClick={() => {
            if (modelMatch) changeSetting("roleModels", { ...models.roleModels, ...modelMatch.roles })
          }}>{applied ? "已应用智能匹配" : "一键智能匹配角色"}</button>
        </div>
        {modelMatch && <>
          <details className="sr-model-results">
            <summary>{dateLabel(modelMatch.tested_at)} 测试结果 · {modelMatch.models.filter(model => model.tool_ms != null && model.analysis_ms != null).length} 款通过工具和中文格式</summary>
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

    {status?.installed && (view==="screen" || view==="pool") &&
      <StockScreen key={view} rows={scanRows} watchScan={watchScan} hotScan={hotScan} settings={screenPrefs} setSettings={applySettings} watch={watch}
        updateWatch={updateWatch} openStock={(value,requested)=>research(false,requested,value)} onScan={scan}
        onScanHot={scanHot} busy={busy||!ready} ledger={ledger} pool={view==="pool"}
        marketBusy={!!marketMode}
        onEnterMarket={(scope,minimum)=>{if(marketResults[scope]===undefined)void runMarket("saved",minimum,scope)}}
        onMarketFilter={(scope,minimum,refresh)=>void runMarket(refresh?"update":"local",minimum,scope)}
        marketPanel={scope=><MarketScreen key={`${scope}:${marketResults[scope]?.createdAt ?? ""}`}
          scope={scope} result={marketResults[scope]} active={marketScope===scope ? marketMode : undefined}
          progress={marketScope===scope ? marketProgress : undefined} notice={marketScope===scope ? marketNotice : ""}
          onCancel={()=>void invoke("stock_cancel",{market:true}).catch(reason=>setMarketNotice(String(reason)))}
          stockBusy={busy||!ready} configured={status.configured}
          openStock={(code,mode)=>{setPeriod("swingTrade");research(false,mode,code,false,"swingTrade")}}/>}/>}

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
        {report?.run?.cached && <button type="button" className="sr-button" disabled={busy || !status.configured}
          onClick={()=>research(false,report.run?.deep?"deep":"quick",symbol,true)}>重新请求 AI</button>}
      </div>
      <p className="sr-meta">当前模式 {mode==="deep"?"专家深度研判":mode==="quick"?"AI 快速研判":"极速分析"}
        {report?.run?.cached && ` · 有效条件下复用 ${report.run.cachedAt || "已有"} 的专家快照`}</p>
      {!status.configured && <p className="sr-meta">极速分析可直接使用。AI 研判需要在主窗口设置 OpenRouter 密钥。</p>}
    </form>}

    {busy && <div className="sr-panel sr-heading sr-progress">
      <span role="status">{progress}</span>
      <button className="sr-button" onClick={() => void invoke("stock_cancel").catch(showError)}>取消任务</button>
    </div>}
    {error && <div className="sr-error" role="alert">{error}</div>}
    {archived && <p className="sr-meta">历史行情快照 · {snapshot ? dateLabel(snapshot.observed) : ""}</p>}

    {view==="stock" && tab==="专家群聊" && <ExpertFeed events={experts} stage={expertStage} progress={progress}
      busy={busy} mode={mode} report={report} archived={archived} openSummary={()=>{
        setTab("综合结论")
        requestAnimationFrame(()=>reportPanel.current?.scrollIntoView({block:"start"}))
      }}/>}
    {view==="stock" && mode==="deep" && tab!=="专家群聊" && <div className="sr-actions">
      <button className="sr-button" onClick={()=>setTab("专家群聊")}>查看专家群聊{experts.length>0 && ` · ${experts.length} 条`}</button>
    </div>}

    {view==="stock" && snapshot && <>
      <QuotePanel snapshot={latestQuote && quotedSnapshot ? {...quotedSnapshot, quote:{...quotedSnapshot.quote,...latestQuote},
        quote_delay:`腾讯报送时间 ${latestQuote.provider_time}`} : quotedSnapshot ?? snapshot} />
      <ValueSummary data={valueData} period={valuePeriod} asOf={snapshot.observed} cached={!!screenData?.cached || archived}
        minimum={screenPrefs.ratio} risk={screenData?.risk} onWatch={ticketReady ? saveWatchPrice : undefined}
        onReview={status?.configured && !busy ? () => research(false,"quick",snapshot.code,true) : undefined}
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
      {screenData && !archived && <div className="sr-panel sr-actions">
        <button className="sr-button" disabled={watch.some(item=>item.symbol===screenData.code)}
          onClick={()=>updateWatch([...watch,{symbol:screenData.code,name:screenData.name}])}>加入自选</button>
      </div>}
      <IntradayPanel key={snapshot.code} snapshot={quotedSnapshot ?? snapshot} quote={latestQuote ?? quotedSnapshot?.quote ?? snapshot.quote}
        archived={archived} now={now} observation={snapshot.intraday?.observation} feedError={[quoteError,intradayError].filter(Boolean).join(" ")} />
      <PriceChart key={`${snapshot.exchange}:${snapshot.code}`} snapshot={snapshot} cards={cards} value={valueData} />
    </>}
    {view==="stock" && (snapshot || experts.length > 0) && <section className="sr-panel sr-results" ref={reportPanel} tabIndex={-1}>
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
      {tab === "综合结论" && <>
        {report?.degraded && <p className="sr-meta">报告有数据缺项或未完成环节，详见数据来源。</p>}
        {report?.response_notes?.map(note => <p className="sr-meta" key={note}>{note}</p>)}
        {report?.markdown && <div className="sr-segments" aria-label="报告版本">
          <button aria-pressed={full === "summary"} onClick={() => setFull("summary")}>简明版</button>
          <button aria-pressed={full === "experts"} onClick={() => setFull("experts")}>完整专家报告</button>
          {report.native_markdown && <button aria-pressed={full === "original"} onClick={() => setFull("original")}>上游原始 Markdown</button>}
        </div>}
        {report && <p className="sr-copy">{
          full === "original" ? report.native_markdown : full === "experts" ? report.markdown
            : report.conclusion.replace(/```json[\s\S]*?```/gi, "").trim()
        }</p>}
        {!report && <p className="sr-meta">{busy ? "原生专家研判进行中。" : "这次任务未生成综合报告。"}</p>}
        {report?.usage && <p className="sr-meta">
          模型请求尝试 {report.usage.attempts} 次 · 响应 {report.usage.responses} 次 · 输入 {report.usage.input ?? "未知"} Token · 输出 {report.usage.output ?? "未知"} Token
          · 推理 {report.usage.reasoning ?? "未知"} Token · {report.usage.seconds} 秒 · 实际费用 {report.usage.cost ?? "未知"}
          <br />{report.usage.models.join(" · ")}
        </p>}
        {report?.usage?.fallbacks?.map(({ from, to, reason }) => <p className="sr-meta" key={JSON.stringify([from, to, reason])}>
          免费候补 {modelLabel(from)} → {modelLabel(to)}（{reason}）
        </p>)}
      </>}
      {tab === "买卖点研判" && <>
        <p className="sr-meta">买入先看上限和风险线。持有时，到目标或触及风险线后按最新价格重新评价。</p>
        <a className="sr-button sr-intraday-link" href="#stock-discipline" onClick={()=>setDisciplineOpen(true)}>查看买卖纪律宝典</a>
        {valuePeriod === "intraday"
          ? <a className="sr-button sr-intraday-link" href="#stock-intraday">查看分时图与盘中买卖点</a>
          : <PriceCards cards={cards} />}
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
  </main>
}

createRoot(document.getElementById("root")!).render(<App />)
