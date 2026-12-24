import { useEffect, useMemo, useState, memo } from "react"
import { invoke } from "@tauri-apps/api/core"
import { Bar, CartesianGrid, Cell, ComposedChart, Line, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts"
import { clock, defaults, scan, type Fund, type Scan, type Tape, type Rules } from "./stock-etf-engine"
import "./stock-etf-watch.css"

const money = (n: number | null, signed = false) => n == null ? "—"
  : (signed && n > 0 ? "+" : "") + (n && Math.abs(n) < .01 ? (n*10000).toFixed(1)+" 万" : n.toFixed(2)+" 亿")
const pct = (n: number | null) => n == null ? "—" : (n > 0 ? "+" : "") + (n*100).toFixed(Math.abs(n)<.01 ? 2 : 1) + "%"
const color = (n: number | null) => !n ? "" : n > 0 ? "sr-rise" : "sr-fall"
const code = (f: Fund) => f.code.slice(2)
const available = (n: number, total: number) => n + "/" + total + " 只"
const localNow = () => new Date(Date.now()+8*3600000)
function trading() {
  const d = localNow(), m = d.getUTCHours()*60+d.getUTCMinutes()
  return d.getUTCDay() % 6 !== 0 && ((m >= 570 && m <= 695) || (m >= 780 && m <= 905))
}

// Share an in-flight refresh across quick tab switches and React effect remounts.
let pending: Promise<Tape> | undefined
function request(refresh: boolean, force=false) {
  return pending ??= invoke<Tape>("stock_etf_watch", {refresh,force}).finally(() => { pending = undefined })
}

const Chart = memo(function Chart({group}: {group: Scan["groups"][number]}) {
  const {points, name, codes, amount, quotes, vsPrevious} = group
  const hasIndex = points.some(p => p.point != null)
  const hasDiff = points.some(p => p.difference != null)
  return <article className="sr-panel">
    <div className="sr-heading">
      <h3>{name} <small>{available(quotes,codes.length)}</small></h3>
      <span>{money(amount)}　较昨同期 {pct(vsPrevious)}</span>
    </div>
    {!points.length ? <p className="sr-meta">暂无可对齐的分时数据</p> : <>
      <div className="etf-legend"><span>当日</span><span>上个交易日</span><span>近期均值</span>
        {hasIndex && <span>指数点位</span>}<span>每分钟成交</span></div>
      <ResponsiveContainer width="100%" height={185} minWidth={0}>
        <ComposedChart data={points} margin={{top:5,right:6,bottom:0,left:0}}>
          <CartesianGrid vertical={false} stroke="#ebeff4"/>
          <XAxis dataKey="time" tick={{fontSize:10}} minTickGap={24} height={21}/>
          <YAxis width={42} tick={{fontSize:10}} tickCount={5}/>
          {hasIndex && <YAxis yAxisId="index" orientation="right" domain={["auto","auto"]} tick={{fontSize:10}} width={44}/>}
          <YAxis yAxisId="bars" hide domain={[0,(max:number)=>max*5]}/>
          <Tooltip contentStyle={{fontSize:12}} formatter={(v,n,p) => [
            Number(v).toFixed(2)+(n==="指数"?" 点":" 亿元"), n==="均值" ? "前"+p.payload.samples+"日均值" : n]}/>
          <Bar dataKey="increment" name="分钟成交" yAxisId="bars" fill="#dfb8a7" isAnimationActive={false}/>
          <Line dataKey="yesterday" stroke="#798697" name="上个交易日" strokeDasharray="4 3" dot={false} isAnimationActive={false}/>
          <Line dataKey="avg" stroke="#bf8327" name="均值" strokeDasharray="2 2" dot={false} isAnimationActive={false}/>
          {hasIndex && <Line dataKey="point" yAxisId="index" stroke="#5385b4" name="指数" dot={false} isAnimationActive={false}/>}
          <Line dataKey="current" stroke="#ba3940" name="当日" strokeWidth={2} dot={false} isAnimationActive={false}/>
        </ComposedChart>
      </ResponsiveContainer>
      {hasDiff && <>
        <div className="sr-meta">指数累计成交额较昨同期　{money(points.at(-1)?.difference ?? null,true)}</div>
        <ResponsiveContainer width="100%" height={56} minWidth={0}>
          <ComposedChart data={points} margin={{top:2,right:44,left:42,bottom:2}} barCategoryGap={0}>
            <XAxis hide dataKey="time"/><YAxis hide domain={[(n:number)=>Math.min(n,0),(n:number)=>Math.max(n,0)]}/>
            <Tooltip formatter={v=>[money(Number(v),true),"指数成交额差"]} contentStyle={{fontSize:12}}/>
            <Bar dataKey="difference" isAnimationActive={false}>{points.map(p=><Cell key={p.time} fill={(p.difference??0)>=0?"#ca676d":"#409381"}/>)}</Bar>
          </ComposedChart>
        </ResponsiveContainer>
      </>}
    </>}
  </article>
})

function UnitTable({data, detail}: {data: Scan; detail: boolean}) {
  const rows = detail ? [...data.funds].sort((a,b)=>(b.peak?.multiple ?? 0)-(a.peak?.multiple ?? 0))
    : [...data.groups].sort((a,b)=>(b.net ?? -Infinity)-(a.net ?? -Infinity))
  return <div className="sr-value-table"><table><thead><tr>
    <th>跟踪方向</th><th>{detail?"ETF":"份额覆盖"}</th><th>成交额</th><th>较昨同期</th>
    <th>{detail?"放量提醒":"放量只数"}</th>{detail && <th>份额变化（万份）</th>}<th>净申购估算</th>
  </tr></thead><tbody>{rows.map(f => {
    if ("funds" in f) return <tr key={f.name}><th>{f.name}</th><td>{available(f.covered,f.codes.length)}</td>
      <td>{money(f.amount)}</td><td>{pct(f.vsPrevious)}</td><td>{f.tested?available(f.alerted.length,f.tested):"—"}</td>
      <td className={color(f.net)}>{money(f.net,true)}</td></tr>
    const net = f.units?.value ?? null
    return <tr key={f.code}><th>{f.group}</th><td>{code(f)}</td>
      <td>{f.last ? money(f.last[2]/1e8)+" · "+clock(f.last[0]) : f.stale?"未更新":"缺行情"}</td>
      <td>{pct(f.last && f.prev?.[2] ? f.last[2]/f.prev[2]-1 : null)}</td>
      <td>{f.peak ? clock(f.peak.time)+" · "+f.peak.multiple.toFixed(1)+"倍" : f.tested?"未触发":"样本不足"}</td>
      <td>{f.units?.change.toFixed(2) ?? "—"}</td><td className={color(net)}>{money(net,true)}</td></tr>
  })}</tbody></table></div>
}

function Alerts({data, rules, change}: {data:Scan; rules:Rules; change:(r:Rules)=>void}) {
  const {events,overlap} = data
  const [recovering,setRecovering] = useState(false)
  const rebounds = events.filter(e=>e.fromClose!=null && e.fromClose<0 && e.move!=null && e.move>0)
  const canCompare = events.some(e=>e.fromClose!=null)
  const visible = recovering && canCompare ? rebounds : events
  return <section className="sr-panel">
    <div className="sr-heading"><h2>盘中集中放量</h2>
      <div className="sr-actions">
        <label>5 分钟成交 ≥ <select className="sr-field" value={rules.floor} onChange={e=>change({...rules,floor:+e.target.value})}>
          {[.1,.3,.5,1,2,5].map(v=><option key={v} value={v}>{v} 亿</option>)}</select></label>
        <label>相对同期 ≥ <select className="sr-field" value={rules.multiple} onChange={e=>change({...rules,multiple:+e.target.value})}>
          {[2,3,5,8,10].map(v=><option key={v} value={v}>{v} 倍</option>)}</select></label>
        <label>连续 <select className="sr-field" value={rules.consecutive} onChange={e=>change({...rules,consecutive:+e.target.value})}>
          {[1,2,3,5].map(v=><option key={v} value={v}>{v} 分钟</option>)}</select></label>
        <button className="sr-button" onClick={()=>change(defaults)}>恢复默认</button>
      </div>
    </div>
    {overlap.length>1 && <p className="etf-lead">最集中时段在 {clock(overlap[0].time)} 前后，5 分钟内有 {overlap.length} 只触发，涉及 {[...new Set(overlap.map(e=>e.fund.group))].join("、")}。</p>}
    {canCompare && <div className="sr-segments">
      <button aria-pressed={!recovering} onClick={()=>setRecovering(false)}>全部放量 · {events.length} 次</button>
      <button aria-pressed={recovering} onClick={()=>setRecovering(true)}>指数低于昨收且 5 分钟内回升 · {rebounds.length} 次</button>
    </div>}
    {visible.length ? <div className="etf-events">{visible.map(e=><div key={e.fund.code+e.time}>
      <b>{e.fund.group} · {code(e.fund)}</b> <strong>{e.multiple.toFixed(1)} 倍</strong>
      <p>{clock(e.start)}–{clock(e.time)}　{money(e.amount)}　{e.fund.units ? e.fund.units.value>0?"当日净申购":e.fund.units.value<0?"当日净赎回":"份额持平":"份额待核"}</p>
      {e.move!=null && <p>指数较昨收 {pct(e.fromClose)}　这 5 分钟 {pct(e.move)}</p>}
    </div>)}</div> : <p className="sr-meta">{data.tested ? "可比较的时段内，暂未触发上述条件。" : "同一时段至少需要两个历史交易日，当前可比数据不足。"}</p>}
    <p className="sr-meta">逐分钟比较过去 5 分钟成交额与前 {data.history.length} 个交易日的同期均值，至少取 2 天。同一只提醒间隔 5 分钟。午休前后分开计算。</p>
  </section>
}

function Results({data,tab,chooseDay,day}: {data:Scan;tab:number;chooseDay:(d:string)=>void;day:string}) {
  if (tab === 0) return <div className="etf-grid">{data.groups.map(g => <Chart key={g.name} group={g}/>)}</div>
  return <section className="sr-panel">
    <h2>{tab===1?"按方向看净申购":"逐只查看成交和份额"}</h2>
    {tab===1 && <div className="sr-segments etf-dates">{data.daily.map(d=>
      <button key={d.date} aria-pressed={day===d.date} onClick={()=>chooseDay(d.date)}>{d.date.slice(5)} · {d.count} 只
        <strong className={color(d.net)}>{money(d.net,true)}</strong></button>)}</div>}
    <UnitTable data={data} detail={tab===2}/>
    <p className="sr-meta">“—” 表示缺少可比数据。正数表示净申购，负数表示净赎回。不同日期的样本数可能不同。</p>
  </section>
}

export function EtfWatch({active}: {active:boolean}) {
  const [tape,setTape] = useState<Tape>()
  const [busy,setBusy] = useState(false)
  const [error,setError] = useState("")
  const [selected,setSelected] = useState("")
  const [industry,setIndustry] = useState(false)
  const [tab,setTab] = useState(0)
  const [rules,setRules] = useState(defaults)
  const [revision,bump] = useState(0)
  useEffect(()=>{
    if (!active) return
    let disposed = false, running = false
    async function load(cacheFirst=false,force=false) {
      if (running || document.hidden) return
      running=true
      setBusy(true)
      setError("")
      try {
        if (cacheFirst) {
          const cache = await request(false)
          if (disposed) return
          if (cache.dates.length) setTape(cache)
          if (!cache.cached) return
        }
        const next = await request(true,force)
        if (!disposed) setTape(next)
      } catch(e) {
        if (!disposed) setError(String(e))
      } finally {
        running=false
        if (!disposed) setBusy(false)
      }
    }
    void load(revision===0, revision>0)
    const tick = ()=>{
      const d=localNow()
      const afterClose=d.getUTCDay()%6!==0 && d.getUTCHours()>=15 && d.getUTCHours()<22 && d.getUTCMinutes()%30===0
      if (trading() || afterClose) void load()
    }
    const id = window.setInterval(tick,60000)
    const resume = ()=>{ if (!document.hidden) void load() }
    document.addEventListener("visibilitychange",resume)
    return ()=>{disposed=true; window.clearInterval(id); document.removeEventListener("visibilitychange",resume)}
  },[active,revision])
  const latest = tape?.dates.at(-1)
  const day = selected && tape?.dates.includes(selected) ? selected : latest
  const data = useMemo(()=>tape && day ? scan(tape,day,industry,rules) : undefined,[tape,day,industry,rules])
  const times = data?.funds.flatMap(f=>f.last?[f.last[0]]:[]).sort() ?? []
  const latestFlow = data?.daily.find(d=>d.count)
  const isToday = day===localNow().toISOString().slice(0,10)
  const select = (d:string)=>setSelected(d===latest?"":d)
  return <div className="etf-watch">
    <section className="sr-panel">
      <div className="sr-heading">
        <h2>国家队观察 · {industry?"行业":"宽基"} ETF</h2>
        <div className="sr-actions">
          <div className="sr-segments">{["宽基","行业"].map((name,i)=><button key={name} aria-pressed={industry===!!i} onClick={()=>setIndustry(!!i)}>{name}</button>)}</div>
          {tape && day && <select className="sr-field" aria-label="回看交易日" value={day} onChange={e=>select(e.target.value)}>
            {tape.dates.slice(-5).reverse().map(d=><option key={d} value={d}>{d}{d===latest?" · 最新":""}</option>)}
          </select>}
          <button className="sr-primary" onClick={()=>bump(v=>v+1)} disabled={busy || !active}>{busy?"正在更新…":"立即刷新"}</button>
        </div>
      </div>
      <p className="sr-meta">公开成交看不出谁在买。放量只能提示交易活跃，份额增加也无法确认是汇金等机构买入。</p>
      {(error || tape?.warning) && <p role="status" className="etf-warning">{error || tape?.warning}</p>}
      {data && day && <>
        <div className="etf-kpis">
          <div>累计成交额<strong>{money(data.amount)}</strong>{available(data.quotes,data.funds.length)} 有行情</div>
          <div>较上个交易日同期<strong>{pct(data.vsPrevious)}</strong>{data.matched} 只可比</div>
          <div>触发放量<strong>{data.tested?data.alerted.length+" 只":"待比较"}</strong>{data.tested} 只有可比时段</div>
          <div>盘后净申购估算<strong className={color(data.net)}>{data.net==null?"待补齐":money(data.net,true)}</strong>{available(data.covered,data.funds.length)} 可计算</div>
        </div>
        <p className="etf-lead">{data.both.length ? "放量且当日份额增加的有 "+data.both.map(f=>f.group+" "+code(f)).join("、")+"。"
          : !data.covered ? "尚缺收盘价或相邻两日份额，暂时无法核对净申购。" : "已核对的样本中，尚未发现同时放量且份额增加的 ETF。"}
          {latestFlow && latestFlow.date!==day && !data.covered && <button className="sr-button" onClick={()=>{select(latestFlow.date);setTab(1)}}>看 {latestFlow.date} 净申购</button>}</p>
        <p className="sr-meta">{isToday?"今日":"历史回看"} · {day} {times.length?clock(times[0])+(times[0]!==times.at(-1)?"–"+clock(times.at(-1)!):""):"无行情"} ·
          上次取得行情 {tape?.updated ?? "未知"} · {busy?"正在更新，先显示缓存":error || tape?.cached?"仅供回看":"交易时段每分钟刷新"}</p>
      </>}
      {!day && !error && <p role="status">{busy?"首次读取 ETF 分时及交易所份额，请稍候。可继续使用选股和研判。":"暂无缓存。请检查网络后刷新。"}</p>}
      <details className="sr-meta"><summary>如何解读这些数字</summary>
        <p>统计范围为 20 只宽基或 6 只行业 ETF 样本。腾讯分时取 09:30–11:30 和 13:00–15:00。曲线按同一分钟、同一组基金比较，指数副图为成份股累计成交额与上个交易日的差。中证2000 和行业组仅展示 ETF 数据，不参与指数回升判断。</p>
        <p>页面打开并可见时，工作日盘中每分钟查询，收盘后每半小时查到 21:30。可手动刷新交易所份额。盘中最后一分钟可能尚未走完，放量提醒只取已到时的分钟。</p>
        <p>净申购估算（亿元）＝沪深交易所公布的相邻交易日份额差（万份）× 当日收盘价 ÷ 10000。份额可能延迟披露，拆分或合并会影响估算。单日汇总仅含有数据的样本，不能当作机构净买入额。</p>
      </details>
    </section>
    {data && day && <>
      <nav className="sr-segments">{["分时成交额","净申购估算","ETF 明细"].map((label,i)=><button key={label} aria-pressed={tab===i} onClick={()=>setTab(i)}>{label}</button>)}</nav>
      {tab===0 && <Alerts key={day+industry} data={data} rules={rules} change={setRules}/>}
      <Results data={data} tab={tab} day={day} chooseDay={select}/>
    </>}
  </div>
}
