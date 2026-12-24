import { useEffect, useState } from "react"
import { invoke } from "@tauri-apps/api/core"

export type Ranked = { code:string; net:number; price:number; rank?:number|null; tied:boolean }
type Header = {
  generation:string; signature:string; session?:string; total:number; valid:number; processed:number; aboveTwo:number
  missingMarkets:string[]; rosterPending:string[]; excluded:Record<string,number>
  coverage:Record<string,{date:string;total:number;received:number}>
  thresholds:{percent:number;slots:number;cutoff:number;count:number}[]
}
export type Basis = {header?:Header|null; previous?:Header|null; complete:boolean; fresh:boolean}
export type PinnedOdds = {basis:Basis; row?:Ranked}
type Lookup = Basis & {rows:Record<string,Ranked>}
const sources:Record<string,string>={missing:"无行情",stale:"非同日",zeroVolume:"零成交",invalidPlan:"无有效价位或分母",shortHistory:"历史不足",failed:"计算失败"}
const exchange:Record<string,string>={SH:"沪",SZ:"深",BJ:"北"}

export function OddsAmount({value}:{value?:number|null}) {
  if (value==null || !Number.isFinite(value)) return <>—</>
  const rounded=value.toFixed(2)
  const ambiguous=[1.2,1.5,2].some(bound=>Number(rounded)===bound && value!==bound)
  return <span title={String(value)}>{ambiguous?String(value):rounded} 倍{value>2 ? <strong> ★ 特殊</strong> : value>1.5 ? <strong> 重点</strong> : null}</span>
}

export function useClosingOdds(codes:string[],refresh="",asOf?:string) {
  const key=JSON.stringify([codes,refresh,asOf])
  const [state,setState]=useState<{key:string;value?:Lookup;error?:string}>()
  useEffect(()=>{
    const [list,,stamp]=JSON.parse(key) as [string[],string,string|null]
    if (!list.length) return
    let live=true
    void invoke<Lookup>("stock_odds_reference",{codes:list,prepare:false,asOf:stamp})
      .then(value=>{if(live)setState({key,value})})
      .catch(error=>{if(live)setState({key,error:String(error)})})
    return ()=>{live=false}
  },[key])
  return state?.key===key ? state : undefined
}

export function ClosingOdds({basis,row}:{basis?:Basis;row?:Ranked}) {
  const header=basis?.header ?? basis?.previous
  if (!header) return <small>全市场基准待补齐</small>
  const label=!basis?.header || !basis.fresh ? "旧快照" : basis.complete ? "全市场" : "已覆盖样本"
  if(!row)return <small>{header.session} · 无可比收盘值</small>
  const rank=row.rank
  const p=rank && header.valid>=2 ? 100*rank/header.valid : undefined
  return <span className="sr-meta">{header.session} 收盘 {row.price.toFixed(2)} 元 · <OddsAmount value={row.net}/>
    {rank && p!=null ? <> · {label}第 {rank}/{header.valid} 名{row.tied?"（并列）":""} · 前{p<0.1?"<0.1":Number(p.toFixed(2))}%</> : " · 暂无可比分位"}</span>
}

export function StockClosingOdds({code,archived,pinned,observed}:{code:string;archived:boolean;pinned?:PinnedOdds;observed:string}) {
  const lookup=useClosingOdds([code],observed,archived ? observed : undefined)
  if(archived)return <p className="sr-meta">历史报告 · {!lookup?"读取当时已发布的快照…":lookup.error ||
    (lookup.value?.header?<ClosingOdds basis={lookup.value} row={lookup.value.rows[code]}/>:"没有当时已发布的完整基准，不回填最新分位。")}</p>
  const latest=lookup?.value
  const moved=pinned && latest && pinned.basis.header?.generation!==latest.header?.generation
  return <div className="sr-panel"><strong>全市场值博率分位</strong>
    <p>{pinned ? <><span>选股时 · </span><ClosingOdds {...pinned}/></> : !lookup ? "读取收盘基准…" :
      lookup.error || <ClosingOdds basis={latest} row={latest?.rows[code]}/>}</p>
    {moved && <p>基准已更新 · <ClosingOdds basis={latest} row={latest?.rows[code]}/></p>}
    <small>按统一收盘价比较，不使用盘中价或锁价。名次不代表盈利概率。</small>
    {latest && <details><summary>覆盖范围与数据缺口</summary><OddsHeader basis={latest}/></details>}
  </div>
}

export function OddsHeader({basis}:{basis:Basis}){
  const {header:h,previous,complete,fresh}=basis
  return <div className="sr-meta">
    <strong>全市场值博率分位 · {h?.session || "尚无基准日"} · {!h ? "全市场基准待补齐" : !fresh ? "收盘日待更新" :
      !complete ? "仅已覆盖样本排名，暂停分位筛选" : h.valid<2 ? "暂无可比分位" : "沪深北收盘基准"}</strong>
    {!complete && previous && <p>上次完整快照 {previous.session} · 有效 {previous.valid} 只，仅供查阅</p>}
    {h && <>
      <p>股票池 {h.total} · 同日已处理 {h.processed} · 缺 {h.total-h.processed} · 覆盖 {h.total?(100*h.processed/h.total).toFixed(1):"—"}% · 有效 {h.valid} · 超过 2 倍 {h.aboveTwo} 只</p>
      {h.missingMarkets.length>0 && <p>缺少行情市场 {h.missingMarkets.map(m=>exchange[m]).join("、")}</p>}
      {h.rosterPending.length>0 && <p>证券名录待核对 {h.rosterPending.map(m=>exchange[m]).join("、")}</p>}
      {h.thresholds.length>0 && <p>{!complete && "仅当前样本 · "}{h.thresholds.map(item=>
        <span key={item.percent} title={String(item.cutoff)}>前{item.percent}% ≥ {item.cutoff.toFixed(4)} 倍（{item.count} 只，名额 {item.slots}）　</span>)}</p>}
      <details><summary>查看剔除原因和计算依据</summary>
        <p>{Object.entries(h.excluded).map(([key,count])=>(sources[key]||key)+" "+count).join(" · ")}</p>
        <p>{Object.entries(h.coverage).map(([m,c])=>exchange[m]+" "+c.received+"/"+c.total+"，名录 "+c.date).join(" · ")}</p>
        <p>前复权收盘，波段 20 日，涨跌各 50%，双边合计成本 0.2%。按未舍入值排名，截止并列全部保留。前 X% 越小越靠前，不是胜率。</p>
        <code style={{overflowWrap:"anywhere"}}>{h.signature} · {h.generation}</code>
      </details>
    </>}
  </div>
}
