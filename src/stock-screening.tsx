import { useState, type ReactNode } from "react"
import { invoke } from "@tauri-apps/api/core"
import { save } from "@tauri-apps/plugin-dialog"
import { assessPrice, defaultNetOdds, type PriceAnchors } from "./stock-value-engine"
import type { MarketScope } from "./stock-market-screen"
import { ClosingOdds, OddsAmount, useClosingOdds } from "./stock-odds"
import { StructureFilterPanel, structureDefaults, steadyDefaults, type StructureFilter, type StructureFocus } from "./stock-structure"
import { QuickSelection } from "./stock-quick-selection"

export type ValuationWindow = { percentile?: number | null; median?: number | null; count: number; complete: boolean; first?: string; last?: string }
type Phase = { price: number; date: string; drawdown: number; low: number; days: number; stillLower: boolean; speed: number }
type Risk = "clear" | "watch" | "major" | "unknown"
type Notice = { date: string; title: string; level: string; link: string }
type EventRow = {
  days: number; count: number; pending: number; mean: number | null; median: number | null; up: number | null; down: number | null
  best: number | null; worst: number | null; distribution: number[]; bounce: (number | null)[]; continueDown: (number | null)[]
  half: number | null; full: number | null; halfDays: number | null
}
export type ScreenRow = {
  code: string; name: string; price?: number | null; time?: string | null; observed: string; period?: string; stale: boolean; cached?: boolean
  hotRank?: number
  hotBoards?: {name:string;rank:number}[]; fallingBoards?: {name:string;rank:number}[]
  priceRank?: number | null; priceRankComplete?: boolean; priceCount?: number; basicRatio?: number | null
  pricePlan?: PriceAnchors
  drawdowns: {high120?: Phase; high250?: Phase; decline5?: number; decline10?: number; decline20?: number; decline60?: number; downDays?: number; declineShare?: number}
  valuation: {pe?: number | null; pb?: number | null; ps?: number | null; earning?: boolean | null; cap?: number | null
    date?: string; source?: string; quoteSource?: string; stale?: boolean; windows?: Record<string,ValuationWindow>}
  repair?: Record<string,{target:number;perShare:number;median:number;margin:number}>
  fundamental?: {period?:string;netProfit?:number|null;operatingCash?:number|null;source?:string}
  recovery?: {share:number;price:number;upside:number}[]
  technical: {atr?: number; rsi?: number; ma20?: number; maDistance?: number; macd?: number; signal?: number; stabilizing?: boolean; volumeRank?: number}
  risk: Risk; riskReason?: string
  notices?: {source?: string; from?: string; to?: string; complete?: boolean; counts?: Record<string,number>; findings?: Notice[]; issue?: string}
  events?: {events:number; first?: string; last?: string; threshold:number; window:number; rows:EventRow[]}
  limits?: {multiple:number;price:number}[]
}
export type HotScan = { rows: ScreenRow[]; count: number; fetchedAt?: string; warnings?: string[] }
export type ScanScope = "watch"|"hot"|MarketScope
export type WatchScanResult = { symbols: string; rows: ScreenRow[] }
type Strategy = "oversold" | "quality" | "dividend" | "panic"
type Check = "drawdown" | "priceRank" | "valuation" | "ratio" | "earnings" | "risk" | "delisting" | "stability" | "period"
export type ScreenSettings = { strategy: Strategy; window:120|250; drawdown:number; priceRank:number; peRank:number; pbRank:number
  ratio:number; valuation:"both"|"either"|"context"; fixed:5|10|20|60; fixedDecline:number; enabled:Record<Check,boolean>; automatic:boolean
  structure?: StructureFilter; scope?:ScanScope }
export type WatchItem = { symbol:string; name?:string; quality?:boolean; valuationBasis?:"pe"|"pb"
  simpleHolding?:import("./stock-simple").SimpleHolding
  ticket?:{ until:string; target:number; risk:number; ceiling:number; downside?:number; cost?:number; minimum?:number; savedAt?:string } }
export type PoolEntry = { kind:string; text:string; time:string }
export type Ledger = Record<string,{ state:string; first?:string; plan?:string; entries:PoolEntry[] }>
export const defaults: ScreenSettings = {
  strategy:"oversold",window:120,drawdown:30,priceRank:30,peRank:30,pbRank:30,ratio:defaultNetOdds, valuation:"both",
  fixed:60,fixedDecline:30,enabled:{drawdown:true,priceRank:true,valuation:true,ratio:true,earnings:true,risk:true,delisting:true,stability:false,period:false},automatic:false,
}
const strategies = {oversold:"超跌低估反转",quality:"优质龙头低吸",dividend:"高股息价值回归",panic:"市场恐慌捡漏"} as const
const checks = {drawdown:"阶段回撤",priceRank:"近 3 年股价分位",valuation:"近 5 年 PE/PB 分位",ratio:"最低净值博率",
  earnings:"盈利",risk:"公告风险核查",delisting:"排除风险警示及退市线索",stability:"要求企稳",period:"固定周期跌幅"} as const
export const riskLabel = {clear:"目录内未见已知重大线索",watch:"存在待核查风险",major:"存在重大风险线索",unknown:"数据不足，无法判断"} as const
export const keys = {settings:"stock-screen-v2-settings",watch:"stock-screen-v2-watch",rows:"stock-screen-v2-rows",ledger:"stock-screen-v2-ledger"}
const real = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value)
const f = (value: unknown, factor=1, decimals=2) => real(value) ? (value*factor).toFixed(decimals) : "—"
const pct = (value: unknown) => real(value) ? f(value,100,1)+"%" : "—"
const yuan = (value: unknown) => real(value) ? `${f(value)} 元` : "—"
export const phaseFor = (row:ScreenRow,s:ScreenSettings) => row.drawdowns[s.window===250?"high250":"high120"]
export const isOversold = (row:ScreenRow,s:ScreenSettings) => (phaseFor(row,s)?.drawdown ?? -1) >= s.drawdown/100

