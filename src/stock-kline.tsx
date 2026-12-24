import { useMemo, useRef, useState } from "react"
import type { MouseEvent as ReactMouseEvent, WheelEvent as ReactWheelEvent } from "react"

type Bar = { time: string; open: number; high: number; low: number; close: number; volume: number }
type Sig = { id: string; kind: string; confirm_date: string; price: number }
type Props = { bars: Bar[]; signals: Sig[]; selectedId?: string; onSelect: (id: string) => void }

const kindColor = (kind: string) => (kind === "buy" ? "#c0392b" : kind === "sell" ? "#1e8449" : "#d99a00")
const RANGES: [string, number][] = [["3月", 65], ["6月", 125], ["1年", 250], ["3年", 750], ["5年", 1250], ["全部", 0]]

function isoWeekKey(day: string) {
  const d = new Date(day + "T00:00:00Z")
  const target = new Date(d.valueOf())
  const dayNr = (d.getUTCDay() + 6) % 7
  target.setUTCDate(target.getUTCDate() - dayNr + 3)
  const firstThursday = new Date(Date.UTC(target.getUTCFullYear(), 0, 4))
  const week = 1 + Math.round(((target.getTime() - firstThursday.getTime()) / 86400000 - 3 + ((firstThursday.getUTCDay() + 6) % 7)) / 7)
  return `${target.getUTCFullYear()}-W${String(week).padStart(2, "0")}`
}

function aggregate(bars: Bar[], period: "day" | "week" | "month"): Bar[] {
  if (period === "day") return bars
  const out: Bar[] = []
  let key = ""
  for (const bar of bars) {
    const k = period === "week" ? isoWeekKey(bar.time) : bar.time.slice(0, 7)
    if (k !== key) {
      out.push({ ...bar })
      key = k
    } else {
      const last = out[out.length - 1]
      last.high = Math.max(last.high, bar.high)
      last.low = Math.min(last.low, bar.low)
      last.close = bar.close
      last.volume += bar.volume
      last.time = bar.time
    }
  }
  return out
}

