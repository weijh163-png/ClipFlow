import { createRoot } from "react-dom/client"
import { useEffect, useMemo, useState } from "react"
import { invoke } from "@tauri-apps/api/core"
import { IntradayChart, KlineChart } from "./stock-kline"
import "./stock-v2.css"

type Signal = {
  id: string; code: string; kind: string; state: string; signal_date: string; confirm_date: string
  price: number; reason: string; algo_version: string; data_version: string; variant: string
  factors: string[]; stop: number | null
}
type Trade = {
  code: string; variant: string; status: string; signal_date: string; entry_date?: string | null
  entry_price?: number | null; exit_date?: string | null; exit_price?: number | null
  shares: number; fees: number; net_return?: number | null; mae?: number | null; mfe?: number | null
  holding_days?: number | null; exit_reason: string; delayed_days: number
  unfilled_reason?: string | null; touched_minus8_20d?: boolean | null; buy_reason: string
}
type BarRow = { time: string; open: number; high: number; low: number; close: number; volume: number }
type ValMetric = { percentile: number | null; samples: number; complete: boolean; median: number | null }
type ValWindow = { pe: ValMetric; pb: ValMetric } | null
type Valuation = {
  available: boolean; note?: string; source?: string; session?: string; builtAt?: string
  asOf?: string; stale?: boolean; pe?: number | null; pb?: number | null; ps?: number | null
  price?: number | null; peNegative?: boolean; rows?: number; from?: string
  primary?: { percentile: number | null; years: number | null; metric: string; note: string }
  windows?: { "3": ValWindow; "5": ValWindow; "10": ValWindow }
}
type NoticesInfo = {
  available: boolean; note?: string; source?: string; builtAt?: string; windowFrom?: string; windowTo?: string
  total?: number; scanned?: number; complete?: boolean; fetchedAt?: string
  counts?: { major: number; watch: number }
  major?: { date: string; title: string; art: string; link: string }[]
  watch?: { date: string; title: string; art: string; link: string }[]
  categories?: Record<string, string>
}
type Analysis = {
  code: string; name: string; variant: string; production: string; algoVersion: string; dataVersion: string
  bars: BarRow[]; from: string | null; through: string | null; lastClose: number | null
  drawdown120: number | null; drawdown250: number | null
  pricePercentile: { below: number; equal?: number; samples: number; percentile?: number | null; price?: number; from?: string | null; through: string | null; basis?: string; coverageNote?: string }
  coverage?: { from?: string | null; through?: string | null; bars?: number; source?: string; fullListing?: boolean; note?: string } | null
  finalState: string; signals: Signal[]; trades: Trade[]; dataNotes: string[]; valuation: Valuation; notices: NoticesInfo
  odds?: { available: boolean; net: number | null; date?: string; priceBasis?: string; target?: number; downside?: number; stop?: number; price?: number; ceilingFor1_2?: number; refPrices?: Record<string, number>; distancePctToRef?: Record<string, number>; note?: string; formula?: string }
  quoteMetrics?: QuoteMetrics | null
  deepResearch?: DeepResearch | null; formalBuy?: FormalBuy; industry?: string | null
  valuationPolicy?: { metric: string; label: string; category: string; reason: string }
  signalOdds?: { id: string; confirmDate: string; signalPrice: number; netAtSignal: number | null; ceilingFor1_2?: number; reaches1_2?: boolean; note: string }[]
}
type QuoteMetrics = {
  date?: string; price?: number; open?: number; high?: number; low?: number
  prevClose?: number | null; change?: number | null; changePct?: number | null
  volumeLots?: number; amountApproxYuan?: number | null
  turnoverPct?: number | null; volumeRatio?: number | null
  totalMarketCapWan?: number | null; floatMarketCapWan?: number | null
  snapshotPe?: number | null; snapshotPb?: number | null
  priceBasis?: string; barSource?: string; snapshotBuiltAt?: string; snapshotSource?: string
  amountNote?: string; marketDataNote?: string
  turnoverNote?: string; volumeRatioNote?: string
}
type FormalBuy = {
  hasSignal: boolean; active: boolean; kind: string; confirmed: string; ageBars: number
  stop: number | null; ceiling: number | null; target: number | null; net: number | null; close: number | null
  status: string; reason: string
}
type DeepResearch = {
  code: string; markdown: string; model?: string; provider?: string; generatedAt?: string
  docCount?: number; noticeComplete?: boolean; noticeCounts?: { major: number; watch: number }
  attachmentCount?: number; attachmentParsedChars?: number; attachmentBoundary?: string
  documents?: { date: string; title: string; level: string; art: string; link: string; chars: number; attachments?: { seq?: number; type?: string; sizeKb?: number; url: string; pdfStatus?: string; pdfChars?: number; pdfPages?: number }[] }[]
  note?: string
}
type SelectRow = {
  code: string; name: string; price: number | null; industry: string | null; industryKnown: boolean
  drawdown120: number | null; drawdown250: number | null; pricePercentile: number | null
  valuationBasis: string; valuationBasisLabel: string; valuationBasisCategory: string; valuationBasisReason: string
  valuationPercentile: number | null; valuationWindowYears: number | null; valuationMetric: string
  valuationSecondaryMetric: string; valuationSecondaryPercentile: number | null; pe: number | null; pb: number | null
  peNegative: boolean; qualityCheckRequired: boolean; valuationNote: string; pePercentile: number | null; pbPercentile: number | null
  odds: number; oddsRank: number | null; oddsPercentile: number | null; oddsTier: string
  formalSignal: FormalBuy; formalStatus: string
  riskFlags: string[]; watchFlags?: string[]; noticeState: string; riskStatus: string; riskPassed: boolean
  noticeComplete?: boolean; noticeTotal?: number | null; noticeWindowFrom?: string | null
  researchState?: string; v4Trades: number; v4MeanNet: number | null; v4WinRate: number | null; v4Touch8: number | null
  bars: number; from: string; through: string; policyTag: string; policyNote: string; sortScore: number; area: string
}
type BuyFunnel = {
  pool: number; withFormalSignal: number; withActiveSignal: number; withRiskChecked: number; withQualityOk: number; final: number; note: string
}
type AreaResult = { label: string; description: string; count: number; rows: SelectRow[]; funnel?: BuyFunnel }
type SelectResult = {
  generatedAt: string; cascade: Record<string, number>; totalCandidates: number; rows: SelectRow[]
  odds: { session: string; marketSession: string; fresh: boolean; complete: boolean; comparable: number; missing: number; note: string }
  valuation: { builtAt: string; source: string; session: string; covered: number; missing: number; note: string }
  industry: { builtAt: string; source: string; covered: number; note: string }
  notices: { windowFrom: string; windowTo: string; builtAt: string; source: string; covered: number; declared: number; mode: string; note: string }
  relaxHints: {
    dropDrawdown: number; dropRisk: number; dropOdds: number; dropValuation: number
    oddsSteps: { minOdds: number; count: number }[]
    valuationSteps: { maxValuation: number; count: number }[]
    oddsFresh: boolean; oddsSession: string; marketSession: string
  }
  buyFunnel: BuyFunnel
  filters: { minDrawdown: number; minOdds: number; excludeRisk: boolean; maxValuation: number }
  areas: { watch: AreaResult; buy: AreaResult }
  dataGaps: string[]
}
type Metrics = {
  settled: number; unfilled: number; pending: number; win_rate: number | null; mean_net: number | null
  median_net: number | null; avg_win: number | null; avg_loss: number | null; payoff: number | null
  avg_mae: number | null; mean_over_mae: number | null; touch_minus8_20d: number | null
  avg_holding_days: number | null; signal_frequency: number | null; unfilled_rate: number | null
  delayed_rate: number | null; profit_giveback: number | null; worst: number | null; best: number | null
}
type VariantReport = {
  label: string; description: string; overall: Metrics; segments: Record<string, Metrics>
  regimes: Record<string, Metrics>; portfolio: Record<string, { capital: number; trades_taken: number; trades_skipped: number; final_equity: number; total_return: number; max_drawdown: number }>
  sample_trades: Trade[]; worst_trades: Trade[]
}
type ValidationReport = {
  algoVersion: string; dataVersion: string; generatedAt: string; stocks: number; bars: number; tradingDays: number
  dataSpan: { from: string; to: string }
  split: { devEnd: string; validationEnd: string; devDays: number; validationDays: number; oosDays: number }
  dataQuality: { warnings: string[]; zero_volume_bars: number; flat_bars: number; extreme_moves: number; stale_stocks: number; stocks_under_120_bars: number; st_named_stocks: number; delisted_covered: boolean }
  variants: Record<string, VariantReport>
  acceptance: { candidate: string; baseline: string; segment: string; no_lookahead_verified: boolean; passed: boolean; production_algorithm: string; note: string; gates: { name: string; passed: boolean; detail: string }[] }
  conclusions: string[]
  tradeFiles: Record<string, string>
}
type SavedReport = { found: boolean; note?: string; observed?: string; run?: { mode?: string; deep?: boolean; period?: string }; markdown?: string; sections?: Record<string, string> }

const pct = (value: number | null | undefined, digits = 1) => value == null ? "—" : `${(value * 100).toFixed(digits)}%`
const price = (value: number | null | undefined) => value == null ? "—" : value.toFixed(2)
const kindLabel = (kind: string) => kind === "observe" ? "观察" : kind === "buy" ? "买入" : kind === "sell" ? "卖出" : kind
const kindColor = (kind: string) => kind === "buy" ? "#c0392b" : kind === "sell" ? "#1e8449" : "#d99a00"
const stateColor = (state: string) => state === "模拟持仓" || state === "买入待执行" ? "#c0392b" : state === "卖出待执行" || state === "冷却" ? "#1e8449" : state === "观察中" ? "#b98200" : "#5b6b7c"
const netClass = (value: number | null | undefined) => value == null ? "" : value > 0 ? "v2-red" : value < 0 ? "v2-green" : ""