export function readLocal<T>(name:string, fallback:T):T {
  try { return JSON.parse(localStorage.getItem(name)||"null") ?? fallback } catch { return fallback }
}
export function writeLocal(name:string,value:unknown) {
  try { localStorage.setItem(name,JSON.stringify(value)) } catch { /* retained in this window */ }
}
export const screenSettings = () => {
  const stored = readLocal<ScreenSettings|null>(keys.settings,null) ??
    readLocal<ScreenSettings>("stock-screen-v2-default",{...defaults,structure:steadyDefaults})
  return {...defaults,...stored,ratio:real(stored.ratio) && stored.ratio > 0 ? stored.ratio : defaultNetOdds,
    enabled:{...defaults.enabled,...stored.enabled}}
}

const watchStates = ["价高继续等","价格达标待复核","到目标复核","方案失效","方案到期","风险暂停","风险待核查","缺价位依据","无有效买入区","行情待刷新"]
export const disciplineAlerts = ["价格达标待复核","到目标复核","方案失效","方案到期","风险暂停"]
const tradingDate = new Intl.DateTimeFormat("sv-SE",{timeZone:"Asia/Shanghai",year:"numeric",month:"2-digit",day:"2-digit"})

export function watchPrice(row: ScreenRow, settings: ScreenSettings, item?: WatchItem) {
  const ticket = item?.ticket
  const anchors = ticket
    ? {target:ticket.target,downside:ticket.downside,stop:ticket.risk,cost:ticket.cost}
    : row.pricePlan ?? {}
  const review = assessPrice(anchors, row.price, ticket?.minimum ?? settings.ratio)
  const ceiling = ticket?.ceiling ?? review.ceiling
  const gap = real(row.price) && ceiling != null ? row.price - ceiling : undefined
  const state = row.risk === "major" ? "风险暂停"
    : ticket && (row.observed.slice(0,10) > ticket.until || tradingDate.format() > ticket.until) ? "方案到期"
    : row.stale || !real(row.price) || row.price <= 0 || Date.now() - Date.parse(row.observed) > 7 * 86400000 ? "行情待刷新"
    : ticket ? row.price <= ticket.risk ? "方案失效"
      : row.price >= ticket.target ? "到目标复核"
      : ticket.ceiling <= ticket.risk ? "无有效买入区"
      : row.price > ticket.ceiling ? "价高继续等"
      : row.risk === "clear" ? "价格达标待复核" : "风险待核查"
    : review.state === "价格达标待复核" && row.risk !== "clear" ? "风险待核查" : review.state
  return {state,ceiling,gap,target:anchors.target,downside:anchors.downside,net:review.result.netWeighted}
}

export function screenResult(row:ScreenRow,settings:ScreenSettings,watch?:WatchItem) {
  const gaps:string[] = [], rejects:string[] = []
  const check = (flag:Check, value:boolean|null|undefined, label:string=checks[flag]) => {
    if (!settings.enabled[flag]) return
    if (value == null) gaps.push(label)
    else if (!value) rejects.push(label)
  }
  const phase=phaseFor(row,settings)
  check("drawdown",phase && phase.drawdown>=settings.drawdown/100)
  check("priceRank",row.priceRankComplete && real(row.priceRank) ? row.priceRank<=settings.priceRank/100 : undefined)
  const pe=row.valuation.windows?.pe5, pb=row.valuation.windows?.pb5
  const peMatch=pe?.complete && real(pe.percentile) ? pe.percentile<=settings.peRank/100 : undefined
  const pbMatch=pb?.complete && real(pb.percentile) ? pb.percentile<=settings.pbRank/100 : undefined
  const either = peMatch === true || pbMatch === true ? true : peMatch===false && pbMatch===false ? false : undefined
  const both = peMatch===false || pbMatch===false ? false : peMatch===true && pbMatch===true ? true : undefined
  // Industry applicability requires an explicit research classification rather than guessed names.
  const context=watch?.valuationBasis==="pe" ? peMatch : watch?.valuationBasis==="pb" ? pbMatch : undefined
  check("valuation",settings.valuation==="either" ? either : settings.valuation==="context" ? context : both,
    settings.valuation==="context" ? "行业估值口径待核实" : "近 5 年 PE/PB 分位")
  const review = assessPrice(row.pricePlan ?? {}, row.price, settings.ratio)
  check("ratio",real(review.result.netWeighted) ? review.result.netWeighted>=settings.ratio : undefined)
  check("earnings",row.valuation.earning)
  check("risk",row.risk==="clear" ? true : row.risk==="major" ? false : undefined)
  check("delisting",row.risk==="major" ? false : row.risk==="unknown" ? undefined : true)
  check("stability",row.technical.stabilizing)
  const period=row.drawdowns[`decline${settings.fixed}`]
  check("period",real(period) ? period>=settings.fixedDecline/100 : undefined)
  if (row.stale) gaps.push("最新行情待核对")
  if (settings.strategy==="quality" && watch?.quality!==true) gaps.push("优质企业归类及盈利稳定性待核实")
  if (settings.strategy==="quality") {
    const facts=row.fundamental
    if (!facts?.period || !real(facts.operatingCash) || !real(facts.netProfit)) gaps.push("同口径现金流质量待核实")
    else if (facts.operatingCash<=0 || facts.netProfit<=0) rejects.push("年度盈利或经营现金流未达条件")
  }
  if (settings.strategy==="dividend") gaps.push("分红连续性、覆盖率和股息率待核实")
  if (settings.strategy==="panic") gaps.push("同期大盘或行业行情待补充")
  return {status:rejects.length ? "未达条件" : gaps.length ? "待核查" : "低估机会", gaps, rejects}
}

