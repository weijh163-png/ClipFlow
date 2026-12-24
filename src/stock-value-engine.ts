export type Bar = { time: string; open: number; high: number; low: number; close: number; volume: number }
export type ClosePosition = { price: number; from: string; through: string; samples: number; below: number; equal: number; percentile: number }
export type ValueHistory = { bars: Bar[]; from: string; through: string; source: string; adjustment: string; issue?: string; listed?: string; fullCoverage?: boolean; position?: ClosePosition }
export const horizons = {
  intraday: { label: "当日买卖点", days: 0 },
  ultra: { label: "超短线 1–3 个交易日", days: 3 },
  shortTrade: { label: "短线 3–10 个交易日", days: 10 },
  swingTrade: { label: "波段 10–30 个交易日", days: 20 },
  midTrade: { label: "中期 1–3 个月", days: 42 },
  longTrade: { label: "长期 6–12 个月", days: 180 },
} as const
export type Horizon = keyof typeof horizons
export type ValueParams = {
  entry?: number; target?: number; target2?: number; downside?: number; stop?: number
  win?: number; lose?: number; flat?: number; flatExit?: number
  cost?: number; winCost?: number; loseCost?: number; flatCost?: number
  minimum?: number; days?: number; capital?: number; riskBudget?: number; positionCap?: number
  gap?: number; expectedAnnual?: number; expectedDrawdown?: number
}
export type Evidence = {
  value?: number; reason: string; evidence: string; source: string; asOf: string
  confidence: string; estimationType: string; invalidationCondition: string; range?: [number, number]
}
export type PlanKey = "conservative" | "base" | "optimistic"
export type ValuePlan = {
  fields: Partial<Record<keyof ValueParams, Evidence>>
  trigger?: string; invalidation?: string; entryRange?: [number, number]; source: string
}
export type ValueData = {
  history?: ValueHistory; historyIssue?: string; price?: number; priceTime?: string; priceIssue?: string
  closePosition?: ClosePosition
  sameBasis?: boolean; plans: Partial<Record<PlanKey, ValuePlan>>
  localPlans?: Partial<Record<PlanKey, ValuePlan>>
  fundamentals?: { asOf: string; source: string; fields: Record<string, number | string | null> }
}

export const neutralOdds = { win: .5, lose: .5, flat: 0 } as const
export const defaultNetOdds = 2

export function referenceParams(plan?: ValuePlan, days?: number): ValueParams {
  const fields = Object.fromEntries(Object.entries(plan?.fields ?? {}).map(([name, field]) => [name, field.value]))
  return { cost: .002, minimum: defaultNetOdds, days, ...fields, ...neutralOdds }
}

export const isNumber = (x: unknown): x is number => typeof x === "number" && Number.isFinite(x)
const positive = (x: unknown): x is number => isNumber(x) && x > 0
const probability = (x: unknown): x is number => isNumber(x) && x >= 0 && x <= 1
const ratio = (a: number, b: number) => b > 0 && Number.isFinite(a / b) ? a / b : undefined
const mean = (values: number[]) => values.reduce((sum, value) => sum + value, 0) / values.length
const EPS = 1e-8