const tabs = [
  { key: "select", label: "智能选股" },
  { key: "research", label: "个股研判" },
  { key: "watch", label: "价格观察" },
  { key: "validation", label: "历史验证" },
] as const

type WatchItem = {
  code: string; name: string; threshold: number; addedAt: string
  price?: number | null; net?: number | null; ref?: number | null; risk?: string; notified?: number | null
}
const WATCH_KEY = "v2-price-watchlist-v1"
const loadWatch = (): WatchItem[] => { try { return JSON.parse(localStorage.getItem(WATCH_KEY) || "[]") } catch { return [] } }
const saveWatch = (items: WatchItem[]) => localStorage.setItem(WATCH_KEY, JSON.stringify(items))
type TabKey = typeof tabs[number]["key"]

function SelectTab({ onOpen }: { onOpen: (code: string) => void }) {
  const [minDrawdown, setMinDrawdown] = useState(30)
  const [minOdds, setMinOdds] = useState(1.2)
  const [maxValuation, setMaxValuation] = useState(30)
  const [allowMissingVal, setAllowMissingVal] = useState(false)
  const [excludeRisk, setExcludeRisk] = useState(true)
  const [signalFilter, setSignalFilter] = useState("all")
  const [area, setArea] = useState<"watch" | "buy">("watch")
  const [data, setData] = useState<SelectResult>()
  const [busy, setBusy] = useState(false)
  const [checking, setChecking] = useState("")
  const [error, setError] = useState("")
  type Filters = { minDrawdown: number; minOdds: number; maxValuation: number; allowMissingVal: boolean; excludeRisk: boolean }
  const load = async (patch?: Partial<Filters>) => {
    const next: Filters = { minDrawdown, minOdds, maxValuation, allowMissingVal, excludeRisk, ...patch }
    if (patch) {
      if (patch.minDrawdown !== undefined) setMinDrawdown(patch.minDrawdown)
      if (patch.minOdds !== undefined) setMinOdds(patch.minOdds)
      if (patch.maxValuation !== undefined) setMaxValuation(patch.maxValuation)
      if (patch.allowMissingVal !== undefined) setAllowMissingVal(patch.allowMissingVal)
      if (patch.excludeRisk !== undefined) setExcludeRisk(patch.excludeRisk)
    }
    setBusy(true); setError("")
    try {
      const result = await invoke<SelectResult>("stock_v2_select", {
        options: {
          minDrawdown: next.minDrawdown / 100, minOdds: next.minOdds,
          maxValuation: next.allowMissingVal ? -1 : next.maxValuation / 100,
          excludeRisk: next.excludeRisk, limit: 300,
        },
      })
      setData(result)
    } catch (reason) { setError(String(reason)) } finally { setBusy(false) }
  }
  useEffect(() => { void load() }, [])
  const checkNotices = async () => {
    if (!data) return
    const pending = data.areas.watch.rows.filter(row => !row.noticeComplete).map(row => row.code).slice(0, 40)
    if (!pending.length) return
    setChecking(`正在核查前 ${pending.length} 只候选的公告（近 180 天）…`)
    setError("")
    try {
      const result = await invoke<{ checked: string[]; failed: { code?: string; error: string }[]; covered: number }>("stock_v2_check_notices", { codes: pending })
      setChecking(`公告核查完成：成功 ${result.checked.length} 只${result.failed.length ? `，失败 ${result.failed.length} 只` : ""}`)
      await load()
    } catch (reason) { setChecking(""); setError(String(reason)) }
  }
  const current = data ? (area === "watch" ? data.areas.watch : data.areas.buy) : undefined
  const allRows = current?.rows ?? []
  const rows = allRows.filter(row => signalFilter === "all" ? true : signalFilter === "active" ? row.formalSignal.active : signalFilter === "none" ? !row.formalSignal.active : false)
  return <section className="v2-section">
    <div className="v2-card v2-filters">
      <label>阶段回撤 ≥ <input type="number" min={0} max={90} value={minDrawdown} onChange={event => setMinDrawdown(Number(event.target.value))} />%</label>
      <label>值博率 ≥ <input type="number" min={0} max={5} step={0.1} value={minOdds} onChange={event => setMinOdds(Number(event.target.value))} /></label>
      <label>历史估值分位 ≤ <input type="number" min={0} max={100} step={5} disabled={allowMissingVal} value={maxValuation} onChange={event => setMaxValuation(Number(event.target.value))} />%</label>
      <label>信号状态
        <select value={signalFilter} onChange={event => setSignalFilter(event.target.value)}>
          <option value="all">全部</option>
          <option value="active">有有效旧算法 B 点（研究）</option>
          <option value="none">无有效旧算法 B 点</option>
          <option value="original" disabled>原始 B/S/观察信号（原始算法受限，暂不可用）</option>
        </select>
      </label>
      <button className="v2-primary" disabled={busy} onClick={() => void load()}>{busy ? "筛选中…" : "重新选股"}</button>
      <button className="v2-button" disabled={busy} onClick={() => { setMinDrawdown(30); setMinOdds(1.2); setMaxValuation(30); setAllowMissingVal(false); setExcludeRisk(true); setSignalFilter("all"); void load({ minDrawdown: 30, minOdds: 1.2, maxValuation: 30, allowMissingVal: false, excludeRisk: true }) }}>恢复默认</button>
      <details className="v2-expert"><summary>更多选项（估值缺失、风险排除）</summary>
        <label><input type="checkbox" checked={allowMissingVal} onChange={event => setAllowMissingVal(event.target.checked)} /> 估值资料不足也可入选</label>
        <label><input type="checkbox" checked={excludeRisk} onChange={event => setExcludeRisk(event.target.checked)} /> 排除 ST / 退市 / 面值 / 已确认重大风险</label>
      </details>
      <button className="v2-button" disabled={busy || !!checking || !data?.areas.watch.rows.some(row => !row.noticeComplete)} onClick={() => void checkNotices()}>核查候选公告风险</button>
    </div>
    <p className="v2-note">
      两个区域：<b>潜力观察</b>（阶段超跌 + 行业口径低估值 + 当前值博率达标 + 未发现已确认重大风险，不要求买点）与
      <b>买入机会</b>（在潜力观察之上，要求旧算法正式买点有效未失效 + 当前价不高于旧算法买入上限 + 值博率达标 + 个股公告核查完整且无重大风险，允许为 0 只）。
      值博率门槛只作用于<b>当前值博率</b>，不是信号确认时值博率；不改公式、不降 1.2 门槛、不自动放宽。
      新算法 V4 仅后台验证，不进入这两个区域；十五五只作信息列。
      <b>所有观察/买入/卖出均为量化研究信号，不是收益保证；当前新旧算法均未通过可靠性验收，买入机会不代表可靠盈利建议。</b>
    </p>
    {error && <p className="v2-error">{error}</p>}
    {checking && <p className="v2-note">{checking}</p>}
    {data && <>
      {!data.odds.fresh && <div className="v2-card v2-empty"><h3>值博率快照与最新行情日期不一致</h3><p>{data.odds.note}（快照 {data.odds.session || "—"}，行情 {data.odds.marketSession || "—"}）</p></div>}
      <div className="v2-card v2-summary">
        <span>全市场 <b>{data.cascade.total}</b></span>
        <span>回撤通过 <b>{data.cascade.passDrawdown}</b></span>
        <span>估值通过 <b>{data.cascade.passValuation}</b>（缺 <b>{data.cascade.valuationMissing}</b>）</span>
        <span>值博率通过 <b>{data.cascade.passOdds}</b>（缺 <b>{data.cascade.oddsMissing}</b>）</span>
        <span>无重大风险 <b>{data.cascade.passRisk}</b></span>
        <span>观察候选 <b>{data.areas.watch.count}</b></span>
        <span>买点候选 <b>{data.areas.buy.count}</b></span>
        <span className="v2-muted">值博率快照 {data.odds.session || "—"} · 可比 {data.odds.comparable} 只 · 估值 {data.valuation.covered} 只 / 行业 {data.industry.covered} 只 / 已核查公告个股 {data.notices.covered} 只 · {data.generatedAt}</span>
      </div>
      <div className="v2-card v2-subtabs">
        <button className={`v2-subtab ${area === "watch" ? "v2-subtab-active" : ""}`} onClick={() => setArea("watch")}>潜力观察 <b>{data.areas.watch.count}</b></button>
        <button className={`v2-subtab ${area === "buy" ? "v2-subtab-active" : ""}`} onClick={() => setArea("buy")}>买入机会 <b>{data.areas.buy.count}</b></button>
        <span className="v2-muted">{current?.description}</span>
      </div>
      {area === "watch" && !rows.length && <div className="v2-card v2-empty">
        <h3>按当前条件，潜力观察区没有股票</h3>
        <p>条件：120 日回撤 ≥ {minDrawdown}%、值博率 ≥ {minOdds}、{allowMissingVal ? "估值分位不限" : `历史估值主口径分位 ≤ ${maxValuation}%`}{excludeRisk ? "、且未发现已确认重大风险" : ""}。</p>
        <div className="v2-actions">
          {!allowMissingVal && data.relaxHints.valuationSteps.filter(step => step.count > 0 && step.maxValuation * 100 > maxValuation).map(step => <button key={step.maxValuation} disabled={busy} onClick={() => void load({ maxValuation: Math.round(step.maxValuation * 100) })}>把估值分位上限放到 {Math.round(step.maxValuation * 100)}% → {step.count} 只</button>)}
          {!allowMissingVal && data.relaxHints.dropValuation > 0 && <button disabled={busy} onClick={() => void load({ allowMissingVal: true })}>不限估值分位（含资料不足）→ {data.relaxHints.dropValuation} 只</button>}
          {data.relaxHints.oddsSteps.filter(step => step.count > 0 && step.minOdds < minOdds).map(step => <button key={step.minOdds} disabled={busy} onClick={() => void load({ minOdds: step.minOdds })}>把值博率降到 {step.minOdds.toFixed(1)} → {step.count} 只</button>)}
          {minOdds > 0 && data.relaxHints.dropOdds > 0 && <button disabled={busy} onClick={() => void load({ minOdds: 0 })}>不限值博率 → {data.relaxHints.dropOdds} 只</button>}
          {minDrawdown > 0 && data.relaxHints.dropDrawdown > 0 && <button disabled={busy} onClick={() => void load({ minDrawdown: 0 })}>不限回撤 → {data.relaxHints.dropDrawdown} 只</button>}
        </div>
        <p className="v2-muted">系统不会自动放宽门槛；点按钮后新门槛会同步到上方输入框。</p>
      </div>}
      {area === "watch" && rows.length > 0 && <div className="v2-card">
        <p className="v2-note">按「历史验证表现分位 + 值博率分位」排序。风险核查状态按个股判断：只有已取得该股完整近 180 天公告目录且无重大风险，才显示「已完成必要核查，暂未发现重大风险」；其余显示「资料不足，尚不能排除风险」，不会当作无风险。点击任意行进入个股研判。</p>
        <div className="v2-table-wrap">
          <table className="v2-table">
            <thead><tr>
              <th>代码 / 名称</th><th>行业</th><th>价格</th><th>120日回撤</th><th>估值分位（主口径）</th><th>辅助分位</th><th>值博率 / 全市场分位</th><th>旧算法正式买点</th><th>风险核查状态</th><th>十五五（仅信息）</th>
            </tr></thead>
            <tbody>
              {rows.map(row => <tr key={row.code} className="v2-click-row" onClick={() => onOpen(row.code)}>
                <td><b>{row.code}</b> {row.name}</td>
                <td>{row.industry ?? <span className="v2-muted">行业未知</span>}</td>
                <td>{price(row.price)}</td>
                <td>{pct(row.drawdown120)}</td>
                <td>
                  {row.valuationPercentile != null
                    ? <><b>{pct(row.valuationPercentile, 0)}</b><div className="v2-muted">{row.valuationWindowYears}年 {row.valuationMetric} · {row.valuationBasisLabel}</div></>
                    : <span className="v2-muted" title={row.valuationNote}>资料不足{row.peNegative ? "（PE 为负）" : ""}</span>}
                </td>
                <td className="v2-muted">{row.valuationSecondaryMetric} {pct(row.valuationSecondaryPercentile, 0)}<div>PE {row.pe == null ? "—" : row.pe.toFixed(1)} / PB {row.pb == null ? "—" : row.pb.toFixed(2)}</div></td>
                <td>{row.odds.toFixed(2)} <span className={`v2-badge ${row.oddsTier === "special" ? "v2-badge-special" : row.oddsTier === "key" ? "v2-badge-key" : "v2-badge-normal"}`}>{row.oddsTier === "special" ? "★★ ≥2" : row.oddsTier === "key" ? "★ ≥1.5" : "—"}</span><div className="v2-muted">分位 {pct(row.oddsPercentile, 0)}</div></td>
                <td><span className={row.formalSignal.active ? "v2-red" : "v2-muted"}>{row.formalStatus}</span>{row.formalSignal.hasSignal && row.formalSignal.ceiling != null && <div className="v2-muted">旧算法上限 {price(row.formalSignal.ceiling)} / 失效价 {price(row.formalSignal.stop)}</div>}</td>
                <td><span className={row.riskPassed ? "v2-green" : "v2-muted"}>{row.riskStatus}</span><div className="v2-muted">{row.noticeState}</div>{(row.riskFlags.length > 0 || (row.watchFlags?.length ?? 0) > 0) && <div className="v2-muted">{[...row.riskFlags, ...(row.watchFlags ?? [])].join("；")}</div>}</td>
                <td className="v2-muted">{row.policyTag}</td>
              </tr>)}
            </tbody>
          </table>
        </div>
      </div>}
      {area === "buy" && <div className="v2-card">
        <p className="v2-note">{data.areas.buy.funnel?.note}</p>
        <div className="v2-card v2-summary v2-funnel">
          <span>观察候选 <b>{data.areas.buy.funnel?.pool}</b></span>
          <span>有旧算法买入信号历史 <b>{data.areas.buy.funnel?.withFormalSignal}</b></span>
          <span>当前仍有效且未失效 <b>{data.areas.buy.funnel?.withActiveSignal}</b></span>
          <span>公告核查完整且无重大风险 <b>{data.areas.buy.funnel?.withRiskChecked}</b></span>
          <span>无负PE资产质量待核查项 <b>{data.areas.buy.funnel?.withQualityOk}</b></span>
          <span>最终买入机会 <b>{data.areas.buy.funnel?.final}</b></span>
        </div>
        {!rows.length && <p className="v2-note">
          买入机会当前为 0 只属于正常结果，系统不会自动降低 1.2 门槛或跳过风险核查。主要卡点通常是：旧算法当前没有有效买点（已有买点多数已跌破失效价或超过 20 个交易日），或该股公告核查尚未完成（「买入机会」要求已完成必要核查）。
          可点击上方「核查候选公告风险」补充候选股公告；核查完成后仍为 0 就保持 0，不凑数。
          <b>该区域使用尚未通过有效性验收的旧算法买点，仅作量化研究展示，不构成可靠买入建议。</b>
        </p>}
        {rows.length > 0 && <div className="v2-table-wrap">
          <table className="v2-table">
            <thead><tr>
              <th>代码 / 名称</th><th>行业</th><th>价格 / 买入上限</th><th>值博率 / 分位</th><th>旧算法正式买点</th><th>估值分位（主口径）</th><th>风险核查</th><th>十五五（仅信息）</th>
            </tr></thead>
            <tbody>
              {rows.map(row => <tr key={row.code} className="v2-click-row" onClick={() => onOpen(row.code)}>
                <td><b>{row.code}</b> {row.name}</td>
                <td>{row.industry ?? "行业未知"}</td>
                <td>{price(row.price)} / <span className="v2-red">{price(row.formalSignal.ceiling)}</span><div className="v2-muted">失效价 {price(row.formalSignal.stop)}</div></td>
                <td>{row.odds.toFixed(2)} <span className="v2-muted">（分位 {pct(row.oddsPercentile, 0)}）</span></td>
                <td><span className="v2-red">{row.formalStatus}</span><div className="v2-muted">{row.formalSignal.reason}</div></td>
                <td>{pct(row.valuationPercentile, 0)} <span className="v2-muted">{row.valuationMetric} · {row.valuationBasisLabel}</span></td>
                <td><span className="v2-green">{row.riskStatus}</span><div className="v2-muted">{row.noticeState}</div></td>
                <td className="v2-muted">{row.policyTag}</td>
              </tr>)}
            </tbody>
          </table>
        </div>}
      </div>}
    </>}
  </section>
}

