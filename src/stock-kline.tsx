import { useMemo, useRef, useState } from "react"
import type { MouseEvent as ReactMouseEvent, WheelEvent as ReactWheelEvent, PointerEvent as ReactPointerEvent } from "react"

type Bar = { time: string; open: number; high: number; low: number; close: number; volume: number }
type Sig = { id: string; kind: string; confirm_date: string; price: number }
type Props = {
  bars: Bar[]; signals: Sig[]; selectedId?: string; onSelect: (id: string) => void
  onSelectBar?: (date: string) => void
  coverage?: { from?: string | null; through?: string | null; bars?: number; note?: string } | null
}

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

/** V1.0 底部时间区间拖动滑块：可整体拖动窗口，也可拖左右边缘改变显示根数。 */
function RangeBrush({ total, start, end, onChange }: {
  total: number; start: number; end: number; onChange: (start: number, end: number) => void
}) {
  const W = 1200
  const H = 30
  const xOf = (i: number) => i / Math.max(1, total - 1) * W
  const [mode, setMode] = useState<"move" | "left" | "right" | null>(null)
  const origin = useRef({ x: 0, start, end })
  const toIdx = (event: ReactPointerEvent<SVGSVGElement>) => {
    const rect = event.currentTarget.getBoundingClientRect()
    return { px: (event.clientX - rect.left) / rect.width * W, idx: Math.round((event.clientX - rect.left) / rect.width * (total - 1)) }
  }
  const onDown = (event: ReactPointerEvent<SVGSVGElement>) => {
    const { px, idx } = toIdx(event)
    origin.current = { x: px, start, end }
    const edge = Math.max(3, (total - 1) * 0.012)
    if (Math.abs(idx - start) <= edge) setMode("left")
    else if (Math.abs(idx - end) <= edge) setMode("right")
    else if (idx > start && idx < end) setMode("move")
    else {
      const width = end - start
      const s = Math.max(0, Math.min(total - 1 - width, idx - Math.floor(width / 2)))
      setMode("move")
      onChange(s, s + width)
      origin.current = { x: px, start: s, end: s + width }
    }
    event.currentTarget.setPointerCapture(event.pointerId)
  }
  const onMove = (event: ReactPointerEvent<SVGSVGElement>) => {
    if (!mode) return
    const { px } = toIdx(event)
    const delta = Math.round((px - origin.current.x) / W * (total - 1))
    const { start: s0, end: e0 } = origin.current
    if (mode === "move") {
      const width = e0 - s0
      const s = Math.max(0, Math.min(total - 1 - width, s0 + delta))
      onChange(s, s + width)
    } else if (mode === "left") {
      onChange(Math.max(0, Math.min(e0 - 10, s0 + delta)), e0)
    } else {
      onChange(s0, Math.min(total - 1, Math.max(s0 + 10, e0 + delta)))
    }
  }
  return <svg className="v2-brush" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" style={{ width: "100%", height: 30, display: "block", userSelect: "none", touchAction: "none" }}
    onPointerDown={onDown} onPointerMove={onMove} onPointerUp={() => setMode(null)} onPointerCancel={() => setMode(null)}>
    <rect x={0} y={6} width={W} height={18} fill="#eef2f7" rx={4} />
    <rect x={xOf(start)} y={6} width={Math.max(2, xOf(end) - xOf(start))} height={18} fill="#cfe0f0" stroke="#365e87" strokeWidth={1} rx={3} />
    <rect x={xOf(start) - 2} y={4} width={5} height={22} fill="#365e87" rx={2} />
    <rect x={xOf(end) - 2} y={4} width={5} height={22} fill="#365e87" rx={2} />
  </svg>
}

