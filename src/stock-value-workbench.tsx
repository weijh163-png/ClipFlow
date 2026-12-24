import { memo, useMemo, useState } from "react"
import { assessPrice, calculate, defaultNetOdds, historicalPosition, historicalTouches, historyWindows, horizons, isNumber, level, marketActivity, neutralOdds, referenceParams,
  type Evidence, type PlanKey, type ValueData, type ValueParams } from "./stock-value-engine"

import type { ScreenRow } from "./stock-screening"
import { OddsAmount } from "./stock-odds"

type Overrides = Partial<Record<keyof ValueParams, number | null>>
type Manual = Partial<Record<PlanKey, { values: Overrides; asOf?: string; savedAt?: string }>>
const planLabels = { conservative: "保守", base: "基准", optimistic: "乐观" } as const
const fields = [
  ["entry","计划买入价"], ["target","第一目标价"], ["target2","第二目标价"], ["downside","下行风险参考价"],
  ["stop","执行止损价"], ["win","上涨概率",100], ["lose","下跌概率",100], ["flat","横盘或未达目标概率",100],
  ["flatExit","横盘退出价"], ["cost","双向综合成本率",100], ["minimum","最低目标值博率"],
  ["days","持有交易日"], ["capital","账户资金"], ["riskBudget","单笔账户风险预算",100],
  ["positionCap","单股仓位上限",100], ["gap","跳空或流动性额外损失",100],
  ["winCost","上涨情景成本率",100], ["loseCost","下跌情景成本率",100], ["flatCost","横盘情景成本率",100],
  ["expectedAnnual","预期年化回报",100], ["expectedDrawdown","预期最大回撤",100],
] as const satisfies ReadonlyArray<readonly [keyof ValueParams, string, number?]>
const primaryFields = new Set<keyof ValueParams>(["entry", "target", "downside", "stop", "minimum", "cost"])
const format = (n: unknown, scale = 1, digits = 2) => isNumber(n) && Number.isFinite(n * scale)
  ? Number((n * scale).toFixed(digits)).toLocaleString("zh-CN", {maximumFractionDigits: digits}) : "—"
const price = (n?: number) => isNumber(n) ? `${format(n)} 元` : "—"
const pct = (n?: number) => isNumber(n) ? `${format(n, 100)}%` : "—"
const times = (n?: number) => isNumber(n) ? `${format(n)} 倍` : "—"
const usablePrice = (n: unknown): n is number => isNumber(n) && n > 0
const expectationInYuan = (netEV: number) => {
  const amount = Math.abs(netEV) * 1000
  if (amount < .005) return "按每 1,000 元投入折算，扣费后情景平均接近持平。"
  return `按每 1,000 元投入折算，扣费后情景平均${netEV > 0 ? "赚" : "亏"} ${price(amount)}。`
}
const has = (object: object, key: string) => Object.hasOwn(object, key)

function savedPlans(key: string): Manual {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(key) || "{}")
    if (!value || typeof value !== "object") return {}
    const saved = value as Manual
    return Object.fromEntries((Object.keys(planLabels) as PlanKey[]).flatMap(plan => {
      const item = saved[plan]
      if (!item?.values || typeof item.values !== "object") return []
      return [[plan, { asOf: typeof item.asOf === "string" ? item.asOf : undefined,
        savedAt: typeof item.savedAt === "string" ? item.savedAt : undefined,
        values: Object.fromEntries(fields.flatMap(([name]) => {
          const val = item.values[name]
          return val === null || isNumber(val) ? [[name,val]] : []
        })) }]]
    }))
  } catch { return {} }
}

function PriceAxis({ data }: { data: [string, number | undefined][] }) {
  const points = data.flatMap(([label, value]) => isNumber(value) && value > 0 ? [{label,value}] : [])
    .sort((a,b) => a.value - b.value)
  if (points.length < 2) return null
  const low = points[0].value, high = points[points.length - 1].value
  if (high <= low) return null
  return <figure className="sr-value-axis">
    <figcaption>价格决策图</figcaption>
    <div className="sr-value-track" aria-hidden="true">{points.map(({label,value}) =>
      <span key={label} className={label === "行情参考价" ? "current" : ""} title={`${label} ${price(value)}`}
        style={{left: `${100 * (value-low) / (high-low)}%`}} />
    )}</div>
    <ul>{points.map(({label,value}) => <li key={label}>{label} <strong>{price(value)}</strong></li>)}</ul>
  </figure>
}