export function calculate(p: ValueParams) {
  const { entry: e, target: t, downside: s, stop, win, flat, flatExit, cost, minimum } = p
  const lose = p.lose ?? (probability(win) && (flat == null || flat === 0) ? 1 - win : undefined)
  const gains = positive(e) && positive(t) && t > e ? (t - e) / e : undefined
  const loss = positive(e) && positive(s) && s < e ? (e - s) / e : undefined
  const stopped = positive(e) && positive(stop) && stop < e ? (e - stop) / e : undefined
  const validCost = probability(cost) && cost < 1
  const basic = gains != null && loss != null ? ratio(gains, loss) : undefined
  const netBasic = gains != null && loss != null && validCost ? ratio(gains - cost, loss + cost) : undefined
  const sideways = probability(flat) && flat > 0
  const hasProbability = probability(win) && probability(lose) && (flat == null || probability(flat))
    && Math.abs(win + lose + (flat ?? 0) - 1) < EPS
  const paired = hasProbability && !sideways && gains != null && loss != null ? { win, lose, gains, loss } : undefined
  const weighted = paired ? ratio(paired.win * paired.gains, paired.lose * paired.loss) : undefined
  const grossEV = paired ? paired.win * paired.gains - paired.lose * paired.loss : undefined
  const breakeven = !sideways && gains != null && loss != null && validCost ? (loss + cost) / (gains + loss) : undefined
  const recover = loss != null && loss < 1 ? loss / (1 - loss) : undefined
  const pairedEV = grossEV != null && validCost ? grossEV - cost : undefined
  const pairedNetRatio = paired && validCost
    ? ratio(paired.win * (paired.gains - cost), paired.lose * (paired.loss + cost)) : undefined
  const scenarios = hasProbability && sideways && positive(e) && gains != null && loss != null
    ? ([["上涨", t, win, p.winCost], ["下跌", s, lose, p.loseCost], ["横盘或未达目标", flatExit, flat, p.flatCost]] as const)
      .map(([label, exit, chance, ownCost]) => {
        const fees = ownCost ?? cost
        const net = positive(exit) && probability(fees) && fees < 1 ? (exit - e) / e - fees : undefined
        const contribution = net != null ? chance * net : undefined
        return { label, exit, chance, fees, net, contribution }
      }) : []
  const contributions = scenarios.map(row => row.contribution)
  const weightedScenarios = contributions.every(isNumber) ? contributions : []
  const netEV = sideways ? weightedScenarios.length ? weightedScenarios.reduce((a, b) => a + b, 0) : undefined : pairedEV
  const netWeighted = sideways ? weightedScenarios.length
    ? ratio(weightedScenarios.reduce((sum, val) => sum + Math.max(0, val), 0),
      weightedScenarios.reduce((sum, val) => sum + Math.max(0, -val), 0)) : undefined : pairedNetRatio
  const safety = paired && breakeven != null ? paired.win - breakeven : undefined
  const quarterKelly = paired && positive(netBasic) && paired.win > 0 && paired.win < 1
    ? Math.max(0, paired.win - paired.lose / netBasic) * 0.25 : undefined
  const riskPerShare = stopped != null && validCost && probability(p.gap) ? stopped + cost + p.gap : undefined
  const riskPosition = positive(riskPerShare) && probability(p.riskBudget) && probability(p.positionCap)
    ? Math.min(p.positionCap, p.riskBudget / riskPerShare) : undefined
  const longRatio = isNumber(p.expectedAnnual) && probability(p.expectedDrawdown)
    ? ratio(p.expectedAnnual, p.expectedDrawdown) : undefined
  const limits = [...new Set([1, 1.5, 2, 3, 5, ...(positive(minimum) ? [minimum] : [])])].sort((a,b) => a-b).map(k => {
    if (!positive(t) || !positive(s) || s >= t) return { k }
    const roundDown = (price: number) => {
      const cents = Math.floor(price * 100)
      return Number.isSafeInteger(cents) && cents / 100 > s && cents / 100 < t ? cents / 100 : undefined
    }
    // Divide the weights before multiplying so a large custom multiple remains finite.
    const base = roundDown(s + (t - s) / (1 + k))
    if (!hasProbability || sideways || win <= 0 || lose <= 0) return { k, base }
    const share = 1 / (1 + k * (lose / win))
    const equivalent = s + (t - s) * share
    return { k, base, weighted: roundDown(equivalent), net: validCost ? roundDown(equivalent / (1 + cost)) : undefined }
  })
  const errors = [
    !positive(e) ? "请输入有效买入价。" : null,
    t != null && gains == null ? "目标价必须高于买入价。" : null,
    s != null && loss == null ? "下行参考价必须介于零和买入价之间。" : null,
    stop != null && stopped == null ? "执行止损价必须介于零和买入价之间。" : null,
    !hasProbability && [win, lose, flat].some(isNumber) ? "上涨、下跌和横盘概率合计必须为 100%。" : null,
    cost != null && !validCost ? "综合交易成本率须为 0% 至不足 100%。" : null,
    sideways && !positive(flatExit) ? "请为横盘或未达目标情景补充退出价假设。" : null,
  ].filter(Boolean) as string[]
  return { gains, loss, stopped, basic, netBasic, weighted, netWeighted, grossEV, netEV, breakeven, safety,
    recover, quarterKelly, riskPosition, riskPerShare, longRatio, limits, scenarios, hasProbability, sideways, lose, errors }
}

export type PriceAnchors = Pick<ValueParams, "target" | "downside" | "stop" | "cost">