export function KlineChart({ bars, signals, selectedId, onSelect, onSelectBar, coverage }: Props) {
  const [period, setPeriod] = useState<"day" | "week" | "month">("day")
  const [range, setRange] = useState<number>(250)
  const [hover, setHover] = useState<number | null>(null)
  const drag = useRef<{ x: number; start: number } | null>(null)
  const dragMoved = useRef(false)
  const [offset, setOffset] = useState(0)
  const W = 1200
  const H = 420
  const PL = 46
  const PR = 12
  const PT = 16
  const PH = 272
  const VG = 10
  const VH = 72
  const all = useMemo(() => aggregate(bars, period), [bars, period])
  const visible = useMemo(() => {
    const total = all.length
    const count = range <= 0 ? total : Math.min(total, range)
    const maxOffset = Math.max(0, total - count)
    const end = total - Math.max(0, Math.min(offset, maxOffset))
    return { slice: all.slice(Math.max(0, end - count), end), count, start: Math.max(0, end - count), end }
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
  const signalMarks = (() => {
    const hits = signals
      .map(sig => {
        const idx = data.findIndex(bar => period === "day" ? bar.time === sig.confirm_date : (period === "week" ? isoWeekKey(sig.confirm_date) === isoWeekKey(bar.time) : sig.confirm_date.slice(0, 7) === bar.time.slice(0, 7)))
        return idx >= 0 ? { sig, idx } : null
      })
      .filter(Boolean) as { sig: Sig; idx: number }[]
    // 同一根K线（含相邻一根）上的标签做垂直避让，方向按信号类型优先，不靠颜色区分。
    const placed: { x: number; y: number }[] = []
    return hits.map(({ sig, idx }) => {
      const x = xOf(idx)
      const base = Math.max(PT + 8, Math.min(PT + PH - 8, yOf(sig.price)))
      const preferUp = sig.kind === "sell"
      const label = sig.kind === "buy" ? "B" : sig.kind === "sell" ? "S" : "观察"
      let y = base + (preferUp ? -16 : 16)
      for (let guard = 0; guard < 12; guard += 1) {
        const clash = placed.some(p => Math.abs(p.x - x) < (label === "观察" ? 34 : 20) && Math.abs(p.y - y) < 15)
        if (!clash) break
        y += preferUp ? -15 : 15
      }
      y = Math.max(PT + 10, Math.min(PT + PH - 8, y))
      placed.push({ x, y })
      return { sig, idx, x, y, base, label }
    })
  })()
  const onMove = (event: ReactMouseEvent<SVGSVGElement>) => {
    const rect = event.currentTarget.getBoundingClientRect()
    const x = (event.clientX - rect.left) / rect.width * W
    const idx = Math.floor((x - PL) / step)
    setHover(idx >= 0 && idx < data.length ? idx : null)
    if (drag.current) {
      const dx = (event.clientX - drag.current.x) / rect.width * W
      if (Math.abs(dx) > 3) dragMoved.current = true
      const shift = Math.round(dx / step)
      setOffset(Math.max(0, Math.min(all.length - visible.count, drag.current.start + shift)))
    }
  }
  const onBarClick = (event: ReactMouseEvent<SVGSVGElement>) => {
    if (!onSelectBar || dragMoved.current) return
    const rect = event.currentTarget.getBoundingClientRect()
    const x = (event.clientX - rect.left) / rect.width * W
    const idx = Math.floor((x - PL) / step)
    if (idx >= 0 && idx < data.length) onSelectBar(data[idx].time)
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
      <span className="v2-muted">共 {bars.length} 根前复权日线 · 当前显示 {data.length} 根{period !== "day" ? "（本地聚合）" : ""} · 滚轮缩放/拖动平移</span>
      <span className="v2-signal-legend"><b className="v2-tag-b">B</b> 买点（下方） <b className="v2-tag-s">S</b> 卖点（上方） <b className="v2-tag-o">观察</b> 观察信号</span>
      <span className="v2-muted">以上为 V4 量化研究信号，不是尚未恢复的原始 B/S/观察算法，也不构成买卖建议</span>
    </div>
    <div className="v2-kline-meta">
      <span>当前区间 <b>{data[0]?.time}</b> 至 <b>{data[data.length - 1]?.time}</b> · {data.length} 根</span>
      <span>实际历史覆盖 <b>{coverage?.from ?? "—"}</b> 至 <b>{coverage?.through ?? "—"}</b> · {coverage?.bars ?? bars.length} 根前复权日线{coverage?.note ? `（${coverage.note}）` : "（本地缓存，非上市以来完整）"}</span>
      <span className="v2-muted">点击日 K 查看对应日期分时走势</span>
    </div>
    <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="xMidYMid meet" style={{ width: "100%", height: "auto", display: "block", userSelect: "none" }} onMouseMove={onMove} onMouseLeave={() => { setHover(null); drag.current = null }} onMouseDown={e => { dragMoved.current = false; drag.current = { x: e.clientX, start: offset } }} onMouseUp={() => { drag.current = null }} onClick={onBarClick} onWheel={onWheel}>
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
      {signalMarks.map(({ sig, x, y, base, label }) => {
        const active = selectedId === sig.id
        const color = kindColor(sig.kind)
        const w = label === "观察" ? 30 : 16
        return <g key={sig.id} onClick={event => { event.stopPropagation(); onSelect(sig.id) }} style={{ cursor: "pointer" }}>
          <line x1={x} x2={x} y1={base} y2={y} stroke={color} strokeWidth={0.9} strokeDasharray="2 2" opacity={0.75} />
          <circle cx={x} cy={base} r={active ? 3.6 : 2.2} fill={color} stroke="#fff" strokeWidth={1} />
          <rect x={x - w / 2} y={y - 8} width={w} height={16} rx={4} fill={active ? color : "#fff"} stroke={color} strokeWidth={active ? 1.6 : 1.2} />
          <text x={x} y={y + 3.6} fontSize={label === "观察" ? 10 : 11} fontWeight={700} textAnchor="middle" fill={active ? "#fff" : color}>{label}</text>
          <title>{`${sig.kind === "buy" ? "买点 B" : sig.kind === "sell" ? "卖点 S" : "观察"} · ${sig.confirm_date} · 前复权收盘 ${sig.price.toFixed(2)} · 点击查看信号详情`}</title>
        </g>
      })}
      {Array.from({ length: 6 }, (_, k) => {
        const idx = Math.round(k / 5 * (data.length - 1))
        return <text key={k} x={xOf(idx)} y={H - 8} fontSize={10} fill="#7b8a9a" textAnchor={k === 0 ? "start" : k === 5 ? "end" : "middle"}>{data[idx]?.time}</text>
      })}
      {hovered && hover != null && <g pointerEvents="none">
        <line x1={xOf(hover)} x2={xOf(hover)} y1={PT} y2={H - 6} stroke="#9aa8b6" strokeDasharray="3 3" />
        <text x={Math.min(W - 210, xOf(hover) + 6)} y={PT + 12} fontSize={10.5} fill="#27435f">{hovered.time} 开{hovered.open.toFixed(2)} 高{hovered.high.toFixed(2)} 低{hovered.low.toFixed(2)} 收{hovered.close.toFixed(2)} 量{(hovered.volume / 10000).toFixed(1)}万手</text>
      </g>}
    </svg>
    <div className="v2-brush-wrap">
      <span className="v2-muted">时间区间滑块（拖动窗口或左右边缘）</span>
      <RangeBrush total={all.length} start={visible.start} end={Math.max(visible.start, visible.end - 1)}
        onChange={(s, e) => { setRange(Math.max(10, e - s + 1)); setOffset(Math.max(0, all.length - 1 - e)) }} />
    </div>
  </div>
}

type MinutePoint = { time: string; price: number; avg: number; volume: number; amount: number }
// V1.0 完整交易时段坐标：上午 09:30–11:30 → 0–120，下午 13:00–15:00 → 121–241。
const minuteSlot = (time: string) => {
  const [hh, mm] = time.split(":").map(Number)
  const mins = hh * 60 + mm
  if (mins >= 570 && mins <= 690) return mins - 570
  if (mins >= 780 && mins <= 900) return mins - 659
  return -1
}
const SESSION_TICKS: [number, string][] = [[0, "09:30"], [60, "10:30"], [120, "11:30 / 13:00"], [181, "14:00"], [241, "15:00"]]
export function IntradayChart({ data }: { data?: { available?: boolean; name?: string; date?: string; prevClose?: number | null; lastPrice?: number | null; updatedAt?: string; points?: MinutePoint[]; cached?: boolean; note?: string } }) {
  const [hover, setHover] = useState<number | null>(null)
  const pts = data?.points ?? []
  if (!data || !data.available || !pts.length) return <div className="v2-muted">{data?.note ?? "暂无分时数据（非交易日可手动刷新获取最近交易日分时）"}</div>
  const W = 700, H = 300, PL = 46, PR = 12, PT = 18, PH = 190, VG = 10, VH = 48
  const prev = data.prevClose ?? pts[0].price
  const maxDev = Math.max(...pts.map(p => Math.abs(p.price - prev)), Math.abs(pts[0].avg - prev), prev * 0.01)
  const lo = prev - maxDev * 1.05, hi = prev + maxDev * 1.05
  const maxVol = Math.max(...pts.map(p => p.volume), 1)
  const x = (slot: number) => PL + slot / 241 * (W - PL - PR)
  const slotOf = (p: MinutePoint) => Math.max(0, minuteSlot(p.time))
  const y = (p: number) => PT + (hi - p) / (hi - lo) * PH
  const path = pts.map((p, i) => `${i ? "L" : "M"}${x(slotOf(p)).toFixed(1)},${y(p.price).toFixed(1)}`).join(" ")
  const avgPath = pts.map((p, i) => `${i ? "L" : "M"}${x(slotOf(p)).toFixed(1)},${y(p.avg).toFixed(1)}`).join(" ")
  const last = pts[pts.length - 1]
  const hp = hover != null ? pts[hover] : null
  return <div className="v2-kline">
    <div className="v2-kline-tools">
      <span className="v2-muted">{data.date} 分时 · 昨收 {prev.toFixed(2)} · 最新 {data.lastPrice?.toFixed(2) ?? last.price.toFixed(2)} · 更新时间 {data.updatedAt || "—"}{data.cached ? "（缓存）" : ""}</span>
    </div>
    <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="xMidYMid meet" style={{ width: "100%", height: "auto", display: "block", userSelect: "none" }} onMouseMove={e => { const r = e.currentTarget.getBoundingClientRect(); const px = (e.clientX - r.left) / r.width * W; const slot = Math.max(0, Math.min(241, Math.round((px - PL) / (W - PL - PR) * 241))); let best = 0, bd = Infinity; pts.forEach((p, i) => { const d = Math.abs(slotOf(p) - slot); if (d < bd) { bd = d; best = i } }); setHover(best) }} onMouseLeave={() => setHover(null)}>
      {[hi, prev, lo].map(p => <g key={p}><line x1={PL} x2={W - PR} y1={y(p)} y2={y(p)} stroke={p === prev ? "#9aa8b6" : "#e5eaf0"} strokeDasharray={p === prev ? "4 4" : undefined} /><text x={4} y={y(p) + 4} fontSize={10} fill={p === prev ? "#5b6b7c" : "#7b8a9a"}>{p.toFixed(2)}</text></g>)}
      <text x={W - PR - 4} y={y(prev) - 4} fontSize={10} fill="#5b6b7c" textAnchor="end">昨收 {prev.toFixed(2)}</text>
      <line x1={PL} x2={W - PR} y1={PT + PH + VG} y2={PT + PH + VG} stroke="#cfdae5" />
      <path d={`${path} L${x(slotOf(last))},${PT + PH} L${PL},${PT + PH} Z`} fill="#365e87" opacity={0.08} />
      <path d={path} fill="none" stroke="#365e87" strokeWidth={1.5} />
      <path d={avgPath} fill="none" stroke="#d99a00" strokeWidth={1.2} />
      {pts.map((p, i) => { const up = p.price >= (i ? pts[i - 1].price : prev); const h = p.volume / maxVol * VH; return <rect key={p.time} x={x(slotOf(p)) - 0.8} y={PT + PH + VG + VH - h} width={1.8} height={Math.max(0.3, h)} fill={up ? "#c0392b" : "#1e8449"} opacity={0.7} /> })}
      {SESSION_TICKS.map(([slot, label]) => <text key={label} x={x(slot)} y={H - 6} fontSize={10} fill="#7b8a9a" textAnchor="middle">{label}</text>)}
      <text x={W - 70} y={PT + 12} fontSize={10} fill="#365e87">价格</text><text x={W - 70} y={PT + 26} fontSize={10} fill="#d99a00">均价</text>
      {hp && <g pointerEvents="none"><line x1={x(slotOf(hp))} x2={x(slotOf(hp))} y1={PT} y2={H - 20} stroke="#9aa8b6" strokeDasharray="3 3" /><text x={Math.min(W - 260, x(slotOf(hp)) + 6)} y={PT + 12} fontSize={10.5} fill="#27435f">{hp.time} 价 {hp.price.toFixed(2)} 均 {hp.avg.toFixed(2)} 较昨收 {((hp.price / prev - 1) * 100).toFixed(2)}% 量 {hp.volume.toFixed(0)} 手</text></g>}
    </svg>
  </div>
}