export function KlineChart({ bars, signals, selectedId, onSelect }: Props) {
  const [period, setPeriod] = useState<"day" | "week" | "month">("day")
  const [range, setRange] = useState<number>(250)
  const [hover, setHover] = useState<number | null>(null)
  const drag = useRef<{ x: number; start: number } | null>(null)
  const [offset, setOffset] = useState(0)
  const W = 900
  const H = 360
  const PL = 46
  const PR = 12
  const PT = 16
  const PH = 232
  const VG = 10
  const VH = 62
  const all = useMemo(() => aggregate(bars, period), [bars, period])
  const visible = useMemo(() => {
    const total = all.length
    const count = range <= 0 ? total : Math.min(total, range)
    const maxOffset = Math.max(0, total - count)
    const end = total - Math.max(0, Math.min(offset, maxOffset))
    return { slice: all.slice(Math.max(0, end - count), end), count }
  }, [all, range, offset])
  if (!visible.slice.length) return <div className="v2-muted">暂无K线数据</div>
  const data = visible.slice
  const low = Math.min(...data.map(bar => bar.low))
  const high = Math.max(...data.map(bar => bar.high))
  const span = Math.max(high - low, 1e-6)
  const maxVol = Math.max(...data.map(bar => bar.volume), 1)
  const step = (W - PL - PR) / data.length
  const bodyW = Math.max(1.5, Math.min(9, step * 0.66))
  const xOf = (i: number) => PL + (i + 0.5) * step
  const yOf = (p: number) => PT + (high - p) / span * PH
  const hovered = hover != null ? data[hover] : null
  const signalMarks = signals
    .map(sig => {
      const idx = data.findIndex(bar => period === "day" ? bar.time === sig.confirm_date : (period === "week" ? isoWeekKey(sig.confirm_date) === isoWeekKey(bar.time) : sig.confirm_date.slice(0, 7) === bar.time.slice(0, 7)))
      return idx >= 0 ? { sig, idx } : null
    })
    .filter(Boolean) as { sig: Sig; idx: number }[]
  const onMove = (event: ReactMouseEvent<SVGSVGElement>) => {
    const rect = event.currentTarget.getBoundingClientRect()
    const x = (event.clientX - rect.left) / rect.width * W
    const idx = Math.floor((x - PL) / step)
    setHover(idx >= 0 && idx < data.length ? idx : null)
    if (drag.current) {
      const dx = (event.clientX - drag.current.x) / rect.width * W
      const shift = Math.round(dx / step)
      setOffset(Math.max(0, Math.min(all.length - visible.count, drag.current.start + shift)))
    }
  }
  const onWheel = (event: ReactWheelEvent<SVGSVGElement>) => {
    event.preventDefault()
    setOffset(prev => Math.max(0, Math.min(Math.max(0, all.length - visible.count), prev + (event.deltaY > 0 ? -10 : 10))))
  }
  return <div className="v2-kline">
    <div className="v2-kline-tools">
      {(["day", "week", "month"] as const).map(p => <button key={p} className={period === p ? "v2-subtab v2-subtab-active" : "v2-subtab"} onClick={() => { setPeriod(p); setOffset(0) }}>{p === "day" ? "日K" : p === "week" ? "周K" : "月K"}</button>)}
      <span style={{ marginLeft: 8 }} />
      {RANGES.map(([label, count]) => <button key={label} className={range === count ? "v2-chip v2-chip-active" : "v2-chip"} onClick={() => { setRange(count); setOffset(0) }}>{label}</button>)}
      <span className="v2-muted">共 {bars.length} 根日线 · 当前显示 {data.length} 根{period !== "day" ? "（本地聚合）" : ""} · 滚轮缩放/拖动平移</span>
    </div>
    <svg viewBox={`0 0 ${W} ${H}`} style={{ width: "100%", height: 360, display: "block", userSelect: "none" }} onMouseMove={onMove} onMouseLeave={() => { setHover(null); drag.current = null }} onMouseDown={e => { drag.current = { x: e.clientX, start: offset } }} onMouseUp={() => { drag.current = null }} onWheel={onWheel}>
      {[0, 0.5, 1].map(r => <g key={r}><line x1={PL} x2={W - PR} y1={PT + PH * r} y2={PT + PH * r} stroke="#e5eaf0" /><text x={4} y={PT + PH * r + 4} fontSize={10} fill="#7b8a9a">{(high - span * r).toFixed(2)}</text></g>)}
      <line x1={PL} x2={W - PR} y1={PT + PH + VG} y2={PT + PH + VG} stroke="#cfdae5" />
      <text x={4} y={PT + PH + VG + 10} fontSize={9} fill="#7b8a9a">量</text>
      {data.map((bar, i) => {
        const up = bar.close >= bar.open
        const color = up ? "#c0392b" : "#1e8449"
        const x = xOf(i)
        const yO = yOf(bar.open)
        const yC = yOf(bar.close)
        const top = Math.min(yO, yC)
        const h = Math.max(1, Math.abs(yC - yO))
        const vh = bar.volume / maxVol * VH
        return <g key={bar.time}>
          <line x1={x} x2={x} y1={yOf(bar.high)} y2={yOf(bar.low)} stroke={color} strokeWidth={1} />
          <rect x={x - bodyW / 2} y={top} width={bodyW} height={h} fill={up ? "#fff" : color} stroke={color} strokeWidth={1} />
          <rect x={x - bodyW / 2} y={PT + PH + VG + (VH - vh)} width={bodyW} height={Math.max(0.5, vh)} fill={color} opacity={0.65} />
        </g>
      })}
      {signalMarks.map(({ sig, idx }) => {
        const x = xOf(idx)
        const y = Math.max(PT + 6, Math.min(PT + PH - 4, yOf(sig.price)))
        const active = selectedId === sig.id
        return <g key={sig.id} onClick={event => { event.stopPropagation(); onSelect(sig.id) }} style={{ cursor: "pointer" }}>
          <circle cx={x} cy={y} r={active ? 6 : 4.5} fill={kindColor(sig.kind)} stroke="#fff" strokeWidth={1.5} />
          <title>{`${sig.kind === "buy" ? "买入" : sig.kind === "sell" ? "卖出" : "观察"} ${sig.confirm_date} ${sig.price.toFixed(2)}`}</title>
        </g>
      })}
      {hovered && hover != null && <g pointerEvents="none">
        <line x1={xOf(hover)} x2={xOf(hover)} y1={PT} y2={H - 6} stroke="#9aa8b6" strokeDasharray="3 3" />
        <text x={Math.min(W - 210, xOf(hover) + 6)} y={PT + 12} fontSize={10.5} fill="#27435f">{hovered.time} 开{hovered.open.toFixed(2)} 高{hovered.high.toFixed(2)} 低{hovered.low.toFixed(2)} 收{hovered.close.toFixed(2)} 量{(hovered.volume / 10000).toFixed(1)}万</text>
      </g>}
    </svg>
  </div>
}