export function assessPrice(anchors: PriceAnchors, entry: number | null | undefined, minimum: number) {
  const params = { ...anchors, entry: positive(entry) ? entry : undefined, minimum, ...neutralOdds }
  const result = calculate(params)
  const ceiling = result.limits.find(item => item.k === minimum)?.net
  const { target, downside, stop } = anchors
  const valid = positive(target) && positive(downside) && downside < target
  const risk = valid ? positive(stop) && downside <= stop && stop < target ? stop : downside : undefined
  const gap = positive(entry) && ceiling != null ? entry - ceiling : undefined
  const state = !valid || !positive(entry) ? "缺价位依据"
    : risk != null && entry <= risk ? "方案失效"
    : entry >= target ? "到目标复核"
    : ceiling == null || (risk != null && ceiling <= risk) ? "无有效买入区"
    : entry > ceiling ? "价高继续等"
    : "价格达标待复核"
  return { params, result, ceiling, risk, gap, state }
}

export type WindowSpec = { label: string; sessions?: number; years?: number; all?: boolean }
export const historyWindows: WindowSpec[] = [
  {label:"20 个交易日",sessions:20}, {label:"60 个交易日",sessions:60}, {label:"120 个交易日",sessions:120},
  ...[1,3,5,10].map(years => ({label:`近 ${years} 年`,years})), {label:"上市以来",all:true},
]
function quantile(sorted: number[], p: number) {
  const index = (sorted.length - 1) * p
  const floor = Math.floor(index)
  return sorted[floor] + (sorted[Math.ceil(index)] - sorted[floor]) * (index - floor)
}
const yearsBefore = (date: string, count: number) => {
  const day = new Date(`${date.slice(0,10)}T00:00:00Z`)
  day.setUTCFullYear(day.getUTCFullYear() - count)
  return Number.isFinite(day.getTime()) ? day.toISOString().slice(0,10) : ""
}

export function historicalPosition(history: ValueHistory, spec: WindowSpec, price?: number) {
  const cutoff = spec.years ? yearsBefore(history.through, spec.years) : ""
  const rows = spec.sessions ? history.bars.slice(-spec.sessions)
    : cutoff ? history.bars.filter(bar => bar.time >= cutoff) : history.bars
  if (!rows.length) return undefined
  const complete = spec.sessions ? rows.length >= spec.sessions
    : spec.all ? history.fullCoverage === true : !!cutoff && history.from <= cutoff
  const closes = rows.map(row => row.close).sort((a, b) => a - b)
  const low = Math.min(...rows.map(row => row.low))
  const high = Math.max(...rows.map(row => row.high))
  const q = [quantile(closes, .2), quantile(closes, .5), quantile(closes, .8)]
  const percentile = positive(price) && (!spec.all || complete) ? closes.reduce((sum, close) =>
    sum + (Math.abs(close - price) < EPS ? .5 : close < price ? 1 : 0), 0) / closes.length : undefined
  const position = positive(price) && high > low ? (price - low) / (high - low) : undefined
  let peak = rows[0].close
  let maxDrawdown = 0
  for (const bar of rows) {
    peak = Math.max(peak, bar.close)
    maxDrawdown = Math.max(maxDrawdown, 1 - bar.close / peak)
  }
  const end = rows[rows.length - 1]
  const years = (Date.parse(end.time) - Date.parse(rows[0].time)) / (365.25 * 86400000)
  const cagr = years >= 1 ? (end.close / rows[0].close) ** (1 / years) - 1 : undefined
  const annualDrawdown = cagr == null ? undefined : ratio(cagr, maxDrawdown)
  return { rows: rows.length, complete, first: rows[0].time, last: end.time, low, high, q, percentile, position,
    maxDrawdown, cagr, annualDrawdown, fromHigh: positive(price) ? price / high - 1 : undefined,
    fromLow: positive(price) ? price / low - 1 : undefined }
}

export function level(value: number) {
  return value <= .2 ? "历史低位" : value <= .4 ? "历史偏低" : value <= .6 ? "历史中位"
    : value <= .8 ? "历史偏高" : "历史高位"
}