function Basis({ evidence }: { evidence?: Evidence }) {
  if (!evidence) return <small>数据不足</small>
  return <details className="sr-value-basis">
    <summary>{evidence.estimationType}{evidence.range && ` · ${pct(evidence.range[0])}–${pct(evidence.range[1])}`}</summary>
    <p>{evidence.reason}</p><p>{evidence.evidence}</p>
    <p>{evidence.source} · {evidence.asOf} · {evidence.confidence}</p>
    <p>{evidence.invalidationCondition}</p>
  </details>
}

const History = memo(function History({ data }: { data: ValueData }) {
  const [window, setWindow] = useState("4")
  const [custom, setCustom] = useState("250")
  const history = data.history
  if (!history) return <section><h3>历史位置</h3><p className="sr-meta">{data.historyIssue || "暂无可核实的前复权日线。"}</p></section>
  const reference = data.sameBasis ? data.price : undefined
  const spec = window === "custom"
    ? { label: "自定义", sessions: Math.min(3000, Math.max(1, Math.trunc(Number(custom) || 250))) }
    : historyWindows[Number(window)]
  const closeReference = history.position?.price ?? reference
  const row = historicalPosition(history, spec, spec.all ? closeReference : reference)
  return <section><h3>历史位置</h3>
    <div className="sr-value-window-grid">
      {[{label:"上市以来",all:true},...([1,3,5].map(years=>({label:`近 ${years} 年`,years})))].map(windowSpec => {
        const info = historicalPosition(history, windowSpec, "all" in windowSpec ? closeReference : reference)
        return <div key={windowSpec.label}><strong>{windowSpec.label} · {pct(info?.percentile)}</strong>
          <progress max={1} value={info?.percentile ?? 0} aria-label={`${windowSpec.label}价格分位`} />
          <small>{info?.percentile != null ? level(info.percentile) : info?.complete ? "行情基准待核对" : "完整覆盖待核对"} · {info?.rows ?? 0} 根{info?.complete ? "" : " · 样本期不足"}</small>
        </div>
      })}
    </div>
    <details><summary>更多周期、分位价和历史回撤</summary>
      <div className="sr-actions">
        <label>统计周期 <select className="sr-field" value={window} onChange={event => setWindow(event.target.value)}>
          {historyWindows.map((item, index) => <option key={item.label} value={index}>{item.label}</option>)}
          <option value="custom">自定义交易日</option>
        </select></label>
        {window === "custom" && <input aria-label="自定义历史交易日" className="sr-field" type="number" min="1" max="3000"
          value={custom} onChange={event => setCustom(event.target.value)} />}
      </div>
      {row && <><p className="sr-meta">{row.first} 至 {row.last} · {row.rows} 个已收盘样本 · {history.source}{row.complete ? "" : " · 仅覆盖可取得的历史"}</p>
        <dl className="sr-value-metrics">
          {[["历史分位",pct(row.percentile)],["区间位置",pct(row.position)],["区间最低",price(row.low)],["区间最高",price(row.high)],
            ["20% / 50% / 80% 分位价",row.q.map(price).join(" / ")],["距最高",pct(row.fromHigh)],["距最低",pct(row.fromLow)],
            ["历史年化",pct(row.cagr)],["历史最大回撤",pct(row.maxDrawdown)],["历史年化 / 回撤",times(row.annualDrawdown)]].map(([label,value]) =>
            <div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}
        </dl></>}
      {(history.issue || !data.sameBasis) && <p className="sr-meta">{history.issue || "当前行情与历史收盘基准尚未核实。"}</p>}
      <p className="sr-meta">PE、PB、PS 和股息率历史分位待具备逐日估值及当时已披露的财务数据。</p>
    </details>
  </section>
})

export function ValueSummary({ data, screen, name, code, period, asOf, archived, live, pending, minimum=defaultNetOdds, onOpen, onWatch }: {
  data?: ValueData; screen?: ScreenRow; name?: string; code: string; period: string; asOf: string
  archived: boolean; live: boolean; pending: boolean; minimum?: number; onOpen: () => void; onWatch?: () => void
}) {
  const base = data?.plans.base
  const quote = usablePrice(data?.price) ? data.price : undefined
  const horizon = horizons[period as keyof typeof horizons]
  const review = assessPrice(referenceParams(base), quote, minimum)
  const { params, result, ceiling, gap, risk: riskLine, state } = review
  const risk = screen?.risk
  const quoteTime = data?.priceTime
  const quoteDay = quoteTime?.slice(0, 10)
  const clock = Date.now()
  const quoteAge = quoteDay == null ? NaN : clock - Date.parse(quoteDay + "T00:00:00+08:00")
  const freshDay = quoteAge >= 0 && quoteAge < 8 * 86400000
  const stale = !freshDay || !!screen?.stale || !!screen?.cached || !(clock - Date.parse(asOf) < 7 * 86400000)
    || (period === "intraday" && !live)

  let title: string
  let buy: string
  let tone: "wait" | "risk" | "review" = "wait"
  if (archived) {
    title = "历史研判快照"
    buy = "这里显示当时的价格和计划。要做今天的决定，请重新分析。"
  } else if (risk === "major") {
    title = "有重大风险线索，先暂停买入"
    buy = "先查公告正文和处理进展，再决定原来的方案能否继续用。"
    tone = "risk"
  } else if (pending && !base) {
    title = "正在核对价格与买卖依据"
    buy = "等目标价和下行参考价都拿到，再算现在买划不划算。"
  } else if (quote == null || stale) {
    title = "先核对最新行情"
    buy = "用更新的报价和同口径价位重算，再比较买入上限。"
  } else if (state === "方案失效") {
    title = "已到风险线，原买入计划失效"
    buy = "暂停加仓，先弄清价格下跌的原因，再重算。"
    tone = "risk"
  } else if (state === "到目标复核") {
    title = "已到目标价，先重算还有多少赚头"
    buy = "原计划的上涨空间已经用完，想新买要先有新的目标价依据。"
  } else if (state === "缺价位依据") {
    title = "价位依据不足，暂时判断不了贵不贵"
    buy = "先核对目标价和下行参考价，再用两者算买入上限。"
  } else if (state === "无有效买入区") {
    title = "这套计划没有合适的买入区"
    buy = ceiling != null && riskLine != null
      ? `达到要求值博率的价格已低于或等于风险线 ${price(riskLine)}，先放下这套计划。`
      : "现有目标价、下行价和费用算不出有效上限，先复核这些数字。"
  } else if (state === "价高继续等") {
    title = "按这套计划，参考价偏贵，先等"
    buy = `参考价比买入上限高 ${format(gap, 1, 3)} 元。等到 ${price(ceiling)} 或以下，再核对风险和买入理由。`
  } else {
    title = risk === "clear" ? "价格达标，可以复核买入方案" : "价格达标，先查清风险"
    buy = risk === "clear"
      ? "下单前再看最新公告，确认目标价和风险线还能用。"
      : "查清公告或盈利情况，确认目标价还能用，再考虑买入。"
    tone = risk === "clear" ? "review" : "wait"
  }

  const historical = archived || stale || quote == null
  const hold = archived ? "用最新行情重算，再决定是否继续持有。"
    : risk === "major" ? "先核对重大事项是否改变买入理由，再按原计划复核是否退出。"
    : historical ? "先核对最新报价，再看目标价或风险线是否触及。"
    : state === "方案失效" ? "先按原计划复核是否减仓或退出。"
    : state === "到目标复核" ? "用今天的价重算剩余收益，再考虑是否兑现一部分。"
    : riskLine != null && usablePrice(params.target)
      ? `到 ${price(params.target)} 重算剩余收益。跌到 ${price(riskLine)} 或买入理由变了，复核退出计划。`
      : "先补齐目标价和风险线，再判断继续持有是否划算。"

  const pe = screen?.valuation?.windows?.pe5
  const pb = screen?.valuation?.windows?.pb5
  const peRank = pe?.complete && isNumber(pe.percentile) ? pe.percentile : undefined
  const pbRank = pb?.complete && isNumber(pb.percentile) ? pb.percentile : undefined
  const valuation = [
    peRank != null ? `市盈率分位 ${pct(peRank)}` : "",
    pbRank != null ? `市净率分位 ${pct(pbRank)}` : "",
  ].filter(Boolean).join("、")
  const riskNote = risk === "clear" ? "已查的公告标题暂未发现重大线索"
    : risk === "major" ? "发现重大风险线索"
    : risk === "watch" ? "有公告或盈利情况需要核查"
    : "公告风险尚未核实"

  return <section className="sr-panel sr-value-summary" aria-label="个股决策结论">
    <div className="sr-heading"><h2>{name || code}{name && name !== code && <small> {code}</small>}</h2>
      <span className="sr-meta">{horizon?.label || "研判快照"}{archived && " · 历史快照"}</span></div>
    <div className="sr-value-limit" data-tone={tone}><strong>{title}</strong></div>
    <dl className="sr-value-questions">
      <div><dt>测算用的参考价</dt><dd><strong>{price(quote)}</strong>
        <small>{quoteTime || "价格或时间待核对"}</small></dd></div>
      <div><dt>买入上限</dt><dd><strong>{price(ceiling != null && riskLine != null && ceiling > riskLine ? ceiling : undefined)}</strong>
        <small>要求净值博率至少 {times(minimum)}</small></dd></div>
      <div><dt>当前测算 · 扣费后值博率</dt><dd><strong><OddsAmount value={result.netWeighted}/></strong>
        <small>{result.netWeighted == null ? "有效价位和费用齐全后计算" : result.netWeighted < minimum ? "低于要求" : "达到设定要求"}</small></dd></div>
      <div><dt>目标价 / 风险线</dt><dd><strong>{price(params.target)} / {price(riskLine)}</strong>
        <small>到目标重算，触及风险线复核退出</small></dd></div>
    </dl>
    {quote != null && (result.gains != null || result.loss != null) && <p className="sr-meta">
      {result.gains != null && `到目标约涨 ${pct(result.gains)}`}
      {result.gains != null && result.loss != null && " · "}
      {result.loss != null && `到下行参考价 ${price(params.downside)} 约跌 ${pct(result.loss)}`}
      {"（未扣交易费用）"}
    </p>}
    <dl className="sr-decision-actions">
      <div><dt>还没买</dt><dd>{buy}</dd></div>
      <div><dt>已经持有</dt><dd>{hold}</dd></div>
      {screen && <div><dt>公司与风险</dt><dd>{valuation && `近 5 年${valuation}。分位越低，越靠近自己的历史估值低位。`}
        {riskNote}。{risk === "major" && screen.riskReason && ` ${screen.riskReason}。`}</dd></div>}
    </dl>
    <p className="sr-meta">按涨跌各 50% 比较两种情景。{data?.priceIssue && ` ${data.priceIssue}`}</p>
    <div className="sr-actions">
      {onWatch && !historical && <button className="sr-button" type="button" onClick={onWatch}>锁定上限并观察</button>}
      {data && <button className="sr-button" type="button" onClick={onOpen}>查看计算并调整</button>}
    </div>
    {base && <details className="sr-value-summary-details">
      <summary>查看价位依据与计算</summary>
      <dl className="sr-value-metrics">
        <div><dt>方案买入价</dt><dd>{price(base.fields.entry?.value)}</dd><Basis evidence={base.fields.entry}/></div>
        <div><dt>目标价</dt><dd>{price(params.target)}</dd><Basis evidence={base.fields.target}/></div>
        <div><dt>下行参考价</dt><dd>{price(params.downside)}</dd><Basis evidence={base.fields.downside}/></div>
        <div><dt>止损观察价</dt><dd>{price(params.stop)}</dd><Basis evidence={base.fields.stop}/></div>
      </dl>
      {base.invalidation && <p className="sr-meta">{base.invalidation}</p>}
      <CalculationSteps params={params} result={result} />
    </details>}
  </section>
}
function CalculationSteps({ params, result }: { params: ValueParams; result: ReturnType<typeof calculate> }) {
  const { entry, target, downside, win, cost } = params
  const { gains, loss, basic, weighted, netEV, netWeighted, scenarios, breakeven, lose } = result
  const hasTwoOutcomeResult = !result.sideways && netEV != null
  return <section className="sr-value-calculation" aria-label="值博率计算过程">
    <h3>计算过程</h3>
    <dl className="sr-value-steps">
      <div><dt>上涨空间</dt><dd>{gains == null ? "（目标价 − 买入价）÷ 买入价"
        : `(${price(target)} − ${price(entry)}) ÷ ${price(entry)} ≈ ${pct(gains)}`}</dd></div>
      <div><dt>下行损失</dt><dd>{loss == null ? "（买入价 − 下行参考价）÷ 买入价"
        : `(${price(entry)} − ${price(downside)}) ÷ ${price(entry)} ≈ ${pct(loss)}`}</dd></div>
      <div><dt>基础值博率</dt><dd>{basic == null ? "上涨空间 ÷ 下行损失"
        : `${pct(gains)} ÷ ${pct(loss)} ≈ ${times(basic)}`}</dd></div>
      {weighted != null && <div><dt>成本前加权值博率</dt>
        <dd>{`[${pct(win)} × ${pct(gains)}] ÷ [${pct(lose)} × ${pct(loss)}] ≈ ${times(weighted)}`}</dd></div>}
      {hasTwoOutcomeResult && <>
        <div><dt>净加权值博率</dt><dd>{netWeighted == null ? "加权下行损失为零时留空"
          : `[${pct(win)} × (${pct(gains)} − ${pct(cost)})] ÷ [${pct(lose)} × (${pct(loss)} + ${pct(cost)})] ≈ ${times(netWeighted)}`}</dd></div>
        <div><dt>净期望收益</dt><dd>{`${pct(win)} × ${pct(gains)} − ${pct(lose)} × ${pct(loss)} − ${pct(cost)} ≈ ${pct(netEV)}`}</dd>
          <dd className="sr-meta">{expectationInYuan(netEV)}</dd></div>
      </>}
      {breakeven != null && <div><dt>两情景理论保本胜率</dt>
        <dd>{`(${pct(loss)} + ${pct(cost)}) ÷ (${pct(gains)} + ${pct(loss)}) ≈ ${pct(breakeven)}`}</dd></div>}
    </dl>
    {scenarios.length > 0 && <div className="sr-value-table">
      <table><thead><tr><th>情景</th><th>退出价</th><th>概率</th><th>成本</th><th>净收益</th><th>概率 × 净收益</th></tr></thead>
        <tbody>{scenarios.map(row => <tr key={row.label}><th scope="row">{row.label}</th><td>{price(row.exit)}</td>
          <td>{pct(row.chance)}</td><td>{pct(row.fees)}</td><td>{pct(row.net)}</td><td>{pct(row.contribution)}</td></tr>)}</tbody></table>
      <p className="sr-meta">各情景净收益 =（退出价 − 买入价）÷ 买入价 − 该情景成本</p>
      <p>各情景贡献相加 ≈ <strong>{pct(netEV)}</strong> 净期望收益</p>
      <p>正贡献合计 ÷ 负贡献绝对值合计 ≈ <strong><OddsAmount value={netWeighted}/></strong> 净加权值博率</p>
    </div>}
  </section>
}

export function ValueWorkbench({ data, symbol, period, asOf, live, minimum=defaultNetOdds }: {
  data: ValueData; symbol: string; period: string; asOf: string; live: boolean; minimum?: number
}) {
  const key = `stock-value-plan:${symbol}:${period}`
  const [saved, setSaved] = useState(() => savedPlans(key))
  const [edits, setEdits] = useState<Manual>(saved)
  const [scenario, setScenario] = useState<PlanKey>("base")
  const [usingLocal,setUsingLocal] = useState(false)
  const [holding, setHolding] = useState("new")
  const [message, setMessage] = useState("")
  const plan = usingLocal ? data.localPlans?.[scenario] : data.plans[scenario]
  const original = { ...referenceParams(plan, horizons[period as keyof typeof horizons]?.days), minimum }
  const selected = edits[scenario]
  const overrides = selected?.values || {}
  const params: ValueParams = { ...original }
  for (const [name, value] of Object.entries(overrides)) if (value != null) params[name as keyof ValueParams] = value
  else delete params[name as keyof ValueParams]
  const changedHorizon = has(overrides,"days") && params.days !== original.days
  if (changedHorizon) for (const field of ["target", "target2", "downside", "stop", "flatExit"] as const) {
    if (!has(overrides,field)) delete params[field]
  }
  const computed = calculate(params)
  const bars = data.history?.bars
  const touches = useMemo(() => bars && data.sameBasis ? historicalTouches(bars, params) : undefined,
    [bars, data.sameBasis, params.entry, params.target, params.stop, params.days])
  const activity = useMemo(() => bars ? marketActivity(bars) : undefined, [bars])
  const financial = data.fundamentals?.fields
  const asset = financial?.assets, debt = financial?.liabilities
  const debtRatio = isNumber(asset) && asset > 0 && isNumber(debt) && debt >= 0 ? debt / asset : undefined
  const marketTooHigh = activity && activity.rsi >= 70 && activity.deviation >= .07
  const axisLimit = (k: number): [string,number|undefined] => {
    const item=computed.limits.find(row=>row.k===k)
    return item?.net!=null ? [`${k} 倍净赔率`,item.net] : [`${k} 倍基础赔率`,item?.base]
  }
  const amount = isNumber(params.capital) && params.capital > 0 && computed.riskPosition != null
    ? computed.riskPosition * params.capital : undefined
  const atrStop = activity && data.sameBasis && isNumber(params.entry) && params.entry > 2 * activity.atr
    ? params.entry - 2 * activity.atr : undefined
  const update = (name: keyof ValueParams, value: number | null) => {
    setMessage("")
    setEdits({ ...edits, [scenario]: { ...selected, values: {...overrides,[name]:value} } })
  }
  const restore = (name?: keyof ValueParams) => {
    const values = {...overrides}
    if (name) delete values[name]
    setEdits({...edits,[scenario]:{values:name ? values : {}}})
    setMessage("已恢复参考值。需要保留时请保存方案。")
  }
  const save = () => {
    const next = {...saved,[scenario]:{values:{...overrides},asOf,savedAt:new Date().toISOString(),
      result:{basic:computed.basic,weighted:computed.weighted,net:computed.netWeighted,netEV:computed.netEV},
      quote:{price:data.price,time:data.priceTime}}}
    try {
      localStorage.setItem(key, JSON.stringify(next))
      setSaved(next)
      setEdits({...edits,[scenario]:next[scenario]})
      setMessage("已保存本次人工参数、行情参考和计算摘要。")
    } catch { setMessage("本机存储不可用，当前编辑仍保留在窗口中。") }
  }
  const parameterTable = (primary: boolean) => <table>
    <thead><tr><th>参数</th><th>参考值与依据</th><th>当前采用</th></tr></thead>
    <tbody>{fields.filter(([name]) => primaryFields.has(name) === primary).map(([name,label,scale=1]) => {
      const changed = has(overrides, name)
      return <tr key={name}><th scope="row">{label}{scale === 100 ? " (%)" : ""}</th>
        <td>{format(original[name],scale)}{has(neutralOdds, name)
          ? <small>固定参考情景</small> : <Basis evidence={plan?.fields[name]} />}</td><td>
          <input aria-label={scale === 100 ? `${label}（%）` : label} className="sr-field" type="number" step="any"
            value={isNumber(params[name]) ? String(Number((params[name] * scale).toPrecision(12))) : ""}
            onChange={event => update(name, event.target.value === "" || !isNumber(event.target.valueAsNumber)
              ? null : event.target.valueAsNumber / scale)} />
          {name === "lose" && params.lose == null && computed.lose != null && <small>自动取余 {pct(computed.lose)}</small>}
          {changed && <button className="sr-button sr-restore-field" type="button" onClick={() => restore(name)}>恢复参考值</button>}
        </td></tr>
    })}</tbody>
  </table>
  return <div className="sr-value">
    <div className="sr-heading"><h2>值博率工作台</h2><span>{symbol} · {price(data.price)}{data.priceTime && ` · ${data.priceTime}`}</span></div>
    <div className="sr-segments" aria-label="交易方案">
      {(Object.entries(planLabels) as [PlanKey,string][]).map(([id,label]) => <button key={id} type="button"
        aria-pressed={scenario === id} onClick={() => { setScenario(id); setMessage("") }}>{label}</button>)}
    </div>
    {data.localPlans?.base && data.plans.base?.source !== data.localPlans.base.source &&
      <label>参考来源 <select className="sr-field" value={usingLocal?"local":"ai"} onChange={e=>setUsingLocal(e.target.value==="local")}>
        <option value="ai">AI 专家参考</option><option value="local">本地规则参考</option>
      </select></label>}
    <p className="sr-meta">{plan?.source || "可填写人工假设"}{plan?.entryRange && ` · 参考区间 ${plan.entryRange.map(price).join(" – ")}`}</p>
    <p>按当前采用的买入价 {price(params.entry)} 测算。基准情景涨跌各 50%。修改「当前采用」的参数后立即重算。</p>
    {period === "intraday" && <>
      <label>持仓状态 <select className="sr-field" value={holding} onChange={event => setHolding(event.target.value)}>
        <option value="new">空仓或当日新买</option><option value="held">已有可卖持仓</option>
      </select></label>
      <p className="sr-meta">{!live ? "缺少有效实时分钟行情，盘中执行点留空。" : holding === "new"
        ? "普通 A 股当日新买股份受 T+1 约束，目标和止损均为观察参考。"
        : "仅按实际可卖数量核对盘中止盈与风险条件。"} </p>
    </>}
    <div className="sr-value-editor">
      <section className="sr-value-table" aria-label="人工调整参数">
        <h3>人工调整参数</h3>
        {parameterTable(true)}
        <details><summary>周期、仓位和手动情景</summary>{parameterTable(false)}</details>
        <div className="sr-actions"><button className="sr-button" onClick={() => restore()}>全部恢复参考值</button>
          <button className="sr-primary" onClick={save}>保存人工方案</button><span role="status">{message}</span></div>
      </section>
      <div>
        <CalculationSteps params={params} result={computed} />
        <section className="sr-value-reminders" aria-label="计算提醒">
          <h3>计算提醒</h3>
          {saved[scenario]?.asOf && saved[scenario]?.asOf !== asOf &&
            <p className="sr-value-warn">当前沿用已保存的人工参数，请对照本次行情复核。</p>}
          {changedHorizon && <p className="sr-value-warn">持有周期已变更，请补全新周期的价位。</p>}
          {computed.errors.map(error => <p className="sr-value-warn" key={error}>{error}</p>)}
          {computed.basic == null && (params.target == null || params.downside == null) &&
            <p>补齐买入价、第一目标价和下行风险参考价后，才会显示基础值博率。</p>}
          {computed.basic != null && !computed.hasProbability &&
            <p>补齐概率后才会显示加权值博率和净期望。只有涨跌两种情景时，留空下跌概率可自动取余。</p>}
          {computed.basic != null && params.cost == null && computed.netEV == null &&
            <p>请填写综合交易成本率。多情景计算也可分别填写各情景的成本率。</p>}
          {computed.netEV != null && computed.netEV <= 0 && <p className="sr-value-warn">当前参数下净期望收益为 {pct(computed.netEV)}，请核对目标价、下行参考价与交易成本。</p>}
          {!computed.sideways && computed.gains != null && params.cost != null && computed.gains <= params.cost &&
            <p className="sr-value-warn">上涨情景的收益不足以覆盖当前交易成本。</p>}
          <p className="sr-meta">下行参考价用于计算，实际止损成交受跳空和流动性影响。</p>
        </section>
      </div>
    </div>
    <PriceAxis data={[["下行参考",params.downside],["执行止损",params.stop],axisLimit(params.minimum ?? minimum),
      ["行情参考价",data.price],["第一目标",params.target],["第二目标",params.target2]]} />
    <section className="sr-value-table"><h3>买入价格上限</h3>
      <table><thead><tr><th>要求倍数</th><th>基础赔率</th><th>成本前加权</th><th>成本后加权</th></tr></thead>
        <tbody>{computed.limits.map(item => <tr key={item.k}><th>{times(item.k)}</th><td>{price(item.base)}</td>
          <td>{price(item.weighted)}</td><td>{price(item.net)}</td></tr>)}</tbody></table>
      <p className="sr-meta">{computed.sideways ? "此反推采用两结果假设，横盘方案请参照净期望及价格敏感性。"
        : "上限按 0.01 元向下取整。缺少必要依据或没有高于下行风险价的有效区间时留空。"}</p>
    </section>
    {(plan?.trigger || plan?.invalidation) && <details><summary>方案触发与失效条件</summary>
      {plan.trigger && <p>{plan.trigger}</p>}{plan.invalidation && <p>{plan.invalidation}</p>}
    </details>}
    <details className="sr-value-table"><summary>价格敏感性</summary>
      {isNumber(params.entry) && params.entry > 0 && <table>
        <thead><tr><th>买入价</th><th>基础值博率</th><th>净加权值博率</th><th>净期望</th></tr></thead>
        <tbody>{[-.06,-.03,0,.03,.06].map(change => {
          const entry = Math.round((params.entry ?? 0) * (1+change)*100)/100
          const row = calculate({...params,entry})
          return <tr key={change}><th>{price(entry)}</th><td>{times(row.basic)}</td><td>{times(row.netWeighted)}</td><td>{pct(row.netEV)}</td></tr>
        })}</tbody></table>}
      {isNumber(params.target) && isNumber(params.downside) && <table><thead>
        <tr><th>目标 / 下行变动</th><th>目标价</th><th>下行价</th><th>下行损失</th><th>净期望</th></tr>
        </thead><tbody>{[-.03,0,.03].map(delta => {
          const target = (params.target ?? 0)*(1+delta), downside = (params.downside ?? 0)*(1-delta)
          const row = calculate({...params,target,downside})
          return <tr key={delta}><th>{pct(delta)}</th><td>{price(target)}</td><td>{price(downside)}</td>
            <td>{pct(row.loss)}</td><td>{pct(row.netEV)}</td></tr>
        })}</tbody></table>}
    </details>
    <details><summary>历史价格位置与估值依据</summary><History data={data} /></details>
    <details><summary>估值与分红质量</summary>
      {financial ? <>
        <p>最新数据快照 · PE（TTM）{times(isNumber(financial.pe) ? financial.pe : undefined)} · PB {times(isNumber(financial.pb) ? financial.pb : undefined)}
          {isNumber(financial.turnover) && ` · 当次换手率 ${format(financial.turnover)}%`}</p>
        {financial.period && <p>报告期 {financial.period} · 资产负债率 {pct(debtRatio)} · 经营净现金流 {format(financial.cashFromOps)}（按源表）</p>}
        <p className="sr-meta">{data.fundamentals?.source} · 行情快照 {data.fundamentals?.asOf}</p>
      </> : <p className="sr-meta">本次没有取得可核对的估值或财报原始记录。基本面分析见专家报告。</p>}
      <p className="sr-meta">现金分红、支付率、经营和自由现金流覆盖倍数、连续分红及稳定性缺少可核对的同口径分红序列。</p>
    </details>
    <details><summary>历史触及率、行情热度与风险</summary>
      <p>历史目标先触及率 {pct(touches?.success)} · 当前情景上涨权重 {pct(params.win)} · 两情景理论保本 {pct(computed.breakeven)}</p>
      {touches ? <p className="sr-meta">{touches.since || "暂无"} 至 {touches.through || "暂无"} · 相似样本 {touches.n} 个 · 可判定 {touches.usable} 个 ·
        先触目标 {touches.target} · 先触止损 {touches.stop} · 未触及比例 {pct(touches.untargeted)} · 顺序或成交不确定 {touches.uncertain}。
        以当时可见的日线趋势、振幅、价格位置和成交量寻找非重叠样本，次日开盘入场，随后交易日允许退出。
        日线触及率属于历史描述，实际成交还受停牌、涨跌停、跳空及流动性影响。</p>
        : <p className="sr-meta">样本、持有周期或止损价不足，历史触及率留空。</p>}
      {marketTooHigh && activity && <p>截至 {activity.date}，股价高出 20 日均线 {pct(activity.deviation)}，短线偏热。按现价复算剩余空间。</p>}
      {atrStop != null && <p>按近 14 日波动估算，两倍日均真实波幅的下行观察位为 {price(atrStop)}。</p>}
      <p>计划止损加成本与跳空损失 {pct(computed.riskPerShare)} · 风险预算仓位参考 {pct(computed.riskPosition)}
        {amount != null && ` · 账户金额参考 ${price(amount)}`}。</p>
    </details>
    <p className="sr-meta">{plan?.trigger} {plan?.invalidation || "价格、周期或基本面改变后重新研判。"}</p>
  </div>
}