function SignalDetail({ signal, trades, signalOdds }: { signal: Signal; trades: Trade[]; signalOdds?: Analysis["signalOdds"] }) {
  const related = trades.find(trade => trade.variant === signal.variant && trade.signal_date === signal.confirm_date)
  return <div className="v2-card v2-signal-detail">
    <h3><span style={{ color: kindColor(signal.kind) }}>{kindLabel(signal.kind)}</span> · {signal.confirm_date} · 收盘价 {signal.price.toFixed(2)}</h3>
    <p>{signal.reason}</p>
    <p className="v2-muted">结构锚定日 {signal.signal_date} · 状态 {signal.state} · 算法 {signal.algo_version} · 数据 {signal.data_version}</p>
    {signal.factors.length > 0 && <p className="v2-muted">依据：{signal.factors.map(factor => ({
      czsc_bottom: "CZSC 底部结构", weekly_trend: "已完成周线趋势", macd_momentum: "MACD 动能", volume_obv: "量价 / OBV",
      market_breadth: "市场环境宽度", relative_strength: "相对强弱", chandelier: "Chandelier Exit", structure_exit: "CZSC 结构退出", reobserve: "重新观察",
    } as Record<string, string>)[factor] ?? factor).join("、")}</p>}
    {signal.kind === "buy" && (() => {
      const item = signalOdds?.find(entry => entry.confirmDate === signal.confirm_date)
      return item ? <p className="v2-muted">信号确认日值博率（同一公式在确认日重算，不是当前值博率）：{item.netAtSignal == null ? item.note : `${item.netAtSignal.toFixed(3)}（1.2 倍买入上限价 ${item.ceilingFor1_2?.toFixed(2) ?? "—"}，${item.reaches1_2 ? "达到" : "未达到"} 1.2）`}</p> : null
    })()}
    {related && <p className="v2-muted">对应模拟交易：{related.status === "settled" ? `${related.entry_date ?? "—"} 买入 ${price(related.entry_price)} → ${related.exit_date ?? "—"} 卖出 ${price(related.exit_price)}，净收益 ${pct(related.net_return, 2)}（${related.exit_reason}）` : related.status === "unfilled" ? `未成交：${related.unfilled_reason ?? "—"}` : `持仓中 / 待执行：${related.exit_reason}`}</p>}
  </div>
}