export function mergePool(ledger:Ledger,row:ScreenRow,settings:ScreenSettings,item?:WatchItem):Ledger {
  if (!item?.ticket) return ledger
  const review=watchPrice(row,settings,item)
  const state=review.state
  const old=ledger[row.code]
  const planKey=JSON.stringify(item.ticket)
  if (old?.state===state && old.plan===planKey) return ledger
  const history=[...(old?.entries||[])]
  if (disciplineAlerts.includes(state)) history.unshift({kind:state,time:row.observed,
    text:state==="风险暂停" ? row.riskReason || "核对重大风险" :
      `行情 ${yuan(row.price)} · 上限 ${yuan(review.ceiling)} · 目标 ${yuan(item.ticket.target)} · 风险线 ${yuan(item.ticket.risk)}`})
  return {...ledger,[row.code]:{...old,state,plan:planKey,entries:history.slice(0,40)}}
}

function parseSymbols(text:string) {
  return [...new Set(text.replace(/^\uFEFF/,"").split(/[\r\n,，、;；\t\s]+/).map(item=>item.trim().replace(/^"|"$/g,""))
    .filter(item=>item && !["股票","股票代码","证券代码","代码","名称","股票名称","symbol","code"].includes(item)))]
}

function hotSources(row: ScreenRow) {
  return [
    ...(row.hotRank == null ? [] : [`人气第 ${row.hotRank} 名`]),
    ...(row.hotBoards ?? []).map(board=>`热门板块 · ${board.name} 第 ${board.rank} 名`),
    ...(row.fallingBoards ?? []).map(board=>`跌幅板块 · ${board.name} 第 ${board.rank} 名`),
  ]
}

export type StockScreenProps = {
  rows:ScreenRow[]; settings:ScreenSettings; setSettings:(value:ScreenSettings)=>void
  watchScan?:WatchScanResult
  hotScan:HotScan; onScanHot:()=>void
  watch:WatchItem[]; updateWatch:(items:WatchItem[])=>void
  openStock:(symbol:string,mode:"local"|"quick"|"deep")=>void
  onScan:(symbols:string[],refresh:boolean,capture?:boolean)=>void; scanBusy:boolean; stockBusy:boolean
  scanScope:ScanScope; setScanScope:(scope:ScanScope)=>void; ledger:Ledger; pool:boolean
  marketPanel:(scope:MarketScope,progressOnly?:boolean)=>ReactNode; marketBusy:boolean; pricesReady?:boolean
  onMarketFilter:(scope:MarketScope, minimum:number, refresh:boolean,archive?:boolean)=>void
  onEnterMarket:(scope:MarketScope, minimum:number)=>void
  structureRefresh:string; openStructure:(focus:StructureFocus)=>void
}

export function StockScreen(props:StockScreenProps) {
  const [advanced,setAdvanced]=useState(false)
  if(props.pool)return <AdvancedScreen {...props}/>
  if(!advanced)return <QuickSelection {...props} onAdvanced={()=>setAdvanced(true)}/>
  return <>
    <div className="sr-actions"><button type="button" className="sr-button" onClick={()=>setAdvanced(false)}>← 返回简洁选股</button>
      <small>高级筛选单独保存条件，不影响简洁选股。</small></div>
    <AdvancedScreen {...props}/>
  </>
}