export function marketActivity(bars: Bar[]) {
  if (bars.length < 21) return undefined
  let atr = 0, up = 0, down = 0
  for (let i = 1; i < bars.length; i++) {
    const bar = bars[i], last = bars[i - 1].close
    const tr = Math.max(bar.high - bar.low, Math.abs(bar.high - last), Math.abs(bar.low - last))
    const change = bar.close - last
    if (i <= 14) {
      atr += tr / 14
      up += Math.max(change, 0) / 14
      down += Math.max(-change, 0) / 14
    } else {
      atr = (13 * atr + tr) / 14
      up = (13 * up + Math.max(change, 0)) / 14
      down = (13 * down + Math.max(-change, 0)) / 14
    }
  }
  let rising = 0
  for (let i = bars.length - 1; i > 0 && bars[i].close > bars[i - 1].close; i--) rising++
  const last = bars[bars.length - 1]
  const gain = last.close / bars[bars.length - 6].close - 1
  const deviation = last.close / mean(bars.slice(-20).map(bar => bar.close)) - 1
  const volume = bars.slice(-61, -1)
  const volumeRank = volume.reduce((sum, bar) => sum + (bar.volume === last.volume ? .5 : bar.volume < last.volume ? 1 : 0), 0) / volume.length
  const rsi = up + down === 0 ? 50 : 100 * up / (up + down)
  return { atr, rsi, rising, gain, deviation, volumeRank, date: last.time }
}

export function historicalTouches(bars: Bar[], p: ValueParams) {
  if (!positive(p.entry) || !positive(p.target) || !positive(p.stop) || p.target <= p.entry || p.stop >= p.entry
    || !isNumber(p.days) || !Number.isInteger(p.days) || p.days < 1 || p.days > 250 || bars.length < 120) return undefined
  const upside = p.target / p.entry - 1, downside = p.stop / p.entry - 1, days = p.days
  const feature = (index: number) => {
    const last = bars[index]
    const window = bars.slice(index - 19, index + 1)
    const average = mean(window.map(row => row.close))
    const historicalVolume = mean(window.slice(0, -1).map(row => row.volume))
    const position = window.filter(row => row.close < last.close).length / window.length
    return [last.close / bars[index - 5].close - 1, last.close / average - 1,
      mean(window.map(row => (row.high - row.low) / row.close)), position, historicalVolume > 0 ? last.volume / historicalVolume : 1]
  }
  const current = feature(bars.length - 1)
  const candidates: {index:number; distance:number}[] = []
  for (let index = 20; index + days + 1 < bars.length; index++) {
    const scales = [.05, .06, .035, .45, 2]
    const distance = feature(index).reduce((sum, x, i) => sum + ((x - current[i]) / scales[i]) ** 2, 0)
    if (distance <= 2.25) candidates.push({index, distance})
  }
  const indices: number[] = []
  for (const {index} of candidates.sort((a,b) => a.distance - b.distance)) {
    if (indices.length >= 100) break
    if (indices.every(other => Math.abs(index - other) > days + 1)) indices.push(index)
  }
  let target = 0, stop = 0, unresolved = 0, uncertain = 0
  for (const index of indices) {
    const fill = bars[index + 1], signal = bars[index]
    if (fill.volume <= 0 || fill.high === fill.low || Date.parse(fill.time) - Date.parse(signal.time) > 4 * 86400000) {
      uncertain++
      continue
    }
    const upper = fill.open * (1 + upside), lower = fill.open * (1 + downside)
    let outcome = "timeout"
    // Entry is the following open. Ordinary A shares bought then cannot exit that session.
    for (let i = index + 2; i <= index + days + 1; i++) {
      const row = bars[i]
      const profit = row.high >= upper, stopped = row.low <= lower
      if (Date.parse(row.time) - Date.parse(bars[i - 1].time) > 4 * 86400000
        || row.volume <= 0 || (profit || stopped) && (row.high === row.low || row.open >= upper || row.open <= lower || profit && stopped)) {
        outcome = "uncertain"
        break
      }
      if (profit || stopped) { outcome = profit ? "target" : "stop"; break }
    }
    if (outcome === "target") target++
    else if (outcome === "stop") stop++
    else if (outcome === "uncertain") uncertain++
    else unresolved++
  }
  const usable = target + stop + unresolved
  const bound = indices.sort((a,b) => a-b)
  return { n: indices.length, usable, target, stop, uncertain, unresolved,
    success: usable >= 20 ? target / usable : undefined, untargeted: usable ? unresolved / usable : undefined,
    since: bars[bound[0]]?.time, through: bars[bound[bound.length - 1]]?.time }
}