function ResearchTab({ initialCode }: { initialCode?: string }) {
  const [code, setCode] = useState(initialCode ?? "")
  const [analysis, setAnalysis] = useState<Analysis>()
  const [selected, setSelected] = useState<Signal>()
  const [popup, setPopup] = useState<Signal>()
  const [odds, setOdds] = useState<{ net: number; rank: number | null; price: number }>()
  const [saved, setSaved] = useState<SavedReport>()
  const [busy, setBusy] = useState(false)
  const [noticeBusy, setNoticeBusy] = useState(false)
  const [researchBusy, setResearchBusy] = useState(false)
  const [intraday, setIntraday] = useState<Parameters<typeof IntradayChart>[0]["data"]>()
  const [intradayBusy, setIntradayBusy] = useState(false)
  const [historyBusy, setHistoryBusy] = useState(false)
  const [fieldNote, setFieldNote] = useState("")
  const [error, setError] = useState("")
  const [intradayDay, setIntradayDay] = useState<string>()
  const [dayNotice, setDayNotice] = useState("")
  const search = async (value?: string) => {
    const target = (value ?? code).trim()
    if (!/^\d{6}$/.test(target)) { setError("请输入 6 位 A 股代码"); return }
    setBusy(true); setError(""); setSaved(undefined); setOdds(undefined); setSelected(undefined); setPopup(undefined)
    setIntraday(undefined)
    try {
      const result = await invoke<Analysis>("stock_v2_analysis", { code: target, variant: "V4" })
      setAnalysis(result); setCode(target)
      const last = result.signals.slice().reverse().find(signal => signal.kind !== "observe") ?? result.signals.at(-1)
      setSelected(last)
      void invoke<{ rows: Record<string, { net: number; rank: number | null; price: number }> }>("stock_odds_reference", { codes: [target], prepare: false, asOf: null })
        .then(response => { const row = response.rows?.[target]; if (row) setOdds(row) }).catch(() => undefined)
    } catch (reason) { setError(String(reason)) } finally { setBusy(false) }
  }
  useEffect(() => { if (initialCode) void search(initialCode) }, [initialCode])
  const loadIntraday = async (target?: string) => {
    if (!target) return
    setIntradayBusy(true)
    try { setIntraday(await invoke("stock_v2_intraday", { code: target, force: true })) }
    catch (reason) { setIntraday({ available: false, note: String(reason) }) }
    finally { setIntradayBusy(false) }
  }
  // 分时独立异步加载，不阻塞下方 K 线（K线直接用研判返回的日线数据渲染）。
  useEffect(() => { if (analysis && !intraday && !intradayBusy) void loadIntraday(analysis.code) }, [analysis, intraday, intradayBusy])
  const addToWatch = () => {
    if (!analysis || !localOdds?.available) { setFieldNote("当前无法计算值博率，暂不能加入价格观察名单"); return }
    const items = loadWatch().filter(item => item.code !== analysis.code)
    const threshold = 1.2
    items.unshift({ code: analysis.code, name: analysis.name, threshold, addedAt: new Date().toLocaleString(), price: analysis.lastClose, net: localOdds.net, ref: localOdds.refPrices?.["1.2"] ?? null, notified: null })
    saveWatch(items); setFieldNote(`已加入价格观察名单（门槛 ${threshold} 倍，参考价 ${localOdds.refPrices?.["1.2"]?.toFixed(2) ?? "—"}）`)
  }
  const refreshHistory = async () => {
    if (!analysis) return
    setHistoryBusy(true)
    try {
      const result = await invoke<{ added: number; rows: number; basisConsistent: boolean; note: string }>("stock_v2_refresh_history", { code: analysis.code, forceFull: false })
      setFieldNote(`行情增量更新：新增 ${result.added} 根，当前 ${result.rows} 根${result.basisConsistent ? "" : `；${result.note}`}`)
      await search(analysis.code)
    } catch (reason) { setError(String(reason)) } finally { setHistoryBusy(false) }
  }
  const loadReport = async () => {
    if (!analysis) return
    try { setSaved(await invoke<SavedReport>("stock_v2_report", { code: analysis.code })) } catch (reason) { setError(String(reason)) }
  }
  const checkThisStock = async () => {
    if (!analysis) return
    setNoticeBusy(true); setFieldNote(""); setError("")
    try {
      const result = await invoke<{ checked: string[]; failed: { code?: string; error: string }[] }>("stock_v2_check_notices", { codes: [analysis.code] })
      setFieldNote(result.checked.length ? `公告核查完成（近 180 天，${analysis.code}）` : `公告核查失败：${result.failed[0]?.error ?? "未知原因"}`)
      if (result.checked.length) await search(analysis.code)
    } catch (reason) { setError(String(reason)) } finally { setNoticeBusy(false) }
  }
  const runDeepResearch = async () => {
    if (!analysis) return
    setResearchBusy(true); setFieldNote(""); setError("")
    try {
      const result = await invoke<{ record: DeepResearch; documents: unknown[] }>("stock_v2_deep_research", { code: analysis.code })
      setFieldNote(`AI 深度研判已生成（读取 ${result.record.docCount ?? 0} 条重要公告正文，模型 ${result.record.model ?? "—"}）`)
      await search(analysis.code)
    } catch (reason) { setError(String(reason)) } finally { setResearchBusy(false) }
  }
  const signalsOnChart = useMemo(() => (analysis?.signals ?? []).filter(signal => signal.confirm_date >= (analysis?.bars[0]?.time ?? "")), [analysis])
  const latest = analysis?.signals.at(-1)
  const localOdds = analysis?.odds
  // 价格口径统一：当前值博率一律用与 K 线同一份前复权日线在本地算出的值；
  // 全市场快照只用于排名/分位对照，不用它覆盖当前值博率，避免不同日期的价格混用。
  const shownOdds = localOdds?.net ?? null
  const snapshotPriceGap = odds && analysis?.lastClose != null
    ? Math.abs(odds.price - analysis.lastClose) > 0.005 : false
  const qm = analysis?.quoteMetrics ?? null
  const concise = (() => {
    if (!analysis) return ""
    const net = shownOdds
    const ref = localOdds?.available ? localOdds.refPrices?.["1.2"] : undefined
    const riskKnown = analysis.notices?.available && analysis.notices?.complete
    const riskMajor = (analysis.notices?.counts?.major ?? 0) > 0
    if (net == null) return "当前行情或结构参数不足以计算值博率，无法判断价格是否值得关注；可先等待或检查行情是否最新。"
    if (riskMajor) return "已发现已确认重大风险，暂不纳入买入考虑；先核实公告影响，宁可错过不可买错。"
    if (net < 1.2) return `当前值博率 ${net.toFixed(2)} 倍，低于 1.2 默认关注门槛，价格还不够便宜；耐心等待回落至参考关注价${ref ? ` ${ref.toFixed(2)} 元附近` : "（暂无有效参考价）"}，不是追涨时点。`
    const riskLine = riskKnown ? "重大风险已完成必要核查暂未发现" : "重大风险资料尚不完整，仍不能排除风险"
    return `当前值博率 ${net.toFixed(2)} 倍，达到基础价格关注门槛，价格开始具有吸引力；${riskLine}。${analysis.formalBuy?.active ? "旧算法出现有效买点（研究信号，未通过可靠性验收），仅作时机参考。" : "尚无可确认的原始有效买点，先观察企稳，不急于买入。"}`
  })()
  const changePct = analysis && analysis.bars.length > 1
    ? (analysis.bars[analysis.bars.length - 1].close / analysis.bars[analysis.bars.length - 2].close - 1) * 100
    : null
  // 顶部当前价优先用分时接口的实际最新行情（不复权盘中价）；日K收盘与盘中价分别展示，不把昨收当实时价。
  const livePrice = intraday?.available && intraday.lastPrice != null ? intraday.lastPrice : null
  const intradayPrev = intraday?.prevClose ?? null
  const intradayChangePct = livePrice != null && intradayPrev != null && intradayPrev > 0 ? (livePrice / intradayPrev - 1) * 100 : null
  const topPrice = livePrice ?? qm?.price ?? analysis?.lastClose ?? null
  const topChangePct = livePrice != null ? intradayChangePct : (qm?.changePct ?? changePct)
  const topPriceNote = livePrice != null
    ? `最新盘中价（不复权，${intraday?.date ?? "—"} ${intraday?.updatedAt || ""}）`
    : `前复权日线收盘（${qm?.date ?? analysis?.through ?? "—"}）`
  const corePe = analysis?.valuation?.available && analysis.valuation.pe != null
    ? `${analysis.valuation.pe.toFixed(2)}${analysis.valuation.peNegative ? "（负）" : ""}`
    : qm?.snapshotPe != null ? `${qm.snapshotPe.toFixed(2)}（快照）` : "—"
  const corePb = analysis?.valuation?.available && analysis.valuation.pb != null
    ? analysis.valuation.pb.toFixed(2) : qm?.snapshotPb != null ? `${qm.snapshotPb.toFixed(2)}（快照）` : "—"
  const positionPct = analysis?.pricePercentile.percentile ?? (analysis?.pricePercentile.samples ? analysis!.pricePercentile.below / analysis!.pricePercentile.samples : null)
  const topPctLabel = topChangePct == null ? "" : `${topChangePct >= 0 ? "+" : ""}${topChangePct.toFixed(2)}%`
  const dailyChangeLabel = qm?.change == null ? "—" : `${qm.change >= 0 ? "+" : ""}${qm.change.toFixed(2)} 元`
  const dailyPctLabel = (qm?.changePct ?? changePct) == null ? "—" : `${(qm?.changePct ?? changePct)! >= 0 ? "+" : ""}${(qm?.changePct ?? changePct)!.toFixed(2)}%`
  const intradayPctLabel = intradayChangePct == null ? "—" : `${intradayChangePct >= 0 ? "+" : ""}${intradayChangePct.toFixed(2)}%`
  // 点击日K查看对应日期分时：V1.0 交互恢复，数据不足时如实说明，不编造历史分钟线。
  const chooseBar = (date: string) => {
    setIntradayDay(date)
    setDayNotice(date === intraday?.date ? "" : `${date}：本地暂无该日分钟行情缓存，腾讯分时接口只提供最新交易日；下方分时图仍为 ${intraday?.date ?? "—"}，不编造历史分钟数据`)
  }
  return <section className="v2-section">
    <form className="v2-card v2-filters" onSubmit={event => { event.preventDefault(); void search() }}>
      <label>股票代码 <input value={code} maxLength={6} onChange={event => setCode(event.target.value)} placeholder="例如 600000" /></label>
      <button className="v2-primary" disabled={busy}>{busy ? "计算中…" : "开始研判"}</button>
      <button type="button" className="v2-button" onClick={() => addToWatch()}>加入价格观察名单</button>
      <span className="v2-muted">本地计算值博率与历史信号；仅供研究，不是收益保证。</span>
    </form>
    {error && <p className="v2-error">{error}</p>}
    {analysis && <>
      <div className="v2-card v2-verdict">
        <div className="v2-verdict-head">
          <div>
            <h2>{analysis.name || analysis.code} <span className="v2-muted">{analysis.code}</span></h2>
            <p className="v2-price-line">
              <b>{price(topPrice)}</b>
              <span className={netClass(topChangePct)}>{topPctLabel}</span>
              <span className="v2-muted">{topPriceNote}</span>
            </p>
          </div>
          <div className="v2-head-right">
            <span className="v2-state-big" style={{ color: stateColor(analysis.finalState) }}>{analysis.finalState}</span>
            <span className="v2-muted">更新时间 {intraday?.updatedAt || qm?.date || analysis.through}</span>
          </div>
        </div>
        <div className="v2-core-metrics">
          <div className="v2-core-metric v2-core-odds">
            <span>值博率（核心价格指标）</span>
            <b className={shownOdds != null && shownOdds >= 1.2 ? "v2-red" : ""}>{shownOdds != null ? `${shownOdds.toFixed(2)} 倍` : "—"}</b>
            <small>{shownOdds == null ? (localOdds?.note ?? "资料不足") : shownOdds >= 2 ? "★★ 特殊关注" : shownOdds >= 1.5 ? "★ 重点关注" : shownOdds >= 1.2 ? "达到 1.2 门槛" : "低于 1.2 门槛，等"}</small>
          </div>
          <div className="v2-core-metric"><span>市盈率 TTM</span><b>{corePe}</b></div>
          <div className="v2-core-metric"><span>市净率 PB</span><b>{corePb}</b></div>
          <div className="v2-core-metric"><span>总市值</span><b>{qm?.totalMarketCapWan == null ? "—" : `${(qm.totalMarketCapWan / 10000).toFixed(2)} 亿元`}</b></div>
          <div className="v2-core-metric"><span>股价分位（库内前复权）</span><b>{positionPct != null ? `${(positionPct * 100).toFixed(2)}%` : "—"}</b><small>{analysis.pricePercentile.from ?? "—"} 起 {analysis.pricePercentile.samples} 根日 K，非上市以来</small></div>
        </div>
        <p className="v2-price-split">
          昨日日K收盘（前复权 {qm?.date ?? analysis.through}）<b>{price(qm?.price ?? analysis.lastClose)}</b>
          <span>涨跌 {dailyChangeLabel} / {dailyPctLabel}</span>
          <span className="v2-sep">|</span>
          今日盘中最新（不复权 {intraday?.date ?? "—"}）<b>{intraday?.lastPrice != null ? price(intraday.lastPrice) : "—"}</b>
          <span>较分时昨收 {intradayPctLabel}</span>
        </p>
        <p className="v2-conclusion"><b>综合结论：</b>{concise}</p>
        <p className="v2-ref-line">1.2 倍参考关注价 <b>{price(localOdds?.available ? localOdds.refPrices?.["1.2"] : null)}</b> 元 · 值博率按 <b>{localOdds?.date ?? qm?.date ?? "最新日K"}</b> 前复权收盘价 {price(localOdds?.price ?? qm?.price)} 计算（口径：腾讯前复权日线，与 K 线同一份，公式未改）</p>
      </div>

      {/* 分时走势独占整行，恢复 V1.0 独立布局与交互 */}
      <div className="v2-card v2-chart-full v2-intraday-card">
        <div className="v2-kline-tools">
          <b>分时走势</b>
          <select aria-label="分时日期" className="v2-select" value={intradayDay ?? intraday?.date ?? ""}
            onChange={event => chooseBar(event.target.value)}>
            {(intraday?.date ? [intraday.date] : []).concat(intradayDay && intradayDay !== intraday?.date ? [intradayDay] : []).map(date =>
              <option key={date} value={date}>{date}{date === intraday?.date ? " · 最新" : " · 选中日K"}</option>)}
          </select>
          <button className="v2-chip" disabled={intradayBusy} onClick={() => void loadIntraday(analysis.code)}>{intradayBusy ? "刷新中…" : "刷新分时"}</button>
          {intradayDay && intradayDay !== intraday?.date && <button className="v2-chip" onClick={() => { setIntradayDay(undefined); setDayNotice("") }}>返回最新分时</button>}
          <span className="v2-muted">交易时段报价约 3 秒更新 · 分钟行情约 15 秒更新 · 完整时段 09:30–11:30 / 13:00–15:00 · 昨收参考线 · 悬停查看价格与成交量</span>
        </div>
        <IntradayChart data={intraday} />
        <p className="v2-note">腾讯分时接口，<b>不复权实时报价</b>；蓝线每分钟收盘价、黄线均价、灰柱成交量。下方 K 线、行情指标、历史信号价、值博率均来自<b>同一份腾讯前复权日线</b>，除权后两者可能不一致，如实标注不改写数字。{dayNotice && <span className="v2-red">{dayNotice}</span>}</p>
        <div className="v2-intraday-analysis">
          <div className="v2-kline-tools"><b>分时买卖点判断</b><span className="v2-muted">盘中本地规则（V1.0 布局）</span></div>
          <p className="v2-note">暂无有效条件：当前 V2 行情缓存未提供 V1.0 盘中观察区所需的后端规则数据，不编造价格区间。</p>
          <div className="v2-cards">
            {(["买入观察区", "卖出观察区", "风险警戒位"] as const).map(title => <div className="v2-mini-card" key={title}>
              <b>{title}</b><span className="v2-muted">暂不具备有效研判条件</span>
            </div>)}
          </div>
          <p className="v2-muted">买入区为支撑观察，卖出区为压力观察。普通 A 股当日新买股份受 T+1 约束，卖出区仅作压力参考。</p>
        </div>
      </div>

      {/* K 线独占整行，恢复 V1.0 横轴日期 / 纵轴价格 / 区间滑块 / 十字光标 / 点击日K看分时 */}
      <div className="v2-card v2-kline-card">
        <div className="v2-kline-tools">
          <b>日 / 周 / 月 K 线</b>
          <button className="v2-chip" disabled={historyBusy} onClick={() => void refreshHistory()}>{historyBusy ? "更新行情中…" : "更新行情（增量）"}</button>
          <span className="v2-muted">K线上文字标签：B=买点、S=卖点、观察=观察信号；点击标签看详情</span>
        </div>
        <KlineChart bars={analysis.bars} signals={signalsOnChart.map(s => ({ id: s.id, kind: s.kind, confirm_date: s.confirm_date, price: s.price }))} selectedId={selected?.id} onSelect={id => { const hit = signalsOnChart.find(s => s.id === id); if (hit) { setSelected(hit); setPopup(hit) } }} onSelectBar={chooseBar} coverage={analysis.coverage} />
        {popup && <div className="v2-popover">
          <div className="v2-popover-head"><b>信号详情</b><button className="v2-chip" onClick={() => setPopup(undefined)}>关闭</button></div>
          <SignalDetail signal={popup} trades={analysis.trades} signalOdds={analysis.signalOdds} />
        </div>}
      </div>

      {/* 辅助指标按逻辑分类折叠：默认每个只占一行，展开才占空间 */}
      <div className="v2-folds">
        <details className="v2-fold">
          <summary>历史买卖及观察信号记录（{signalsOnChart.length} 条）</summary>
          <p className="v2-note">以下为 V4 量化研究信号，不是尚未恢复的原始 B/S/观察算法。点击任一条或在 K 线点击文字标签，弹出简洁详情。</p>
          <div className="v2-signal-list">
            {signalsOnChart.slice().reverse().map(signal => <button key={signal.id} className={`v2-chip ${selected?.id === signal.id ? "v2-chip-active" : ""}`}
              style={{ borderColor: kindColor(signal.kind) }} onClick={() => { setSelected(signal); setPopup(signal) }}>
              <span style={{ color: kindColor(signal.kind) }}>{signal.kind === "buy" ? "B 买点" : signal.kind === "sell" ? "S 卖点" : "观察"}</span> {signal.confirm_date} · {signal.price.toFixed(2)}
            </button>)}
          </div>
        </details>

        <details className="v2-fold">
          <summary>历史估值分位（3 / 5 / 10 年）</summary>
          {analysis.valuation?.available ? <>
            <table className="v2-table">
              <thead><tr><th>窗口</th><th>PE_TTM 分位</th><th>PB_MRQ 分位</th></tr></thead>
              <tbody>
                {(["3", "5", "10"] as const).map(key => {
                  const window = analysis.valuation.windows?.[key]
                  const cell = (metric: ValMetric | undefined, isPe: boolean) => metric == null ? "—"
                    : metric.percentile != null ? `${pct(metric.percentile, 0)}（${metric.samples} 样本${metric.complete ? "" : "·不足"}）`
                    : isPe && analysis.valuation?.peNegative ? "负 PE 不可比" : "—"
                  return <tr key={key}><td>{key} 年</td><td>{cell(window?.pe, true)}</td><td>{cell(window?.pb, false)}</td></tr>
                })}
              </tbody>
            </table>
            <p className="v2-note">{analysis.valuationPolicy?.reason ?? analysis.valuation.primary?.note}。统计日 {analysis.valuation.asOf}，样本区间自 {analysis.valuation.from}，来源：{analysis.valuation.source}。主口径只按行业规则选择 PE 或 PB 之一，辅助分位不单独作为通过条件；负 PE 不作低估值优势。</p>
          </> : <p className="v2-note">{analysis.valuation?.note ?? "资料不足"}</p>}
        </details>

        <details className="v2-fold">
          <summary>值博率计算明细及参考关注价格</summary>
          <ul className="v2-kv">
            <li><span>计算时点 / 价格口径</span><b>{localOdds?.date ?? qm?.date ?? "—"} 前复权收盘价 {price(localOdds?.price ?? qm?.price)} 元（腾讯前复权日线，与 K 线同一份）</b></li>
            <li><span>公式（未修改）</span><b>{localOdds?.formula ?? "net=((target-price)/price-0.002)/((price-downside)/price+0.002)"}</b></li>
            <li><span>目标 / 下行 / 止损</span><b>{price(localOdds?.target)} / {price(localOdds?.downside)} / {price(localOdds?.stop)}</b></li>
            {(["1.2", "1.5", "2.0"] as const).map(key => <li key={key}><span>值博率 {key} 倍参考关注价</span><b>{price(localOdds?.refPrices?.[key])}{localOdds?.distancePctToRef?.[key] ? `（现价高出 ${localOdds.distancePctToRef[key].toFixed(1)}%）` : "（当前已满足）"}</b></li>)}
            <li><span>上行 / 下行空间</span><b>{localOdds?.target != null && localOdds?.price ? `上行 ${((localOdds.target / localOdds.price - 1) * 100).toFixed(1)}% / 下行 ${((localOdds.downside! / localOdds.price - 1) * 100).toFixed(1)}%` : "—"}</b></li>
            <li><span>全市场值博率排名 / 分位</span><b>{odds ? `${odds.rank ?? "—"} 名（快照同日可比）` : "全市场快照未覆盖该股，不影响本股值博率"}{snapshotPriceGap && <span className="v2-red"> · 快照价 {price(odds?.price)} 与最新K线价 {price(analysis.lastClose)} 不同，快照值博率不作为当前值博率</span>}</b></li>
            <li><span>行业 / 估值口径</span><b>{analysis.industry ?? "行业未知"} · {analysis.valuationPolicy?.label ?? "PE 为主"}</b></li>
            <li><span>历史估值分位（主口径）</span><b>{analysis.valuation?.available && analysis.valuation.primary?.percentile != null ? `${pct(analysis.valuation.primary.percentile, 0)}（${analysis.valuation.primary.years} 年 ${analysis.valuation.primary.metric}）` : "不可比 / 资料不足"}</b></li>
            <li><span>阶段回撤 120 / 250 日</span><b>{pct(analysis.drawdown120)} / {pct(analysis.drawdown250)}</b></li>
          </ul>
        </details>

        <details className="v2-fold">
          <summary>交易纪律与算法参数</summary>
          <ul className="v2-kv">
            <li><span>购买确认</span><b>收盘确认，最早下一交易日尝试执行</b></li>
            <li><span>不追高</span><b>停牌 / 开盘涨停不虚构成交，5 个交易日内无法成交则失效</b></li>
            <li><span>卖出两条路径</span><b>CZSC 结构性退出 · Chandelier Exit（ATR22 / 22日最高 / 3倍）</b></li>
            <li><span>成本</span><b>佣金万三最低 5 元 · 双边滑点各 0.1% · 印花税卖出 0.05%</b></li>
            <li><span>算法 / 数据版本</span><b>{analysis.algoVersion} · {analysis.dataVersion} · 正式状态 {analysis.production}</b></li>
            {latest && <li><span>最新研究信号</span><b>{kindLabel(latest.kind)}（{latest.confirm_date}，收盘 {latest.price.toFixed(2)}）— {latest.reason}</b></li>}
          </ul>
        </details>
        <details className="v2-fold">
          <summary>历史回测验证明细（同一算法 V4，共 {analysis.trades.length} 笔）</summary>
          <div className="v2-table-wrap">
            <table className="v2-table">
              <thead><tr><th>状态</th><th>信号日</th><th>成交日 / 价格</th><th>卖出日 / 价格</th><th>净收益</th><th>最大不利偏移</th><th>20日内-8%</th><th>持有天数</th><th>退出 / 未成交原因</th></tr></thead>
              <tbody>
                {analysis.trades.slice().reverse().map((trade, index) => <tr key={`${trade.signal_date}:${index}`}>
                  <td>{trade.status === "settled" ? "已平仓" : trade.status === "unfilled" ? "未成交" : "持仓中"}</td>
                  <td>{trade.signal_date}</td>
                  <td>{trade.entry_date ?? "—"} / {price(trade.entry_price)}</td>
                  <td>{trade.exit_date ?? "—"} / {price(trade.exit_price)}</td>
                  <td className={netClass(trade.net_return)}>{pct(trade.net_return, 2)}</td>
                  <td>{pct(trade.mae)}</td>
                  <td>{trade.touched_minus8_20d == null ? "—" : trade.touched_minus8_20d ? "是" : "否"}</td>
                  <td>{trade.holding_days ?? "—"}</td>
                  <td>{trade.status === "unfilled" ? trade.unfilled_reason : trade.exit_reason}{trade.delayed_days > 0 ? `（延迟 ${trade.delayed_days} 个交易日）` : ""}</td>
                </tr>)}
                {!analysis.trades.length && <tr><td colSpan={9} className="v2-muted">这段历史区间内该算法没有产生交易。</td></tr>}
              </tbody>
            </table>
          </div>
          <p className="v2-note">{analysis.dataNotes.join("；")}。失败案例同样保留在上表（负收益、未成交、延迟均在列），不删除、不修饰。</p>
        </details>

        <details className="v2-fold">
          <summary>行情与估值明细（其余原有指标）</summary>
          <dl className="v2-quote-grid">
            <div><dt>日K收盘价（前复权）</dt><dd>{price(qm?.price ?? analysis.lastClose)}</dd></div>
            <div><dt>涨跌额 / 涨跌幅</dt><dd>{qm?.change == null ? "—" : `${qm.change >= 0 ? "+" : ""}${qm.change.toFixed(2)}`} / {(qm?.changePct ?? changePct) == null ? "—" : `${(qm?.changePct ?? changePct)!.toFixed(2)}%`}</dd></div>
            <div><dt>今开 / 昨收</dt><dd>{price(qm?.open)} / {price(qm?.prevClose)}</dd></div>
            <div><dt>最高 / 最低</dt><dd>{price(qm?.high)} / {price(qm?.low)}</dd></div>
            <div><dt>成交量</dt><dd>{qm?.volumeLots == null ? "—" : `${(qm.volumeLots / 10000).toFixed(2)} 万手`}</dd></div>
            <div><dt>成交额</dt><dd title={qm?.amountNote}>{qm?.amountApproxYuan == null ? "—" : `${(qm.amountApproxYuan / 100000000).toFixed(2)} 亿元（近似）`}</dd></div>
            <div><dt>换手率</dt><dd title={qm?.turnoverNote}>{qm?.turnoverPct == null ? "—" : `${qm.turnoverPct.toFixed(2)}%（估算）`}</dd></div>
            <div><dt>量比</dt><dd title={qm?.volumeRatioNote}>{qm?.volumeRatio == null ? "—" : `${qm.volumeRatio.toFixed(2)}（近似）`}</dd></div>
            <div><dt>流通市值</dt><dd>{qm?.floatMarketCapWan == null ? "—" : `${(qm.floatMarketCapWan / 10000).toFixed(2)} 亿元`}</dd></div>
            <div><dt>涨停价 / 跌停价</dt><dd className="v2-muted">无官方数据</dd></div>
            <div><dt>数据截至</dt><dd>{qm?.date ?? analysis.through}</dd></div>
            <div><dt>股价分位样本</dt><dd>{analysis.pricePercentile.below} 低于 / {analysis.pricePercentile.equal ?? 0} 相同 / {analysis.pricePercentile.samples} 根</dd></div>
            <div><dt>库内覆盖区间</dt><dd>{analysis.pricePercentile.from ?? "—"} 至 {analysis.pricePercentile.through ?? "—"}</dd></div>
            <div><dt>价格口径</dt><dd>{qm?.priceBasis ?? analysis.pricePercentile.basis ?? "腾讯前复权日线"}</dd></div>
          </dl>
          <details className="v2-expert"><summary>价格口径与缺失项说明</summary>
            <p className="v2-note">{qm?.marketDataNote}</p>
            <p className="v2-note">股价分位沿用 V1.0 口径：以已收盘价为基准，低于它的 {analysis.pricePercentile.below} 根日 K 计 1，相同的 {analysis.pricePercentile.equal ?? 0} 根计半数，再除以全部 {analysis.pricePercentile.samples} 根样本。样本是库内全部前复权日线（{analysis.pricePercentile.from ?? "—"} 至 {analysis.pricePercentile.through ?? "—"}），不是近一年，也不是上市以来完整数据。{analysis.pricePercentile.coverageNote}</p>
            <p className="v2-note">当前值博率按 {localOdds?.date ?? qm?.date ?? "最新K线日"} 的前复权收盘价 {price(localOdds?.price ?? qm?.price)} 用原公式计算，与 K 线、行情指标、历史信号价同一口径；历史信号价是信号确认日的前复权收盘价，与最新价不同属于日期差异，不是复权方式混用。分时走势为不复权实时报价，单独标注，不参与值博率计算。行业快照市值/PE/PB 构建于 {qm?.snapshotBuiltAt || "—"}，来源 {qm?.snapshotSource || "—"}。</p>
            <p className="v2-note">{qm?.amountNote}。{qm?.turnoverNote}。{qm?.volumeRatioNote}。涨停/跌停价本地没有官方逐日数据（无历史 ST 变更记录，不能按 ±10%/±5% 冒充），显示「无官方数据」，不填 0、不估算冒充。</p>
          </details>
        </details>
      </div>

      <div className="v2-folds v2-folds-research">
      <details className="v2-fold">
        <summary>公告与重大风险（近 180 天 · {analysis.notices.windowFrom || "—"} ~ {analysis.notices.windowTo || "—"}）</summary>
        {analysis.notices.available ? <>
          <p className="v2-note">
            共 {analysis.notices.total ?? 0} 条公告，扫描 {analysis.notices.scanned ?? 0} 条{analysis.notices.complete ? "" : "（目录未完整覆盖，可能漏项）"}：
            <b className="v2-red">已确认重大风险 {analysis.notices.counts?.major ?? 0} 条</b> · <b>一般关注 {analysis.notices.counts?.watch ?? 0} 条</b>
          </p>
          {(analysis.notices.major?.length ?? 0) > 0 && <div className="v2-notice-group">
            <h4 className="v2-red">已确认重大风险（公告标题规则命中）</h4>
            <ul className="v2-list">
              {analysis.notices.major!.map(item => <li key={item.art}><b>{item.date}</b> {item.title}</li>)}
            </ul>
          </div>}
          {(analysis.notices.watch?.length ?? 0) > 0 && <div className="v2-notice-group">
            <h4>一般关注（需看原文核实）</h4>
            <ul className="v2-list">
              {analysis.notices.watch!.map(item => <li key={item.art}><b>{item.date}</b> {item.title}</li>)}
            </ul>
          </div>}
          {!(analysis.notices.major?.length ?? 0) && !(analysis.notices.watch?.length ?? 0) && <p className="v2-muted">近 180 天公告标题未命中风险规则。这只说明标题层面没发现，不等于没有风险。</p>}
          {analysis.notices.categories && <details className="v2-expert">
            <summary>分级口径与未覆盖范围（潜在风险 / 传闻 / 资料不足）</summary>
            <ul className="v2-list">
              <li>已确认重大风险：{analysis.notices.categories.confirmedMajor}</li>
              <li>一般关注：{analysis.notices.categories.generalWatch}</li>
              <li>潜在风险：{analysis.notices.categories.potential}</li>
              <li>传闻：{analysis.notices.categories.rumor}</li>
              <li>资料不足：{analysis.notices.categories.insufficient}</li>
            </ul>
          </details>}
          <p className="v2-note">{analysis.notices.note}。来源：{analysis.notices.source}（构建 {analysis.notices.builtAt}）。</p>
        </> : <p className="v2-note">{analysis.notices.note}</p>}
        <div className="v2-actions">
          <button className="v2-button" disabled={noticeBusy} onClick={() => void checkThisStock()}>{noticeBusy ? "核查公告中…" : "按需核查该股公告（近 180 天）"}</button>
          <button className="v2-primary" disabled={researchBusy || noticeBusy} onClick={() => void runDeepResearch()}>{researchBusy ? "AI 深度研判中…" : "获取公告正文并做 AI 深度研判"}</button>
          <span className="v2-muted">第三级：仅对当前个股按需获取重要公告正文，与本地估值/行业/买点事实一起交给云端 AI；AI 只作解释，不改写买卖点。</span>
        </div>
        {fieldNote && <p className="v2-note">{fieldNote}</p>}
        {analysis.deepResearch && <div className="v2-saved">
          <h4>已保存的 AI 深度研判（{analysis.deepResearch.generatedAt} · {analysis.deepResearch.provider}/{analysis.deepResearch.model} · 读取 {analysis.deepResearch.docCount} 条公告正文 / {analysis.deepResearch.attachmentCount ?? 0} 个附件，已解析附件文字 {analysis.deepResearch.attachmentParsedChars ?? 0} 字）</h4>
          <p className="v2-muted">{analysis.deepResearch.note}</p>
          {analysis.deepResearch.documents && analysis.deepResearch.documents.length > 0 && <details className="v2-expert"><summary>本次读取的公告正文清单（{analysis.deepResearch.documents.length} 条）</summary>
            <ul className="v2-list">{analysis.deepResearch.documents.map(doc => <li key={doc.art}><b>{doc.date}</b> [{doc.level === "major" ? "重大" : "关注"}] {doc.title}（正文 {doc.chars} 字）{(doc.attachments?.length ?? 0) > 0 && <div className="v2-muted">附件：{doc.attachments!.map(item => `${item.sizeKb ?? "?"}KB ${item.url} [${item.pdfStatus ?? "未解析"}]`).join("；")}</div>}</li>)}</ul>
          </details>}
          <pre className="v2-markdown">{analysis.deepResearch.markdown}</pre>
        </div>}
      </details>

      <details className="v2-fold">
        <summary>行业 / 公司 / 十五五 深度研究</summary>
        <p className="v2-note">本地只做确定性计算与资料整理；行业前景 3-5 年判断、公司真实业务、区分「行业好 / 公司受益 / 价格值得」、十五五规划关联由主股票研判窗口的 AI 专家完成。这里引用主界面最近一次保存的研判结果，AI 结论不会改写本页的正式买卖点。</p>
        <p className="v2-note">公告标题风险已在上一张卡片由本地规则给出；公告正文与附件的深度分析仍需 AI 专家或人工核对，页面不机械显示「待核实」。</p>
        <div className="v2-actions">
          <button className="v2-button" onClick={() => void loadReport()}>读取已保存的 AI 研判</button>
        </div>
        {saved && (saved.found ? <div className="v2-saved">
          <p className="v2-muted">保存时间 {saved.observed ?? "—"} · 模式 {saved.run?.deep ? "专家深度" : saved.run?.mode ?? "—"} · 周期 {saved.run?.period ?? "—"}</p>
          {saved.sections && Object.entries(saved.sections).map(([name, text]) => <details key={name} className="v2-expert">
            <summary>{name}</summary><pre>{text}</pre>
          </details>)}
          {saved.markdown && <pre className="v2-markdown">{saved.markdown}</pre>}
        </div> : <p className="v2-muted">{saved.note}</p>)}
      </details>
      </div>
    </>}
  </section>
}