function AdvancedScreen({ rows, watchScan, hotScan, settings, setSettings, watch, updateWatch, openStock, onScan, onScanHot,
  scanBusy, stockBusy, scanScope, setScanScope, ledger, pool, marketPanel, marketBusy, onMarketFilter, onEnterMarket,
  structureRefresh, openStructure }:StockScreenProps) {
  const [search,setSearch]=useState("")
  const [imported,setImported]=useState("")
  const scope=pool ? "watch" : scanScope
  const [view,setView]=useState("全部")
  const [sort,setSort]=useState({field:"net",descending:true})
  const [notice,setNotice]=useState("")
  const [presetName,setPresetName]=useState("")
  const [templates,setTemplates]=useState<Record<string,ScreenSettings>>(()=>readLocal("stock-screen-v2-templates",{}))
  const watchMap=new Map(watch.map(item=>[item.symbol,item]))
  const known=new Map(rows.map(row=>[row.code,row]))
  const hot = scope === "hot"
  const broad = scope==="market" || scope==="decline"
  const structure = {...structureDefaults,...settings.structure}
  const smart = !pool && (structure.level !== "any" || !!structure.oddsMode)
  const [refreshQuery,setRefreshQuery]=useState(0)
  const fixed=structure.oddsMode==="fixed" || structure.oddsMode==="both"
  const threshold=structure.oddsMode ? structure.minimum??settings.ratio : settings.ratio
  const hasMinimum=!structure.oddsMode || fixed
  const scopeSymbols=watch.map(item=>item.symbol)
  const available = broad ? [] : hot ? hotScan.rows : !pool && watchScan && watchScan.symbols===scopeSymbols.join("\n")
    ? watchScan.rows : rows.filter(row=>watchMap.has(row.code) || watchMap.has(row.name) ||
      scopeSymbols.some(symbol=>symbol.split(".")[0]===row.code))
  const byName=new Map(available.map(row=>[row.name,row.code]))
  const watchCode=(symbol:string)=>byName.get(symbol) ?? symbol.split(".")[0]
  const closing=useClosingOdds(smart?[]:[...new Set([...available.map(row=>row.code),
    ...scopeSymbols.map(watchCode).filter(code=>/^\d{6}$/.test(code))])],structureRefresh)
  const entries=available.map(row=>({row,review:watchPrice(row,settings,pool ? watchMap.get(row.code) : undefined)}))
  const importedTokens=parseSymbols(imported)
  const patch=(change:Partial<ScreenSettings>)=>setSettings({...settings,...change})
  const restore=(saved:ScreenSettings)=>{
    if(saved.scope)setScanScope(saved.scope)
    setSettings(saved)
  }
  const saveTemplate=()=>{
    const name=presetName.trim()
    if(!name)return
    if(Object.hasOwn(templates,name)){setNotice("已有同名方案，请换个名称保存，原方案已保留。");return}
    const next={...templates,[name]:{...settings,scope}}
    setTemplates(next);writeLocal("stock-screen-v2-templates",next);setNotice("已保存当前筛选模板。")
  }
  const add=(symbol:string,name?:string)=>{
    const code = symbol.trim()
    if (!code) return
    if (watchMap.has(code)) {setNotice(`${name || code} 已在自选中。`);return}
    updateWatch([...watch,{symbol:code,name}])
    setNotice(`已加入自选 · ${name || code}`)
  }
  const sorting=({row,review}:typeof entries[number],field:string) => ({
    code:row.code, price:row.price, gap:review.gap, ceiling:review.ceiling, net:review.net, rank:closing?.value?.rows[row.code]?.rank,
  })[field]
  const selected=entries.filter(({review})=>pool ? view==="全部" || review.state===view
    : real(review.net) && review.net > settings.ratio+1e-9 &&
      ["价格达标待复核","风险待核查"].includes(review.state))
    .sort((a,b)=>{
      const left=sorting(a,sort.field),right=sorting(b,sort.field)
      if (left==null || right==null) return left==null && right==null ? 0 : left==null ? 1 : -1
      const result=typeof left==="number" && typeof right==="number" ? left-right : String(left).localeCompare(String(right),"zh-CN")
      return sort.descending ? -result : result
    })
  async function exportExcel() {
    try {
      const path=await save({defaultPath:hot ? "市场热门值博率筛选.xlsx" : "超跌低估筛选.xlsx",filters:[{name:"Excel 工作簿",extensions:["xlsx"]}]})
      if (!path) return
      const data=selected.map(({row,review})=>[row.code,row.name,f(row.price),f(review.ceiling),f(review.gap),f(review.net),
        f(review.target),f(review.downside),riskLabel[row.risk],hot ? `${review.state} · ${hotSources(row).join(" / ")}` : review.state,row.time||"—"])
      await invoke("stock_screen_export",{path,rows:data})
      setNotice("已导出可见的筛选结果。")
    } catch (error) { setNotice(String(error)) }
  }
  return <section className="sr-panel sr-screen">
    <div className="sr-heading"><h2>{pool?"股票观察池":"极速选股"}</h2></div>
    {!pool && <form className="sr-actions" onSubmit={event=>{
      event.preventDefault()
      const input=event.currentTarget.elements.namedItem("minimum")
      const minimum=hasMinimum && input instanceof HTMLInputElement ? input.valueAsNumber : threshold
      if (!real(minimum) || minimum<=0) {setNotice("请输入大于 0 的净值博率门槛。");return}
      const button=(event.nativeEvent as SubmitEvent).submitter
      const refresh=button instanceof HTMLButtonElement && button.value==="update"
      setNotice("")
      if (structure.oddsMode) {
        if (fixed && minimum!==threshold) patch({structure:{...structure,minimum}})
        setRefreshQuery(v=>v+1)
        if(refresh) onMarketFilter(scope==="decline"?"decline":"market",settings.ratio,true)
        return
      }
      if (minimum!==settings.ratio) patch({ratio:minimum})
      setSort({field:"net",descending:true})
      if (smart) setRefreshQuery(v=>v+1)
      if (broad) {
        if (!smart || refresh) onMarketFilter(scope,minimum,refresh)
      }
      else if (smart) {if(refresh) onMarketFilter("market",minimum,true);return}
      else if (hot) onScanHot()
      else onScan(scopeSymbols,refresh,true)
    }}>
      {hasMinimum && <label className="sr-select">{fixed?"收盘净值博率至少":"净值博率大于"}
        <input key={threshold} name="minimum" className="sr-field sr-net-threshold" aria-label={fixed?"收盘净值博率至少":"净值博率大于"}
          type="number" min="0" step="any" required defaultValue={threshold}
          onBlur={event=>{const value=event.currentTarget.valueAsNumber
            if (smart && !structure.oddsMode && Number.isFinite(value) && value>0 && value!==threshold) patch({ratio:value})
            else if (fixed && Number.isFinite(value) && value>0 && value!==threshold) patch({structure:{...structure,minimum:value}})
            else if(fixed && !(value>0))event.currentTarget.value=String(threshold)
          }}/> 倍
      </label>}
      <label className="sr-select">筛选范围
        <select className="sr-field" value={scope} onChange={e=>{
          const next=e.target.value as ScanScope
          setScanScope(next)
          setNotice("")
          if (!smart && (next==="market" || next==="decline")) onEnterMarket(next,settings.ratio)
        }}>
          <option value="watch">自选股</option><option value="hot">热门股</option>
          <option value="decline">最近 10 个交易日下跌超过 30%</option><option value="market">全市场股票</option>
        </select>
      </label>
      <button type="submit" className="sr-primary" disabled={!smart && (broad ? marketBusy : scanBusy || scope==="watch" && (!scopeSymbols.length || scopeSymbols.length>240))}>{smart?"按当前条件筛选":"按值博率筛选"}</button>
      {smart && hot && <button type="button" className="sr-button" disabled={scanBusy} onClick={onScanHot}>更新热门股股票池</button>}
      {smart && !structure.oddsMode && !structure.combine && <button type="button" className="sr-button" onClick={()=>patch({structure:{...structure,combine:true}})}>同时筛净值博率</button>}
      {(broad || smart) && <button type="submit" className="sr-button" value="update" disabled={marketBusy}>更新行情并筛选</button>}
      {smart && structure.period==="day" && <button type="button" className="sr-button" disabled={marketBusy}
        onClick={()=>onMarketFilter(scope==="decline"?"decline":"market",settings.ratio,false,true)}>补齐全市场历史日线</button>}
    </form>}
    {smart && marketBusy && marketPanel(scope==="decline"?"decline":"market")}
    {!pool && <StructureFilterPanel filter={structure} setFilter={value=>patch({structure:value})}
      scope={scope} symbols={hot ? hotScan.rows.map(row=>row.code) : scope==="watch" ? scopeSymbols : []}
      minimum={threshold} drawdown={settings.drawdown/100} drawdownWindow={settings.window} refreshKey={structureRefresh}
      refreshQuery={refreshQuery} stockBusy={stockBusy} onWatch={add}
      busy={marketBusy} scanBusy={scanBusy} onWindow={window=>patch({window})} onEnrich={codes=>onScan(codes,true)}
      openStock={openStructure} onMissingDaily={()=>{if(!marketBusy)onMarketFilter(scope==="decline"?"decline":"market",settings.ratio,true)}}
      onOddsOnly={()=>{patch({structure:structureDefaults,ratio:threshold}); if(broad)onMarketFilter(scope,threshold,false)}} />}
    {!pool && <div className="sr-actions">
      <button type="button" className="sr-button" onClick={()=>{writeLocal("stock-screen-v2-default",{...settings,scope});setNotice("已存为默认方案，继续保留最近一次手工条件。")}}>设为默认方案</button>
      <button type="button" className="sr-button" onClick={()=>restore(readLocal<ScreenSettings>("stock-screen-v2-default",{...defaults,structure:steadyDefaults}))}>加载默认方案</button>
    </div>}
    {notice && <p role="status" className="sr-meta">{notice}</p>}
    <div className="sr-actions">
      <input className="sr-field" aria-label="输入股票代码或名称" placeholder="股票代码或简称" value={search} onChange={e=>setSearch(e.target.value)}
        onKeyDown={e=>{if(e.key==="Enter"&&!stockBusy&&search.trim())openStock(search.trim(),"local")}}/>
      <button className="sr-button" disabled={stockBusy||!search.trim()} onClick={()=>openStock(search.trim(),"local")}>极速分析个股</button>
      <button className="sr-button" disabled={!search.trim()} onClick={()=>{add(search);setSearch("")}}>加入自选</button>
    </div>
    {!pool && <details><summary>导入股票到自选</summary><div className="sr-screen-import">
      <textarea className="sr-field" aria-label="股票列表" placeholder="粘贴代码或简称，以换行、空格或逗号分隔" value={imported} onChange={e=>setImported(e.target.value)} />
      <label>导入 UTF-8 CSV / TXT <input type="file" accept=".csv,.txt" onChange={async e=>{
        const file=e.target.files?.[0]
        if (!file) return
        if (file.size>200000) {setNotice("列表文件需小于 200 KB。");return}
        try {
          const lines=(await file.text()).split(/\r?\n/)
          const header=lines[0]?.split(/[,，\t]/).map(cell=>cell.trim().replace(/^"|"$/g,""))||[]
          const codeColumn=header.findIndex(cell=>["股票代码","证券代码","代码","code","symbol"].includes(cell.toLowerCase()))
          if (codeColumn>=0) setImported(lines.slice(1).map(line=>line.split(/[,，\t]/)[codeColumn]||"").join("\n"))
          else setImported(lines.join("\n"))
        } catch { setNotice("无法读取列表文件。") }
      }}/></label>
      <button className="sr-button" disabled={!importedTokens.length} onClick={()=>{
        const extra=importedTokens.filter(symbol=>!watchMap.has(symbol)).map(symbol=>({symbol}))
        updateWatch([...watch,...extra]);setImported("");setNotice(`已加入自选 ${extra.length} 项。`)
      }}>加入自选</button>
    </div></details>}
    {smart ? <details><summary>筛选方案与行情更新</summary>
      <div className="sr-actions">
        <input className="sr-field" placeholder="自定义策略名称" aria-label="自定义策略名称" maxLength={30} value={presetName} onChange={e=>setPresetName(e.target.value)} />
        <button type="button" className="sr-button" disabled={!presetName.trim()} onClick={saveTemplate}>保存模板</button>
        {Object.keys(templates).length>0&&<select className="sr-field" aria-label="加载自定义策略" value="" onChange={e=>{
          const value=templates[e.target.value];if(value)restore(value)
        }}><option value="">加载自定义模板</option>{Object.keys(templates).map(name=><option key={name}>{name}</option>)}</select>}
        {hot && <button className="sr-button" type="button" disabled={scanBusy} onClick={onScanHot}>更新热门股股票池</button>}
      </div>
    </details> : broad ? marketPanel(scope) : <>
    {!hot && <details><summary>补充估值与风险核查条件</summary>
      <div className="sr-actions">
        <label className="sr-select">核查方式 <select className="sr-field" value={settings.strategy} onChange={e=>{
          const strategy=e.target.value as Strategy
          patch({strategy,enabled:{...defaults.enabled,drawdown:strategy==="oversold"||strategy==="panic"}})
        }}>{Object.entries(strategies).map(([key,label])=><option key={key} value={key}>{label}</option>)}</select></label>
        <label>高点窗口 <select className="sr-field" value={settings.window} onChange={e=>patch({window:Number(e.target.value) as 120|250})}>
          <option value="120">近 120 日</option><option value="250">近 250 日</option></select></label>
        <label>PE/PB 条件 <select className="sr-field" value={settings.valuation} onChange={e=>patch({valuation:e.target.value as ScreenSettings["valuation"]})}>
          <option value="both">同时符合</option><option value="either">任一符合</option><option value="context">行业适用性待核实</option></select></label>
        <label>固定跌幅周期 <select className="sr-field" value={settings.fixed} onChange={e=>{
          const fixed=Number(e.target.value) as ScreenSettings["fixed"]
          patch({fixed,fixedDecline:({5:10,10:15,20:20,60:30})[fixed]})
        }}>{[5,10,20,60].map(days=><option key={days} value={days}>{days} 个交易日</option>)}</select></label>
      </div>
      <div className="sr-actions sr-screen-criteria">
        {Object.entries(checks).map(([key,label])=><label key={key}><input type="checkbox" checked={settings.enabled[key as Check]}
          onChange={e=>patch({enabled:{...settings.enabled,[key]:e.target.checked}})}/> {label}</label>)}
      </div>
      <div className="sr-actions">
        {([["drawdown","回撤至少 %",1,95],["priceRank","股价分位至多 %",0,100],["peRank","PE 分位至多 %",0,100],
          ["pbRank","PB 分位至多 %",0,100],["fixedDecline","周期跌幅至少 %",0,95]] as const)
          .map(([key,title,min,max])=><label key={key}>{title} <input className="sr-field" type="number" min={min} max={max} step="any"
            value={settings[key]} onChange={e=>{
              const val=e.target.valueAsNumber
              if (real(val)) patch({[key]:Math.min(max,Math.max(min,val))})
            }}/></label>)}
        <button className="sr-button" onClick={()=>setSettings(defaults)}>恢复默认</button>
      </div>
      <div className="sr-actions">
        <input className="sr-field" aria-label="自定义策略名称" placeholder="自定义策略名称" maxLength={30}
          value={presetName} onChange={e=>setPresetName(e.target.value)} />
        <button className="sr-button" disabled={!presetName.trim()} onClick={saveTemplate}>保存模板</button>
        {Object.keys(templates).length>0&&<select className="sr-field" aria-label="加载自定义策略" value="" onChange={e=>{
          const chosen=templates[e.target.value]
          if(chosen)restore(chosen)
        }}><option value="">加载自定义模板</option>{Object.keys(templates).map(name=><option key={name}>{name}</option>)}</select>}
      </div>
      <p className="sr-meta">这些条件用于个股补充核查。列表先按扣费后的价格纪律判断。</p>
    </details>}
    <div className="sr-actions">
      {pool && <button className="sr-primary" disabled={scanBusy||!scopeSymbols.length||scopeSymbols.length>240} onClick={()=>onScan(scopeSymbols,true)}>刷新观察池行情</button>}
      <button className="sr-button" disabled={!selected.length} onClick={()=>void exportExcel()}>导出 Excel</button>
      {pool && <label>查看 <select className="sr-field" value={view} onChange={e=>setView(e.target.value)}>
        {["全部",...watchStates]
          .map(x=><option key={x}>{x}</option>)}</select></label>}
    </div>
    {!hot && scopeSymbols.length>240&&<p className="sr-meta">一次最多扫描 240 只，请拆分列表。</p>}
    {hot ? <>
      <p className="sr-meta">东方财富沪深人气榜前 20 只。新浪行业按成交额和跌幅各取前 3 个板块，板块内按成交额分别取前 3 只和前 5 只。</p>
      <p className="sr-meta">按涨跌各 50% 和双向成本核算，显示净值博率高于 {settings.ratio} 倍、仍在有效价位区间的候选。蓝色行同时来自人气榜和板块龙头。</p>
      {hotScan.warnings?.length ? <p className="sr-meta" role="status">{hotScan.warnings.join(" ")}</p> : null}
      {hotScan.fetchedAt && <p className="sr-meta">取榜 {hotScan.fetchedAt.slice(0,19).replace("T"," ")} · 扫描 {available.length}/{hotScan.count} ·
        达标 {selected.length} · 数据不足或待刷新 {entries.filter(({review})=>["缺价位依据","行情待刷新"].includes(review.state)).length}</p>}
    </> : <p className="sr-meta">按涨跌各 50% 推算达标价。{pool?"已保存方案按锁定价位判断。":`显示净值博率高于 ${settings.ratio} 倍的自选股。`}
      {" · "}高于上限 {entries.filter(x=>x.review.state==="价高继续等").length} 只 · 价格达标待复核 {entries.filter(x=>x.review.state==="价格达标待复核").length} 只</p>}
    <div className="sr-value-table"><table>
      <thead><tr>{[["code","股票"],["price","参考价"],["ceiling","买入上限"],["gap","参考价减上限"],["net","净值博率"],["rank","收盘排名"]].map(([field,label])=><th key={field}>
          <button onClick={()=>setSort({field,descending:sort.field===field?!sort.descending:field!=="code"&&field!=="rank"})}>{label}
            {sort.field===field && (sort.descending?" ↓":" ↑")}</button></th>)}<th>当前纪律</th><th>操作</th></tr></thead>
      <tbody>{selected.map(({row,review})=><tr key={row.code}
        className={hot && row.hotRank != null && (row.hotBoards?.length || row.fallingBoards?.length) ? "sr-hot-overlap" : undefined}>
        <th scope="row">{row.name} <small>{row.code}</small>
          {hot && <small className="sr-hot-sources">{hotSources(row).join(" / ")}</small>}</th>
        <td>{yuan(row.price)}</td><td>{yuan(review.ceiling)}</td><td>{real(review.gap) ? `${review.gap>0?"+":""}${f(review.gap)} 元` : "—"}</td>
        <td><OddsAmount value={review.net}/></td>
        <td>{closing?.error || <ClosingOdds basis={closing?.value} row={closing?.value?.rows[row.code]}/>}</td>
        <td title={row.riskReason}>{review.state}
          {row.risk!=="clear" && review.state!=="风险暂停" && review.state!=="风险待核查" && <small> · 风险待核</small>}
          {row.cached&&<small> 缓存</small>}{row.stale&&<small> 待刷新</small>}</td>
        <td><div className="sr-screen-links">
          <button disabled={stockBusy} onClick={()=>openStock(row.code,"local")}>个股</button>
          <button disabled={stockBusy} onClick={()=>openStock(row.code,"quick")}>AI</button>
          <button disabled={stockBusy} onClick={()=>openStock(row.code,"deep")}>专家</button>
          {!watchMap.has(row.code)&&<button onClick={()=>add(row.code,row.name)}>自选</button>}
        </div></td>
      </tr>)}</tbody></table></div>
    {!hot && !selected.length && <p className="sr-meta">{scopeSymbols.length
      ? available.length ? "本轮自选股没有符合当前显示条件的结果。" : "可以开始筛选或刷新自选行情。"
      : "加入自选或导入列表后开始扫描。"}</p>}
    {hot && !scanBusy && hotScan.count > 0 && available.length === hotScan.count && !selected.length &&
      <p className="sr-meta">这次没有找到满足净值博率和价位纪律的热门候选，可以继续等。</p>}
    <details open={pool || undefined}><summary>自选与优质企业池 · {watch.length} 只</summary>
      <div className="sr-actions">{watch.map((item,index)=><span key={item.symbol} className="sr-screen-watch">
        <button disabled={stockBusy} onClick={()=>openStock(item.symbol,"local")}>{item.name||known.get(item.symbol)?.name||item.symbol}</button>
        <ClosingOdds basis={closing?.value} row={closing?.value?.rows[watchCode(item.symbol)]}/>
        {item.ticket && <small>锁定上限 {yuan(item.ticket.ceiling)} · 复核截止 {item.ticket.until}</small>}
        <label><input type="checkbox" checked={!!item.quality} onChange={e=>updateWatch(watch.map((x,i)=>i===index?{...x,quality:e.target.checked}:x))}/> 优质</label>
        {settings.valuation==="context"&&<select aria-label={`${item.symbol} 估值口径`} value={item.valuationBasis||""}
          onChange={e=>updateWatch(watch.map((x,i)=>i===index?{...x,valuationBasis:(e.target.value||undefined) as WatchItem["valuationBasis"]}:x))}>
          <option value="">待核实</option><option value="pe">行业适用 PE</option><option value="pb">行业适用 PB</option></select>}
        <button onClick={()=>updateWatch(watch.filter((_,i)=>i!==index))} aria-label={`移除 ${item.symbol}`}>移除</button>
      </span>)}</div>
    </details>
    {pool && <details open><summary>买卖纪律提醒</summary>
      <label><input type="checkbox" checked={settings.automatic} onChange={e=>patch({automatic:e.target.checked})}/> 股票窗口打开时尝试收盘后扫描自选</label>
      <ul className="sr-screen-events">{Object.entries(ledger).flatMap(([code,item])=>item.entries.filter(event=>disciplineAlerts.includes(event.kind)).map(event=>({code,...event})))
        .sort((a,b)=>b.time.localeCompare(a.time)).slice(0,30).map((event,index)=><li key={index}>{event.time.slice(0,16)} · {event.code} · {event.kind} · {event.text}</li>)}</ul>
      <p className="sr-meta">保存方案后，扫描会在到价、触及目标、触及风险线或到期时提醒。自动扫描在股票窗口打开时运行。</p>
    </details>}
    </>}
  </section>
}

