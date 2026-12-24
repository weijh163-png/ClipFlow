export type Point = { time: string; open: number; close: number; low: number; high: number; volume: number }
export type ChartRange = { days: number } | { from: string; through: string } | { all: true }
export type ChartView = { grain?: string; ranges?: Record<string, ChartRange> }
export type ChartPoint = Point & { from: string; range: [number, number]; ma: number | null; base?: number; change: number | null }
export function chartRangeIndexes(bars: Point[], grain: string, range?: ChartRange) {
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

export function chartPoints(bars: Point[], start: number, end: number, bucketSize: number): ChartPoint[] {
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
    const base = bars[first - 1]?.close
    points.push({ time: close.time, from: open.time, open: open.open, close: close.close,
      low, high, volume, range: [low, high], ma, base, change: percentChange(close.close, base) })
  }
  return points
}

export function sessionMinute(time: string) {
  const minutes = Number(time.slice(11, 13)) * 60 + Number(time.slice(14, 16))
  if (minutes >= 570 && minutes <= 690) return minutes - 570
  if (minutes >= 780 && minutes <= 900) return minutes - 659
  return -1
}


export function percentChange(close: number, base?: number): number | null {
  if (!Number.isFinite(close) || base == null || !Number.isFinite(base) || base <= 0) return null
  return (close - base) / base * 100
}

export function changeLabel(change: number | null) {
  if (change == null) return "—"
  const rounded = Number(change.toFixed(2))
  return (rounded > 0 ? "+" : "") + rounded.toFixed(2) + "%"
}

// Keep the provider's actual minutes. A missing quote must not turn into a synthetic flat line.
export function minuteSessions(bars: Point[], observed: string) {
  const cutoff = observed.slice(0, 16).replace("T", " ")
  const sessions = new Map<string, Point[]>()
  for (const bar of bars) {
    const time = bar.time.slice(0,16).replace("T"," ")
    if (time > cutoff || sessionMinute(time) < 0 || !Number.isFinite(bar.close) || bar.close <= 0) continue
    const day = time.slice(0,10)
    const rows = sessions.get(day) ?? []
    rows.push(time === bar.time ? bar : {...bar,time})
    sessions.set(day,rows)
  }
  return sessions
}

export function sessionPlot(rows: Point[]) {
  const slots = new Map(rows.map(bar => [sessionMinute(bar.time), bar]))
  // Most feeds timestamp the first afternoon candle at 13:01.
  return Array.from({length:242}, (_,minute) => ({minute, ...slots.get(minute)}))
    .filter(point => point.minute !== 121 || point.time)
}

export function sessionBase(day: string, quote: {provider_time?:string; last_close?:number}, rawDays: Point[]) {
  if (day === quote.provider_time?.slice(0,10) && (quote.last_close ?? 0) > 0) return quote.last_close
  const index = rawDays.findIndex(row => row.time.slice(0,10) === day)
  return index > 0 ? rawDays[index - 1].close : undefined
}
