export type Tick = [string, number, number] // HHMM, price, cumulative yuan
export type Basket = { name: string; codes: string[]; index: string; industry: boolean }
export type Tape = {
  dates: string[]; previous: Record<string, string>; groups: Basket[]
  series: Record<string, Record<string, Tick[]>>; shares: Record<string, Record<string, number>>
  warning: string; updated?: string; fresh?: string[]; cached?: boolean
}
export type Rules = { multiple: number; floor: number; consecutive: number }
export const defaults: Rules = { multiple: 5, floor: 1, consecutive: 3 }
const yi = 1e8
export const clock = (s: string) => s.slice(0, 2) + ":" + s.slice(2)
const minute = (t: string) => Number(t.slice(0, 2)) * 60 + Number(t.slice(2))
const byTime = (rows: Tick[] = []) => new Map(rows.map(r => [minute(r[0]), r]))
type Session = ReturnType<typeof byTime>
type Alert = { start: string; time: string; multiple: number; amount: number }
const sum = (a: number[]) => a.reduce((x,y) => x+y, 0)
const mean = (a: number[]) => sum(a) / a.length

function delta(session: Session, m: number) {
  const start = session.get(m - 5), end = session.get(m)
  return start && end ? (end[2] - start[2]) / yi : null
}

export function detect(rows: Tick[], history: Session[], rules: Rules) {
  const current = byTime(rows)
  const alerts: Alert[] = []
  let run = 0, last = -Infinity, tested = 0
  for (const [m, [time]] of current) {
    const amount = delta(current, m)
    const samples = history.map(h => delta(h, m)).filter(x => x != null)
    if (amount == null || samples.length < 2 || mean(samples) <= 0) {
      run = 0
      continue
    }
    tested++
    const multiple = amount / mean(samples)
    if (amount < rules.floor || multiple < rules.multiple) {
      run = 0
      continue
    }
    run = current.has(m - 1) ? run + 1 : 1
    if (run >= rules.consecutive && m - last >= 5) {
      alerts.push({ start: current.get(m - 5)![0], time, multiple, amount })
      last = m
    }
  }
  return { alerts, tested }
}

export function flow(tape: Tape, code: string, day: string) {
  const rows = tape.series[code]?.[day]
  const close = rows?.at(-1)
  const shares = tape.shares[code]
  const previous = tape.previous[day]
  if (close?.[0] !== "1500" || !previous || !shares?.[previous] || !shares[day]) return null
  const change = shares[day] - shares[previous]
  return { change, value: change * close[1] / 10000 }
}

function sessions(tape: Tape, day: string) {
  const days: string[] = []
  while (days.length < 5 && tape.previous[day]) {
    day = tape.previous[day]
    days.push(day)
  }
  return days
}

function analyze(tape: Tape, group: Basket, code: string, day: string, history: string[], rules: Rules) {
  const all = tape.series[code] ?? {}
  const stale = day === tape.dates.at(-1) && !!tape.fresh?.length && !tape.fresh.includes(code)
  const rows = stale ? [] : all[day] ?? []
  const past = history.map(d => byTime(all[d]))
  const cutoff = tape.updated?.startsWith(day) ? tape.updated.slice(11,16).replace(":","") : "1500"
  const {alerts, tested} = detect(rows.filter(r=>r[0] <= cutoff), past, rules)
  const peak = alerts.reduce<Alert | undefined>((a,b) => !a || b.multiple > a.multiple ? b : a, undefined)
  const last = rows.at(-1)
  const prev = last && past[0]?.get(minute(last[0]))
  return { code, group: group.name, current: byTime(rows), last, prev, past, alerts, peak, tested, stale,
    units: stale ? null : flow(tape, code, day) }
}
export type Fund = ReturnType<typeof analyze>
export function totals(funds: Fund[]) {
  const quotes = funds.filter(f => f.last)
  const known = funds.filter(f => f.units != null)
  const matched = quotes.filter(f => f.prev)
  const previous = sum(matched.map(f => f.prev![2]))
  return {
    quotes: quotes.length, amount: quotes.length ? sum(quotes.map(f => f.last![2])) / yi : null,
    vsPrevious: previous ? sum(matched.map(f => f.last![2])) / previous - 1 : null,
    matched: matched.length,
    covered: known.length, net: known.length ? sum(known.map(f => f.units!.value)) : null,
    alerted: funds.filter(f => f.peak), tested: funds.filter(f => f.tested > 0).length,
    both: known.filter(f => f.peak && f.units!.value > 0)
  }
}

function chart(tape: Tape, group: Basket, funds: Fund[], day: string, history: string[]) {
  const active = funds.filter(f => f.last)
  if (!active.length) return []
  const index = byTime(tape.series[group.index]?.[day])
  const prevIndex = byTime(tape.series[group.index]?.[history[0]])
  const times = Array.from(new Set(active.flatMap(f => Array.from(f.current.keys())))).sort((a,b) => a-b)
  return times.flatMap(m => {
    if (!active.every(f => f.current.has(m))) return []
    const current = sum(active.map(f => f.current.get(m)![2])) / yi
    const prior = history.map((_, i) => active.every(f => f.past[i].has(m))
      ? sum(active.map(f => f.past[i].get(m)![2])) / yi : null)
    const comparable = prior.filter(x => x != null)
    const indexNow = index.get(m), indexThen = prevIndex.get(m)
    return [{
      time: clock(active[0].current.get(m)![0]), current, yesterday: prior[0] ?? null,
      avg: comparable.length >= 2 ? mean(comparable) : null, samples: comparable.length,
      point: indexNow?.[1], difference: indexNow && indexThen ? (indexNow[2]-indexThen[2])/yi : null,
      increment: active.every(f => f.current.has(m-1))
        ? current - sum(active.map(f => f.current.get(m-1)![2])) / yi : null
    }]
  })
}

export function scan(tape: Tape, day: string, industry: boolean, rules: Rules) {
  const history = sessions(tape, day)
  const groups = tape.groups.filter(g => g.industry === industry).map(group => {
    const funds = group.codes.map(c => analyze(tape, group, c, day, history, rules))
    return { ...group, funds, ...totals(funds), points: chart(tape, group, funds, day, history) }
  })
  const funds = groups.flatMap(g => g.funds)
  const events = groups.flatMap(g => {
    const index = byTime(tape.series[g.index]?.[day])
    const prior = tape.series[g.index]?.[history[0]]?.at(-1)
    return g.funds.flatMap(f => f.alerts.map(a => {
      const end = index.get(minute(a.time)), start = index.get(minute(a.start))
      return {...a, fund:f, move: end && start ? end[1]/start[1]-1 : null,
        fromClose: end && prior?.[0] === "1500" ? end[1]/prior[1]-1 : null}
    }))
  })
    .sort((a,b) => b.time.localeCompare(a.time) || b.multiple-a.multiple)
  let overlap: typeof events = []
  for (const event of events) {
    const batch = events.filter(e => minute(event.time) >= minute(e.time) && minute(event.time)-minute(e.time)<5)
    if (batch.length > overlap.length) overlap = batch
  }
  const daily = tape.dates.slice(-5).reverse().map(date => {
    const values = funds.filter(f=>date!==tape.dates.at(-1) || !tape.fresh?.length || tape.fresh.includes(f.code))
      .map(f => flow(tape, f.code, date)).filter(f => f != null)
    return { date, count: values.length, net: values.length ? sum(values.map(v => v.value)) : null }
  })
  return { groups, funds, events, overlap, daily, history, ...totals(funds) }
}
export type Scan = ReturnType<typeof scan>