export function ScreenDetails({row,settings}:{row:ScreenRow;settings:ScreenSettings}) {
  const phase=phaseFor(row,settings)
  const val=row.valuation
  const pe=val.windows?.pe5, pb=val.windows?.pb5
  const repaired=row.repair || {}
  const events=row.events
  const notice=row.notices
  return <details className="sr-panel sr-screen sr-price-evidence">
    <summary>查依据（估值、公告、历史走势）</summary>
    <details><summary>估值比过去低多少</summary>
      <dl className="sr-value-metrics">
        {[["市盈率（近四季）",f(val.pe)],["市净率",f(val.pb)],["近 5 年市盈率分位",pct(pe?.percentile)],
          ["近 5 年市净率分位",pct(pb?.percentile)]]
          .map(([label,value])=><div key={label}><dt>{label}</dt><dd>{value}</dd></div>)}
      </dl>
      <p>分位越低，估值越靠近自己的历史低位。公司盈利和资产质量发生变化时，过去的估值中位数也要重新看。</p>
      <p>当前 PE、PB 来自{val.quoteSource||val.source||"待核对数据"}，估值日报日期 {val.date||"—"}。
        5 年 PE、PB 有效样本 {pe?.count??0}、{pb?.count??0}，中位数 {f(pe?.median)}、{f(pb?.median)}。</p>
      <div className="sr-value-table"><table><thead><tr><th>期间</th><th>PE 分位 / 样本</th><th>PB 分位 / 样本</th><th>PS 分位 / 样本</th></tr></thead>
        <tbody>{[3,5,10].map(y=><tr key={y}><th>{y} 年</th>{["pe","pb","ps"].map(metric=>{
          const w=val.windows?.[metric+y]
          return <td key={metric}>{pct(w?.percentile)} / {w?.count??0}{w?.complete?"":" · 不足期"}</td>
        })}</tr>)}</tbody></table></div>
      {(repaired.pe || repaired.pb) && <p>假设估值回到历史中位数，按快照的每股盈利测算 {yuan(repaired.pe?.target)}，
        按每股净资产测算 {yuan(repaired.pb?.target)}。这两项用来比较估值情景。</p>}
      {repaired.pe&&repaired.pb&&Math.abs(repaired.pe.target-repaired.pb.target)/Math.min(repaired.pe.target,repaired.pb.target)>.25&&
        <p className="sr-value-warn">PE 与 PB 参考价分歧超过 25%，请分别核查盈利周期和资产质量。</p>}
    </details>
    <details><summary>公告与盈利风险</summary>
      <p><strong>{riskLabel[row.risk]}</strong>{row.riskReason && `。${row.riskReason}。`}</p>
      <p>来源 {notice?.source || "暂无"} · {notice?.from||"—"} 至 {notice?.to||"—"} ·
        已核对标题 {notice?.counts?.["30"]??0} / {notice?.counts?.["90"]??0} / {notice?.counts?.["180"]??0}。
        {notice?.complete?"覆盖本次来源返回的该标的目录。":notice?.issue||"覆盖不足。"}正文内容、市场传闻及最新进展需另外核实。</p>
      <ul className="sr-screen-events">{(notice?.findings||[]).map(item=><li key={item.link}>{item.date} ·
        {/^(https:\/\/data\.eastmoney\.com\/notices\/detail\/)[0-9]{6}\/[A-Za-z0-9_-]+\.html$/.test(item.link)
          ? <a href={item.link} target="_blank" rel="noreferrer">{item.title}</a> : item.title}</li>)}</ul>
    </details>
    <details><summary>历史股价与回撤</summary>
      <p>近 3 年股价分位 {pct(row.priceRank)}{!row.priceRankComplete && "（样本不足 3 年）"}。
        阶段高点 {yuan(phase?.price)}，低点 {yuan(phase?.low)}，从高点回撤 {pct(phase?.drawdown)}。</p>
      <p>近 5 / 10 / 20 / 60 日跌幅 {([5,10,20,60] as const).map(x=>pct(row.drawdowns[`decline${x}`])).join(" / ")}。
        {row.technical.stabilizing ? "日线有初步企稳迹象。" : "暂未确认企稳。"}</p>
      {!!row.recovery?.length && <p>{row.recovery.map(item=>`收复跌幅的 ${pct(item.share)} 对应 ${yuan(item.price)}`).join(" · ")}</p>}
    </details>
    {events&&<details><summary>历史超跌修复 · {events.events} 次独立事件</summary>
      <p>{events.first||"—"} 至 {events.last||"—"} · 近 {events.window} 日回撤阈值 {pct(events.threshold)}。
        以首次触发日收盘为观察基准，连续达标合并为一次，回撤持续回到阈值的 80% 以下十日后重新计数。</p>
      <div className="sr-value-table"><table><thead><tr><th>观察日</th><th>完成 / 待完成</th><th>平均 / 中位收益</th>
        <th>上涨 / 下跌</th><th>最有利 / 最不利</th><th>反弹 10 / 20 / 30%</th><th>半程 / 回到前高</th><th>继续跌 10 / 20%</th><th>半程时间</th><th>收益分布</th></tr></thead>
        <tbody>{events.rows.map(x=><tr key={x.days}><th>{x.days}</th><td>{x.count} / {x.pending}</td>
          <td>{pct(x.mean)} / {pct(x.median)}</td><td>{pct(x.up)} / {pct(x.down)}</td><td>{pct(x.best)} / {pct(x.worst)}</td>
          <td>{x.bounce.map(pct).join(" / ")}</td><td>{pct(x.half)} / {pct(x.full)}</td><td>{x.continueDown.map(pct).join(" / ")}</td>
          <td>{x.halfDays==null?"—":`${x.halfDays} 日`}</td><td>{x.distribution.join(" / ")}</td></tr>)}</tbody></table></div>
      <p className="sr-meta">收益分布依次为低于 −10%、−10% 至不足 0%、0% 至不足 10%、至少 10%。样本少于 20 次时可靠性低；统计为价格表现，不代表计划胜率或可成交回报。</p>
    </details>}
  </details>
}