function MetricCells({ metrics, portfolio }: { metrics?: Metrics; portfolio?: { total_return: number; max_drawdown: number; trades_taken: number; trades_skipped: number } }) {
  if (!metrics) return <td colSpan={8}>—</td>
  return <>
    <td>{metrics.settled} <span className="v2-muted">/ 未成交 {metrics.unfilled}</span></td>
    <td className={netClass(metrics.mean_net)}>{pct(metrics.mean_net, 2)}</td>
    <td className={netClass(metrics.median_net)}>{pct(metrics.median_net, 2)}</td>
    <td>{pct(metrics.win_rate, 0)}</td>
    <td>{metrics.payoff == null ? "—" : metrics.payoff.toFixed(2)}</td>
    <td>{pct(metrics.avg_mae, 2)}</td>
    <td>{pct(metrics.touch_minus8_20d, 1)}</td>
    <td>{portfolio ? `${pct(portfolio.total_return, 1)} / 回撤 ${pct(portfolio.max_drawdown, 1)}` : "—"}</td>
  </>
}

function ValidationTab() {
  const [report, setReport] = useState<ValidationReport>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [segment, setSegment] = useState("oos(后20%)")
  const load = async (force: boolean) => {
    setBusy(true); setError("")
    try { setReport(await invoke<ValidationReport>("stock_v2_validation", { force })) }
    catch (reason) { setError(String(reason)) } finally { setBusy(false) }
  }
  useEffect(() => { void load(false) }, [])
  const labels = ["V0", "V1", "V2", "V3", "V4", "R1", "R2"]
  return <section className="v2-section">
    <div className="v2-card v2-filters">
      <label>评估分段 <select value={segment} onChange={event => setSegment(event.target.value)}>
        <option value="dev(前60%)">开发段（前 60%）</option>
        <option value="validation(中20%)">验证段（中 20%）</option>
        <option value="oos(后20%)">样本外（后 20%，验收依据）</option>
      </select></label>
      <button className="v2-button" disabled={busy} onClick={() => void load(true)}>{busy ? "计算中…（全市场约 1–3 分钟）" : "重新运行全市场验证"}</button>
      {report && <span className="v2-muted">算法 {report.algoVersion} · 数据版本 {report.dataVersion} · 生成于 {report.generatedAt}</span>}
    </div>
    {error && <p className="v2-error">{error}</p>}
    {busy && !report && <p className="v2-note">首次生成验证报告需要读取全市场约 5579 只股票日线并回放 V0~V4 与两个参考策略，请稍候。</p>}
    {report && <>
      <div className={`v2-card v2-banner ${report.acceptance.passed ? "v2-banner-ok" : "v2-banner-warn"}`}>
        <h3>{report.acceptance.passed ? "样本外验收通过" : "样本外验收未通过"}</h3>
        <p><b>正式算法：</b>{report.acceptance.production_algorithm}</p>
        <p>{report.acceptance.note}</p>
        <p className="v2-muted">候选 {report.acceptance.candidate} · 对照 {report.acceptance.baseline} · 验收分段 {report.acceptance.segment} · 无未来函数检查：{report.acceptance.no_lookahead_verified ? "通过" : "未通过"}</p>
      </div>
      <div className="v2-card">
        <h3>上线门槛逐项核对</h3>
        <table className="v2-table">
          <thead><tr><th>门槛</th><th>结果</th><th>详情</th></tr></thead>
          <tbody>{report.acceptance.gates.map(gate => <tr key={gate.name}>
            <td>{gate.name}</td><td className={gate.passed ? "v2-red" : "v2-green"}>{gate.passed ? "通过" : "未通过"}</td><td>{gate.detail}</td>
          </tr>)}</tbody>
        </table>
      </div>
      <div className="v2-card">
        <h3>V0~V4 递进对照与参考策略 <span className="v2-muted">{report.dataSpan.from} 至 {report.dataSpan.to} · {report.tradingDays} 个交易日 · {report.stocks} 只股票 · {report.bars} 根日线</span></h3>
        <p className="v2-note">时间切分：开发段至 {report.split.devEnd}（{report.split.devDays} 日）· 验证段至 {report.split.validationEnd}（{report.split.validationDays} 日）· 样本外 {report.split.oosDays} 日。顺序固定，不打乱、不调参。</p>
        <div className="v2-table-wrap">
          <table className="v2-table">
            <thead><tr><th>版本</th><th>已平仓 / 未成交</th><th>平均净收益</th><th>中位净收益</th><th>胜率</th><th>盈亏比</th><th>平均MAE</th><th>20日-8%触及</th><th>组合收益 / 最大回撤</th></tr></thead>
            <tbody>
              {labels.map(label => {
                const item = report.variants[label]
                if (!item) return null
                return <tr key={label}>
                  <td><b>{label}</b><div className="v2-muted v2-desc">{item.description}</div></td>
                  <MetricCells metrics={item.segments[segment]} portfolio={item.portfolio[segment]} />
                </tr>
              })}
            </tbody>
          </table>
        </div>
        <p className="v2-note">盈亏比 = 平均盈利 / |平均亏损|；20日-8%触及 = 买入后 20 个交易日内最低价触及买入价 -8% 的比例；组合为 50 万资金、每笔 5 万、按开盘成交与资金约束逐日盯市。分段组合各自以 50 万独立起算。</p>
      </div>
      <div className="v2-card">
        <h3>数据质量与缺口（如实披露）</h3>
        <ul className="v2-list">
          {report.dataQuality.warnings.map((warning, index) => <li key={index}>{warning}</li>)}
          <li>零成交量 K 线 {report.dataQuality.zero_volume_bars} 根；单根高低价相同（涨跌停/停牌近似）{report.dataQuality.flat_bars} 根；单日波动 ≥9.5% {report.dataQuality.extreme_moves} 次；末端落后超过 5 个交易日 {report.dataQuality.stale_stocks} 只；名称含 ST {report.dataQuality.st_named_stocks} 只；含已退市股：{report.dataQuality.delisted_covered ? "是" : "否"}。</li>
          <li>交易明细已导出：{Object.entries(report.tradeFiles).map(([label, file]) => `${label} → ${file}`).join("；") || "尚未写出"}</li>
        </ul>
      </div>
      <div className="v2-card">
        <h3>结论</h3>
        <ol className="v2-list">{report.conclusions.map((line, index) => <li key={index}>{line}</li>)}</ol>
      </div>
      {report.variants.V4 && <div className="v2-card">
        <h3>V4 样本外失败案例（最差 20 笔）</h3>
        <div className="v2-table-wrap">
          <table className="v2-table">
            <thead><tr><th>代码</th><th>信号日</th><th>买入日 / 价</th><th>卖出日 / 价</th><th>净收益</th><th>MAE</th><th>20日-8%</th><th>退出原因</th></tr></thead>
            <tbody>{report.variants.V4.worst_trades.map((trade, index) => <tr key={index}>
              <td>{trade.code}</td><td>{trade.signal_date}</td><td>{trade.entry_date ?? "—"} / {price(trade.entry_price)}</td>
              <td>{trade.exit_date ?? "—"} / {price(trade.exit_price)}</td><td className={netClass(trade.net_return)}>{pct(trade.net_return, 2)}</td>
              <td>{pct(trade.mae)}</td><td>{trade.touched_minus8_20d ? "是" : "否"}</td><td>{trade.exit_reason}</td>
            </tr>)}</tbody>
          </table>
        </div>
      </div>}
    </>}
  </section>
}

function WatchTab({ onOpen }: { onOpen: (code: string) => void }) {
  const [items, setItems] = useState<WatchItem[]>(() => loadWatch())
  const [busy, setBusy] = useState(false)
  const [alerts, setAlerts] = useState<string[]>([])
  const [error, setError] = useState("")
  const refresh = async () => {
    const source = loadWatch(); if (!source.length) { setItems([]); return }
    setBusy(true); setError("")
    const next: WatchItem[] = []; const hits: string[] = []
    for (const item of source) {
      try {
        const a = await invoke<Analysis>("stock_v2_analysis", { code: item.code, variant: "V4" })
        const net = a.odds?.available ? a.odds.net ?? null : null
        const key = item.threshold.toFixed(1)
        const ref = a.odds?.available ? a.odds.refPrices?.[key] ?? a.odds.refPrices?.["1.2"] ?? null : null
        const risk = a.notices?.available ? (a.notices.counts?.major ? "已确认重大风险" : a.formalBuy?.status ?? "已核查") : "资料不足，尚不能排除风险"
        const reached = net != null && net >= item.threshold
        const was = item.notified != null && item.notified >= item.threshold
        if (reached && !was) hits.push(`${a.name || item.code}（${item.code}）达到 ${item.threshold} 倍门槛：当前值博率 ${net!.toFixed(2)}，参考价 ${ref != null ? ref.toFixed(2) : "—"}；仅为价格条件变化提醒，不是买入指令`)
        next.push({ ...item, name: a.name || item.name, price: a.lastClose, net, ref, risk, notified: reached ? item.threshold : null })
      } catch (reason) { next.push({ ...item, risk: `刷新失败：${String(reason)}` }) }
    }
    saveWatch(next); setItems(next); setAlerts(hits); setBusy(false)
  }
  useEffect(() => { void refresh() }, [])
  const remove = (code: string) => { const next = items.filter(item => item.code !== code); saveWatch(next); setItems(next) }
  const setThreshold = (code: string, threshold: number) => { const next = items.map(item => item.code === code ? { ...item, threshold, notified: null } : item); saveWatch(next); setItems(next) }
  return <section className="v2-section">
    <div className="v2-card v2-filters">
      <button className="v2-primary" disabled={busy} onClick={() => void refresh()}>{busy ? "刷新中…" : "刷新观察名单"}</button>
      <button className="v2-button" onClick={() => { setItems(loadWatch()) }}>重新读取</button>
      <span className="v2-muted">价格观察名单保存在本机；打开本页或点击刷新时检查门槛，不后台常驻监控。参考关注价按当时参数动态重算。</span>
    </div>
    {error && <p className="v2-error">{error}</p>}
    {alerts.map((text, index) => <div key={index} className="v2-card v2-empty"><b>价格条件提醒：</b>{text}</div>)}
    {!items.length && <div className="v2-card v2-empty"><h3>价格观察名单为空</h3><p>在个股研判页点击「加入价格观察名单」，把好公司但当前价格偏贵的股票放进来，耐心等待值博率达到你设定的门槛。</p></div>}
    {items.length > 0 && <div className="v2-card"><div className="v2-table-wrap"><table className="v2-table">
      <thead><tr><th>代码/名称</th><th>现价</th><th>当前值博率</th><th>关注门槛</th><th>参考关注价</th><th>距参考价</th><th>风险状态</th><th>操作</th></tr></thead>
      <tbody>{items.map(item => {
        const key = item.threshold.toFixed(1)
        const ref = item.ref ?? null
        const dist = ref != null && item.price != null ? (item.price > ref ? `现价高出 ${((item.price / ref - 1) * 100).toFixed(1)}%` : "已达到/低于参考价") : "—"
        const reached = item.net != null && item.net >= item.threshold
        return <tr key={item.code}>
          <td><a className="v2-link" onClick={() => onOpen(item.code)}><b>{item.code}</b> {item.name}</a></td>
          <td>{price(item.price)}</td>
          <td className={reached ? "v2-red" : ""}><b>{item.net != null ? item.net.toFixed(2) : "—"}</b></td>
          <td><select value={item.threshold} onChange={e => setThreshold(item.code, Number(e.target.value))}>{[1.2, 1.5, 2.0].map(v => <option key={v} value={v}>{v} 倍</option>)}</select></td>
          <td>{price(ref)}</td><td>{dist}</td><td>{item.risk ?? "—"}</td>
          <td><button className="v2-chip" onClick={() => remove(item.code)}>移出</button></td>
        </tr>
      })}</tbody>
    </table></div><p className="v2-note">提醒只说明价格条件从不达标变为达标，不代表自动买入，也不代表收益保证。缺少行情或参数时不会伪造参考价。</p></div>}
  </section>
}

function App() {
  const [tab, setTab] = useState<TabKey>("select")
  const [researchCode, setResearchCode] = useState<string>()
  return <main className="v2-page">
    <header className="v2-header">
      <div>
        <h1>智能买卖点 <span>V2</span></h1>
        <p>成熟开源算法 + 真实历史验证 · 本地确定性计算，AI 负责研究与解释</p>
      </div>
      <nav className="v2-tabs">
        {tabs.map(item => <button key={item.key} className={tab === item.key ? "v2-tab v2-tab-active" : "v2-tab"} onClick={() => setTab(item.key)}>{item.label}</button>)}
      </nav>
    </header>
    {tab === "select" && <SelectTab onOpen={code => { setResearchCode(code); setTab("research") }} />}
    {tab === "research" && <ResearchTab initialCode={researchCode} />}
    {tab === "watch" && <WatchTab onOpen={code => { setResearchCode(code); setTab("research") }} />}
    {tab === "validation" && <ValidationTab />}
  </main>
}

createRoot(document.getElementById("root")!).render(<App />)
